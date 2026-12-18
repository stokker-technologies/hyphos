/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Universal node handle: every chassis-answered request, on every node,

/* === Modules === */

/* === Re-Exports === */

pub use hyphos_protocol::diagnostics::{
    JOURNAL_PAGE_SIZE, JournalEntry, JournalEvent, JournalPage, JournalSummary, NodeDiagnostics, RequestDiagnostics,
};
pub use hyphos_protocol::node::{
    AUX_GPIO_COUNT, AuxGpioAccess, AuxGpioError, AuxGpioId, AuxGpioMode, Bootloader, FirmwareVersion, InvocationId, InvocationSnapshot,
    InvocationState, LaneId, LeaseHolder, LeaseStatus, MAX_LANES, NodeDescription, NodeId, NodeInfo, NodeStatus, NodeSummary,
};
pub use hyphos_protocol::peripheral::{MAX_PERIPHERALS, PeripheralReport, PeripheralState, PeripheralStatus};

pub use crate::operations::{NodeCatalog, NodeDescriptor};

/* === Imports === */

// Standard Library Imports
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// Third Party Imports

// Local Imports
use crate::{
    Error, Result,
    gateway::GatewayNode,
    journal,
    operations::OperationDescriptor,
    transport::{Connection, DEFAULT_TIMEOUT, EXTENDED_TIMEOUT, UsbDevice, usb_devices},
};
use hyphos_protocol::{
    call::{Call, CallError},
    contract::{Fingerprint, Key, Operation, OperationCall, Payload, decode_payload},
    descriptor::{DescriptorChunk, fingerprint as descriptor_fingerprint},
    gateway, gpio, node, wire,
};

/* === Constants === */

const COMPLETION_POLL_INTERVAL: Duration = Duration::from_millis(50);
const UNREACHABLE_PATIENCE: Duration = Duration::from_secs(30);
const ROSTER_SILENCE_CHECK_INTERVAL: Duration = Duration::from_secs(5);
const UNREACHABLE_SILENCE_S: u16 = 12;
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
// Far above any real descriptor; a longer claim is a corrupt or hostile answer, refused before it is allocated or read.
const MAX_DESCRIPTOR_BYTES: u32 = 64 * 1024;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone)]
pub struct NodeHandle {
    connection: Connection,
    id: NodeId,
    remote: bool,
    timeout: Option<Duration>,
    // The node's catalog, shared by clones and refreshed when the node refuses a stale identifier.
    catalog: Arc<Mutex<Option<NodeCatalog>>>,
    // The node's descriptor, shared by clones and refreshed when the node refuses a call encoded from it.
    descriptor: Arc<Mutex<Option<Arc<NodeDescriptor>>>>,
    // Releases the node's lease when the last clone drops, if this handle ran work under it.
    lease: Arc<LeaseRelease>,
}

/// Sends a best-effort `node.lease.release` when dropped, once its handle has called an operation.
struct LeaseRelease {
    connection: Connection,
    node: NodeId,
    used: AtomicBool,
    runtime: Option<tokio::runtime::Handle>,
}

/// A prepared wire request whose raw response the caller decodes.
struct Raw(wire::Request);

#[derive(Clone)]
pub struct Invocation {
    node: NodeHandle,
    id: InvocationId,
    // The final snapshot, once known; a call that finished on its first poll answers with it.
    settled: Option<InvocationSnapshot>,
}

/* === Enums === */

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceSelector {
    Only,

    Id(NodeId),

    Port(String),
}

/* === Traits === */

/* === Implementations === */

impl From<Raw> for wire::Request {
    fn from(raw: Raw) -> Self {
        raw.0
    }
}

impl Call for Raw {
    type Output = wire::Response;

    fn decode(response: wire::Response) -> core::result::Result<Self::Output, CallError> {
        Ok(response)
    }
}

impl NodeHandle {
    pub(crate) fn new(connection: Connection, id: NodeId, remote: bool) -> Self {
        Self {
            connection: connection.clone(),
            id,
            remote,
            timeout: None,
            catalog: Arc::default(),
            descriptor: Arc::default(),
            lease: Arc::new(LeaseRelease {
                connection,
                node: id,
                used: AtomicBool::new(false),
                runtime: tokio::runtime::Handle::try_current().ok(),
            }),
        }
    }

    pub async fn connect(selector: DeviceSelector) -> Result<Self> {
        let devices = usb_devices()?;
        match select_device(devices, &selector) {
            Ok(device) => Self::open(&device).await,
            Err(Error::DeviceNotFound) => Self::open_unlisted(&selector).await,
            Err(error) => Err(error),
        }
    }

    pub(crate) async fn connect_gateway(selector: DeviceSelector) -> Result<Self> {
        let devices = usb_devices()?;
        match select_device(devices.clone(), &selector) {
            Ok(device) => Self::open(&device).await,
            Err(Error::AmbiguousDevices(_)) if selector == DeviceSelector::Only => Self::connect_only_coordinator(devices).await,
            Err(Error::DeviceNotFound) => Self::open_unlisted(&selector).await,
            Err(error) => Err(error),
        }
    }

    /// Opens a port that does not enumerate as a Hyphos USB device, such as a USB-serial bridge, a forwarded port, or
    /// a node simulated on the host, and learns the node's ID from `node.describe` sent to [`NodeId::BROADCAST`].
    async fn open_unlisted(selector: &DeviceSelector) -> Result<Self> {
        let DeviceSelector::Port(port) = selector else {
            return Err(Error::DeviceNotFound);
        };
        // A port that cannot be opened is not a device here, so the caller sees the same error as before.
        let connection = Connection::open(port).await.map_err(|error| {
            tracing::debug!(%port, %error, "unlisted port could not be opened");
            Error::DeviceNotFound
        })?;
        let description = Self::new(connection.clone(), NodeId::BROADCAST, false).describe().await?;
        Ok(Self::new(connection, description.info.id, false))
    }

    async fn open(device: &UsbDevice) -> Result<Self> {
        let connection = Connection::open(&device.port).await?;
        Ok(Self::new(connection, device.id, false))
    }

    async fn connect_only_coordinator(mut devices: Vec<UsbDevice>) -> Result<Self> {
        devices.sort_by_key(|device| device.id.0);
        let mut probes = Vec::with_capacity(devices.len());
        for device in &devices {
            probes.push(Self::probe(device).await);
        }
        Self::select_probed(&devices, probes).await
    }

    async fn probe(device: &UsbDevice) -> Option<(Self, Option<NodeDescription>)> {
        let node = match Self::open(device).await {
            Ok(node) => node,
            Err(error) => {
                tracing::warn!(node = device.id.0, port = %device.port, %error, "gateway probe could not open USB device");
                return None;
            }
        };
        // Probe a clone, not `node` itself: `with_timeout` mutates the
        // handle it is called on, and the kept `node` must keep the default
        // timeout it will serve real requests under once selected. Bound to
        // `described` before constructing the returned tuple so the clone's
        // temporary provably drops right here, leaving `node` the sole
        // owner of its connection for `select_probed`'s eventual
        // `Connection::close`.
        let described = node.clone().with_timeout(PROBE_TIMEOUT).describe().await;
        if let Err(error) = &described {
            tracing::warn!(node = device.id.0, port = %device.port, %error, "gateway probe could not describe USB device");
        }
        Some((node, described.ok()))
    }

    pub(crate) async fn select_probed(devices: &[UsbDevice], probes: Vec<Option<(Self, Option<NodeDescription>)>>) -> Result<Self> {
        let descriptions: Vec<_> = probes.iter().map(|probe| probe.as_ref().and_then(|(_, description)| description.clone())).collect();
        let selected = select_coordinator(devices, &descriptions);
        let mut winner = None;
        for (node, _) in probes.into_iter().flatten() {
            match &selected {
                Ok(id) if node.id == *id => winner = Some(node),
                _ => node.close().await,
            }
        }
        selected.map(|_| winner.expect("select_coordinator only returns an id present among the probed candidates"))
    }

    pub(crate) async fn close(self) {
        let Self { connection, id, lease, .. } = self;
        // Release here, not from the guard: closing needs the connection's only owner.
        if lease.used.swap(false, Ordering::Relaxed) {
            let _ = connection.call(id, DEFAULT_TIMEOUT, node::ReleaseLease).await;
        }
        drop(lease);
        connection.close().await;
    }

    #[must_use]
    pub const fn id(&self) -> NodeId {
        self.id
    }

    #[must_use]
    pub const fn is_remote(&self) -> bool {
        self.remote
    }

    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub async fn request<C: Call>(&self, call: C) -> Result<C::Output> {
        self.call_extended(call, false).await
    }

    async fn call_extended<C: Call>(&self, call: C, extended: bool) -> Result<C::Output> {
        let timeout = self.timeout.unwrap_or(if extended || self.remote { EXTENDED_TIMEOUT } else { DEFAULT_TIMEOUT });
        let result = self.connection.call(self.id, timeout, call).await;
        if let Err(error) = &result {
            tracing::warn!(node = self.id.0, remote = self.remote, request = core::any::type_name::<C>(), timeout_ms = timeout.as_millis(), %error, "node request failed");
        }
        result
    }

    pub async fn describe(&self) -> Result<NodeDescription> {
        self.request(node::Describe).await
    }

    /// The operations and events this node serves, fetched afresh page by page and cached for operation calls.
    pub async fn catalog(&self) -> Result<NodeCatalog> {
        let mut catalog = NodeCatalog::default();
        let mut start = 0;
        loop {
            let page = self.request(node::Catalog { start }).await?;
            if !catalog.extend(&page) {
                return Err(Error::UnexpectedResponse);
            }
            match page.next() {
                Some(next) => start = next,
                None => break,
            }
        }
        *self.catalog.lock().unwrap_or_else(PoisonError::into_inner) = Some(catalog.clone());
        Ok(catalog)
    }

    /// Calls operation `O` with its typed request; the node's catalog resolves its identifier.
    ///
    /// ```ignore
    /// node.call::<motion::Stop>(&motion::Stop { lane }).await?;
    /// ```
    /// Calls operation `O` and waits for its invocation to complete.
    pub async fn call<O: Operation>(&self, request: &O::Request) -> Result<O::Response> {
        self.start::<O>(request).await?.response::<O::Response>().await
    }

    /// Calls operation `O` and returns its invocation, completed already when the handler finished at once.
    pub async fn start<O: Operation>(&self, request: &O::Request) -> Result<Invocation> {
        let definition = O::DEFINITION;
        let response = self
            .send_operation(definition.metadata.identifier, definition.key, definition.fingerprint, |operation| {
                OperationCall::new::<O>(operation, request).map_err(Error::from)
            })
            .await?;
        self.started(response)
    }

    /// The node's descriptor: its metadata, lanes, peripherals, operations and events.
    ///
    /// One `node.descriptor` read learns the descriptor's fingerprint; a descriptor this process already fetched for
    /// that fingerprint is reused, and any other is read chunk by chunk, over the mesh in radio-sized windows.
    pub async fn descriptor(&self) -> Result<Arc<NodeDescriptor>> {
        let first = self.request(node::ReadDescriptor { offset: 0, length: 0 }).await?;
        let descriptor = if let Some(descriptor) = crate::operations::cached(first.fingerprint, first.total) {
            descriptor
        } else {
            let descriptor = Arc::new(self.read_descriptor(first.clone()).await?);
            crate::operations::cache_descriptor(first.fingerprint, first.total, descriptor.clone());
            descriptor
        };
        *self.descriptor.lock().unwrap_or_else(PoisonError::into_inner) = Some(descriptor.clone());
        Ok(descriptor)
    }

    /// Reads the rest of a descriptor whose first window is `first`, checking it against the fingerprint.
    async fn read_descriptor(&self, first: DescriptorChunk) -> Result<NodeDescriptor> {
        if first.total > MAX_DESCRIPTOR_BYTES {
            return Err(Error::UnexpectedResponse);
        }
        let mut bytes = Vec::new();
        let mut chunk = first.clone();
        loop {
            if chunk.fingerprint != first.fingerprint || chunk.total != first.total || u32::try_from(bytes.len()).ok() != Some(chunk.offset)
            {
                // The node was reflashed while it was read; the next call reads it afresh.
                return Err(Error::UnexpectedResponse);
            }
            bytes.extend_from_slice(&chunk.bytes);
            let Some(offset) = chunk.next() else { break };
            chunk = self.request(node::ReadDescriptor { offset, length: 0 }).await?;
        }
        if u32::try_from(bytes.len()).ok() != Some(first.total) || descriptor_fingerprint(&bytes) != first.fingerprint {
            return Err(Error::UnexpectedResponse);
        }
        NodeDescriptor::decode(&bytes)
    }

    /// Calls an operation by its dotted identifier with a JSON body, waits for it, and returns its JSON response.
    ///
    /// The node's own descriptor supplies the operation's schemas, so any node is callable by name.
    pub async fn operation(&self, identifier: &str, body: &serde_json::Value) -> Result<serde_json::Value> {
        let (invocation, descriptor) = self.start_described(identifier, body).await?;
        let snapshot = invocation.completed().await?;
        descriptor.decode_response(snapshot.response.as_deref().ok_or(Error::UnexpectedResponse)?)
    }

    /// Calls an operation by its dotted identifier with a JSON body and returns its invocation.
    pub async fn start_operation(&self, identifier: &str, body: &serde_json::Value) -> Result<Invocation> {
        self.start_described(identifier, body).await.map(|(invocation, _)| invocation)
    }

    async fn start_described(&self, identifier: &str, body: &serde_json::Value) -> Result<(Invocation, OperationDescriptor)> {
        // An operation call may take the node's lease, so dropping this handle's last clone releases it.
        self.lease.used.store(true, Ordering::Relaxed);
        // One retry with a fresh descriptor: the node may have been reflashed since it was read.
        for refreshed in [false, true] {
            let cached = if refreshed { None } else { self.descriptor.lock().unwrap_or_else(PoisonError::into_inner).clone() };
            let descriptor = match cached {
                Some(descriptor) => descriptor,
                None => self.descriptor().await?,
            };
            let Some((operation, described)) = descriptor.operation(identifier) else {
                if refreshed {
                    return Err(Error::OperationMissing {
                        node: self.id,
                        operation: identifier.to_owned(),
                    });
                }
                continue;
            };
            let encoded = described.encode(body)?;
            let call = OperationCall {
                operation,
                check: described.fingerprint().check(),
                admission: described.admission(),
                payload: Payload::from_slice(&encoded).map_err(|_| Error::InvalidArgument("the operation body exceeds one packet"))?,
            };
            let response = self.call_extended(Raw(call.into()), false).await?;
            if !refreshed && response == wire::Response::Error(hyphos_protocol::error::Error::UnknownOperation) {
                continue;
            }
            return Ok((self.started(response)?, described.clone()));
        }
        unreachable!("the refreshed attempt always returns")
    }

    fn started(&self, response: wire::Response) -> Result<Invocation> {
        match response {
            wire::Response::Operation(snapshot) => Ok(Invocation {
                node: self.clone(),
                id: snapshot.id,
                settled: snapshot.is_settled().then_some(snapshot),
            }),
            wire::Response::Error(error) => Err(error.into()),
            _ => Err(Error::UnexpectedResponse),
        }
    }

    async fn send_operation(
        &self, identifier: &str, key: Key, fingerprint: Fingerprint, encode: impl Fn(u8) -> Result<OperationCall>,
    ) -> Result<wire::Response> {
        // An operation call may take the node's lease, so dropping this handle's last clone releases it.
        self.lease.used.store(true, Ordering::Relaxed);
        // One retry with a fresh catalog: the node may have been reflashed with other operations since it was cached.
        for refreshed in [false, true] {
            let cached = if refreshed { None } else { self.catalog.lock().unwrap_or_else(PoisonError::into_inner).clone() };
            let catalog = match cached {
                Some(catalog) => catalog,
                None => self.catalog().await?,
            };
            let (operation, device) = catalog.operation(key).ok_or_else(|| Error::OperationMissing {
                node: self.id,
                operation: identifier.to_owned(),
            })?;
            if device != fingerprint {
                if refreshed {
                    return Err(Error::OperationMismatch {
                        node: self.id,
                        operation: identifier.to_owned(),
                        host: fingerprint,
                        device,
                    });
                }
                continue;
            }
            let response = self.call_extended(Raw(encode(operation)?.into()), false).await?;
            if !refreshed && response == wire::Response::Error(hyphos_protocol::error::Error::UnknownOperation) {
                continue;
            }
            return Ok(response);
        }
        unreachable!("the refreshed attempt always returns")
    }

    pub async fn status(&self) -> Result<NodeStatus> {
        self.request(node::Status).await
    }

    pub async fn identify(&self) -> Result<()> {
        self.request(node::Identify).await
    }

    pub async fn diagnostics(&self) -> Result<NodeDiagnostics> {
        self.request(node::ReadDiagnostics).await
    }

    pub async fn journal_page(&self, after_sequence: u32) -> Result<JournalPage> {
        self.call_extended(node::ReadJournal { after_sequence }, true).await
    }

    pub async fn journal(&self) -> Result<Vec<JournalEntry>> {
        let mut cursor = journal::Cursor::new();
        let mut entries = Vec::new();
        let mut target = None;
        loop {
            let batch = cursor.next(self).await?;
            let target = *target.get_or_insert(cursor.latest());
            if batch.is_empty() {
                break;
            }
            entries.extend(batch);
            if cursor.position() >= target {
                break;
            }
        }
        Ok(entries)
    }

    /// Sets an auxiliary GPIO through `hyphos.gpio.configure`.
    pub async fn configure_aux_gpio(&self, gpio: AuxGpioId, mode: AuxGpioMode) -> Result<()> {
        if !gpio.is_valid() {
            return Err(Error::AuxGpio { gpio, reason: AuxGpioError::InvalidId });
        }
        self.call::<gpio::Configure>(&gpio::Configure { gpio, mode }).await.map(drop)
    }

    /// Starts a pulse on an auxiliary GPIO through `hyphos.gpio.pulse`; the invocation settles when it ends.
    pub async fn pulse_aux_gpio(&self, gpio: AuxGpioId, duration: Duration) -> Result<Invocation> {
        if !gpio.is_valid() {
            return Err(Error::AuxGpio { gpio, reason: AuxGpioError::InvalidId });
        }
        let duration_ms = u32::try_from(duration.as_millis()).map_err(|_| Error::AuxGpio {
            gpio,
            reason: AuxGpioError::InvalidDuration,
        })?;
        if duration_ms == 0 || duration_ms > node::MAX_AUX_GPIO_PULSE_MS || !duration.subsec_nanos().is_multiple_of(1_000_000) {
            return Err(Error::AuxGpio {
                gpio,
                reason: AuxGpioError::InvalidDuration,
            });
        }
        self.start::<gpio::Pulse>(&gpio::Pulse { gpio, duration_ms }).await
    }

    pub async fn restart(&self, bootloader: Option<Bootloader>) -> Result<()> {
        self.request(node::Restart { bootloader }).await
    }

    pub async fn invocation_status(&self, invocation: InvocationId) -> Result<InvocationSnapshot> {
        self.request(node::InvocationStatus { invocation }).await
    }

    pub async fn poll(&self) -> Result<()> {
        self.request(node::Poll).await
    }

    /// Takes the node's lease, or renews it, for `duration` of silence (60 s by default; 1 s to 10 min).
    ///
    /// Any write takes a free lease implicitly; acquire first to hold the node before writing, or to change how
    /// long it lasts. The last clone of this handle releases it when dropped; [`NodeHandle::release_lease`]
    /// releases it at once.
    pub async fn acquire_lease(&self, duration: Option<Duration>) -> Result<LeaseStatus> {
        let duration_ms = duration
            .map(|duration| u32::try_from(duration.as_millis()).map_err(|_| Error::InvalidArgument("a lease lasts at most 10 minutes")))
            .transpose()?;
        self.lease.used.store(true, Ordering::Relaxed);
        self.request(node::AcquireLease { duration_ms }).await
    }

    /// Ends this host's lease on the node; the node cancels the work started under it and cleans up.
    pub async fn release_lease(&self) -> Result<()> {
        self.request(node::ReleaseLease).await?;
        self.lease.used.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Every peripheral the node declared, named, in boot order: one `node.peripheral` read per entry of
    /// [`NodeDescription::peripherals`].
    pub async fn peripherals(&self) -> Result<Vec<PeripheralReport>> {
        let description = self.describe().await?;
        let mut reports = Vec::with_capacity(description.peripherals.len());
        for index in 0..description.peripherals.len() {
            let index = u8::try_from(index).map_err(|_| Error::UnexpectedResponse)?;
            reports.push(self.request(node::ReadPeripheral { index }).await?);
        }
        Ok(reports)
    }

    /// Reads who holds the node's lease and how long it has left.
    pub async fn lease(&self) -> Result<LeaseStatus> {
        self.request(node::ReadLease).await
    }

    async fn roster_entry(&self) -> Result<Option<NodeSummary>> {
        let after = Some(NodeId(self.id.0.saturating_sub(1)));
        let page: gateway::NodePage = self.request(gateway::Nodes { after }).await?;
        Ok(page.nodes.into_iter().find(|summary| summary.info.id == self.id))
    }

    #[must_use]
    pub fn invocation(&self, id: InvocationId) -> Invocation {
        Invocation { node: self.clone(), id, settled: None }
    }

    pub(crate) async fn gateway(&self) -> Result<GatewayNode> {
        let info = self.describe().await?.info;
        if info.identifier != crate::kinds::GATEWAY {
            tracing::warn!(node = self.id.0, actual = %info.identifier, expected = crate::kinds::GATEWAY, "gateway connection selected another node");
            return Err(Error::Unsupported);
        }
        Ok(GatewayNode::new(self.clone()))
    }

    pub(crate) fn peer(&self, id: NodeId) -> Self {
        Self::new(self.connection.clone(), id, id != self.id || self.remote)
    }
}

impl Drop for LeaseRelease {
    fn drop(&mut self) {
        if !self.used.load(Ordering::Relaxed) {
            return;
        }
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        let connection = self.connection.clone();
        let node = self.node;
        // Fire and forget: the lease's expiry is the guarantee if this never arrives.
        drop(runtime.spawn(async move {
            if let Err(error) = connection.call(node, DEFAULT_TIMEOUT, node::ReleaseLease).await {
                tracing::debug!(node = node.0, %error, "lease release on drop failed");
            }
        }));
    }
}

impl Invocation {
    /// Requests cancellation and returns the invocation as cancellation left it; await `settled` for its final state.
    pub async fn cancel(&self) -> Result<InvocationSnapshot> {
        self.node.request(node::CancelInvocation { invocation: self.id }).await
    }

    #[must_use]
    pub const fn id(&self) -> InvocationId {
        self.id
    }

    pub async fn status(&self) -> Result<InvocationSnapshot> {
        self.node.invocation_status(self.id).await
    }

    pub async fn completed(&self) -> Result<InvocationSnapshot> {
        let snapshot = self.settled().await?;
        match snapshot.state {
            InvocationState::Stopped => Err(Error::InvocationStopped(self.id)),
            _ => Ok(snapshot),
        }
    }

    /// Waits for the invocation to complete and decodes its response.
    pub async fn response<T: serde::de::DeserializeOwned>(&self) -> Result<T> {
        let snapshot = self.completed().await?;
        decode_payload(snapshot.response.as_deref().ok_or(Error::UnexpectedResponse)?).map_err(Error::from)
    }

    pub async fn settled(&self) -> Result<InvocationSnapshot> {
        if let Some(snapshot) = &self.settled {
            return match snapshot.state {
                InvocationState::Failed => Err(Error::InvocationFailed(self.id)),
                _ => Ok(snapshot.clone()),
            };
        }
        let mut unreachable_since: Option<std::time::Instant> = None;
        let mut next_roster_check = self.node.is_remote().then(|| tokio::time::Instant::now() + ROSTER_SILENCE_CHECK_INTERVAL);
        loop {
            // A directly attached node's poll drives its local event queue
            // with cumulative acknowledgment, so completion events surface
            // promptly; the snapshot then reconciles the observed state. A
            // remote node's events already reach the gateway without this
            // call, so only the (zero-air-cost) cached status is read.
            let outcome = async {
                if !self.node.is_remote() {
                    self.node.poll().await?;
                }
                self.status().await
            }
            .await;
            let snapshot = match outcome {
                Ok(snapshot) => {
                    unreachable_since = None;
                    snapshot
                }
                Err(error @ (Error::Unavailable | Error::Timeout)) => {
                    let since = *unreachable_since.get_or_insert_with(std::time::Instant::now);
                    if since.elapsed() > UNREACHABLE_PATIENCE {
                        return Err(error);
                    }
                    tokio::time::sleep(COMPLETION_POLL_INTERVAL).await;
                    continue;
                }
                Err(error) => return Err(error),
            };
            match snapshot.state {
                InvocationState::Active => {
                    if let Some(deadline) = next_roster_check {
                        let now = tokio::time::Instant::now();
                        if now >= deadline {
                            next_roster_check = Some(now + ROSTER_SILENCE_CHECK_INTERVAL);
                            self.check_roster_silence().await?;
                        }
                    }
                    tokio::time::sleep(COMPLETION_POLL_INTERVAL).await;
                }
                InvocationState::Failed => return Err(Error::InvocationFailed(self.id)),
                InvocationState::Completed | InvocationState::Stopped => return Ok(snapshot),
            }
        }
    }

    async fn check_roster_silence(&self) -> Result<()> {
        match self.node.roster_entry().await {
            Ok(Some(summary)) if summary.silent_for_s > UNREACHABLE_SILENCE_S => Err(Error::NodeUnreachable {
                node: self.node.id(),
                silent_for_s: summary.silent_for_s,
            }),
            Ok(_) | Err(Error::Unavailable | Error::Timeout) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/* === Public Functions === */

/// Asks the selected USB node to enter its bootloader through maintenance contract v1, without the wire protocol.
///
/// Boards flashed before the contract ignore the touch, so callers fall back to a protocol restart when no
/// bootloader appears.
pub async fn touch_bootloader(selector: DeviceSelector) -> Result<UsbDevice> {
    let device = select_device(usb_devices()?, &selector)?;
    crate::transport::touch_bootloader(&device.port).await?;
    Ok(device)
}

/* === Private Functions === */

fn select_device(mut devices: Vec<UsbDevice>, selector: &DeviceSelector) -> Result<UsbDevice> {
    devices.sort_by_key(|device| device.id.0);
    match selector {
        DeviceSelector::Id(id) => devices.into_iter().find(|device| device.id == *id).ok_or(Error::DeviceIdNotFound(*id)),
        DeviceSelector::Port(port) => devices.into_iter().find(|device| device.port == *port).ok_or(Error::DeviceNotFound),
        DeviceSelector::Only => match devices.len() {
            0 => Err(Error::DeviceNotFound),
            1 => Ok(devices.remove(0)),
            _ => Err(Error::AmbiguousDevices(devices.iter().map(Into::into).collect())),
        },
    }
}

fn select_coordinator(devices: &[UsbDevice], probes: &[Option<NodeDescription>]) -> Result<NodeId> {
    let coordinators: Vec<&UsbDevice> = devices
        .iter()
        .zip(probes)
        .filter_map(|(device, probe)| {
            let description = probe.as_ref()?;
            (description.info.identifier == crate::kinds::GATEWAY).then_some(device)
        })
        .collect();
    match coordinators.len() {
        0 => Err(Error::DeviceNotFound),
        1 => Ok(coordinators[0].id),
        _ => Err(Error::AmbiguousDevices(coordinators.into_iter().map(Into::into).collect())),
    }
}

/* === Tests === */

#[cfg(test)]
mod tests {

    use super::*;
    use crate::testing;

    fn device(id: u32, name: &str) -> UsbDevice {
        UsbDevice {
            id: NodeId(id),
            label: name.to_owned(),
            port: format!("/dev/tty.fake-{id}"),
        }
    }

    fn description(coordinator: bool) -> NodeDescription {
        let mut info = testing::info(NodeId(0));
        info.identifier = crate::kinds::node_identifier(if coordinator { crate::kinds::GATEWAY } else { "hyphos.sidecar" }).unwrap();
        NodeDescription {
            info,
            label: "Sidecar".try_into().unwrap(),
            peripherals: heapless::Vec::new(),
            operations: hyphos_protocol::operation::OperationSet::EMPTY,
        }
    }

    #[test]
    fn sole_coordinator_selected() {
        let devices = [device(273_282, "Gateway"), device(566_114, "Rotator")];
        let probes = [Some(description(true)), Some(description(false))];
        assert_eq!(select_coordinator(&devices, &probes).unwrap(), NodeId(273_282));
    }

    #[test]
    fn zero_coordinators_ambiguous() {
        let devices = [device(273_282, "Rotator"), device(566_114, "Sidecar")];
        let probes = [Some(description(false)), Some(description(false))];
        assert!(matches!(select_coordinator(&devices, &probes), Err(Error::DeviceNotFound)));
    }

    #[test]
    fn failed_probe_coordinator() {
        let devices = [device(273_282, "Gateway"), device(566_114, "Dead")];
        let probes = [Some(description(true)), None];
        assert_eq!(select_coordinator(&devices, &probes).unwrap(), NodeId(273_282));
    }

    #[test]
    fn several_coordinators_listed() {
        let devices = [device(111_111, "Gateway A"), device(222_222, "Rotator"), device(333_333, "Gateway B")];
        let probes = [Some(description(true)), Some(description(false)), Some(description(true))];
        let Err(Error::AmbiguousDevices(candidates)) = select_coordinator(&devices, &probes) else {
            panic!("expected an ambiguous-devices error");
        };
        assert_eq!(
            candidates.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![NodeId(111_111), NodeId(333_333)],
            "the non-coordinator candidate must not appear in the ambiguity list"
        );
    }

    #[test]
    fn no_candidates_found() {
        assert!(matches!(select_coordinator(&[], &[]), Err(Error::DeviceNotFound)));
    }
}
