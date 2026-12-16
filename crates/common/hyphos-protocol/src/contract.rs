/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Operation and event contracts: the typed vocabulary nodes serve and hosts call.
//
// The node runtime is the host: it admits, dispatches and tracks every operation. A node declares its operations and
// events as Rust types implementing [`Operation`] and [`Event`], each with a dotted identifier such as
// `hyphos.gpio.pulse`. A node lists its operations in order; operation `n` takes the one-byte identifier
// `OPERATION_BASE + n`, and event `n` takes the event kind `OPERATION_BASE + n`. `node.catalog` reports both lists, so
// hosts resolve an identifier per node, and gateways forward operations without decoding them.
//
// An operation's fingerprint hashes its identifier, rules and the postcard schemas of its request and response; an
// event's fingerprint hashes its identifier and schema. Every operation call carries a check byte derived from the
// fingerprint, so a node refuses a call encoded for another build of the operation.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::{fmt, time::Duration};

// Third Party Imports
use postcard_schema::{
    Schema,
    schema::{DataModelType, DataModelVariant, NamedType},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};

// Local Imports
use crate::error::Error;

/* === Constants === */

/// The first identifier a node operation or event can take; identifiers below it belong to the node runtime.
pub const OPERATION_BASE: u8 = 0x40;

/// One past the last identifier a node operation or event can take; `0xFF` stays reserved for error responses.
pub const OPERATION_END: u8 = 0xFF;

/// The last identifier a node operation or event can take.
pub const OPERATION_LAST: u8 = OPERATION_END - 1;

/// The most operations, and separately the most events, one node declares.
pub const MAX_OPERATIONS: usize = (OPERATION_END - OPERATION_BASE) as usize;

/// The largest encoded operation request, response or event body.
pub const MAX_PAYLOAD: usize = crate::wire::mesh::MAX_PACKET_SIZE;

/// The longest dotted operation or event identifier.
pub const MAX_IDENTIFIER: usize = 48;

/// The catalog entries one `node.catalog` page carries; a full page fits one radio packet.
pub const CATALOG_PAGE: usize = 8;

/// The priority an operation gets unless it declares one; lower numbers are more important.
pub const DEFAULT_PRIORITY: u8 = 128;

/// Gateways schedule operations below this priority ahead of queued interactive traffic.
pub const URGENT_PRIORITY: u8 = 64;

pub(crate) const FNV_OFFSET: u32 = 0x811C_9DC5;
const FNV_PRIME: u32 = 0x0100_0193;

/* === Macros === */

/* === Type Aliases === */

pub type Payload = heapless::Vec<u8, MAX_PAYLOAD>;

/* === Structs === */

/// Descriptive facts about a node, operation or event, after the Harmos metadata shape.
///
/// Only the identifier reaches the wire, through keys and fingerprints; the rest documents the contract for hosts and
/// descriptors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Metadata {
    /// A dotted identifier such as `hyphos.gpio.pulse`: two or more `[a-z][a-z0-9_]*` segments.
    pub identifier: &'static str,

    pub label: &'static str,

    pub description: &'static str,

    pub tags: &'static [&'static str],
}

/// One operation as a node serves it: its metadata, key, fingerprint and admission rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OperationDefinition {
    pub metadata: Metadata,

    pub key: Key,

    pub fingerprint: Fingerprint,

    pub usb: bool,

    pub mesh: bool,

    pub write: bool,

    /// Lower numbers are more important; `0` is reserved for the runtime.
    pub priority: u8,

    /// The runtime cancels an invocation of this operation that runs longer.
    pub timeout: Option<Duration>,

    /// The postcard schema of the request body.
    pub request: &'static NamedType,

    /// The postcard schema of the response body.
    pub response: &'static NamedType,
}

/// One event as a node emits it: its metadata, key and fingerprint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventDefinition {
    pub metadata: Metadata,

    pub key: Key,

    pub fingerprint: Fingerprint,

    /// The postcard schema of the event body.
    pub schema: &'static NamedType,
}

/// The stable 32-bit key of a dotted identifier.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Key(pub u32);

/// A hash over an operation's or event's identifier, rules and payload schemas.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Fingerprint(pub u32);

/// Gateway scheduling facts for one operation call, copied from its operation definition.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct Admission {
    pub priority: u8,
}

/// A serial lane a node declares: invocations holding it run one at a time, while different lanes run in parallel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lane {
    pub metadata: Metadata,
}

/// One catalog entry: an operation or event as a node reports it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub key: Key,

    pub fingerprint: Fingerprint,
}

/// A node's operations and events.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Catalog {
    pub operations: &'static [OperationDefinition],

    pub events: &'static [EventDefinition],
}

/// One page of a node's catalog; the answer to `node.catalog`.
///
/// Entries index one list: operations first, then events. Entry `start + n` is operation `start + n` while below
/// `operations`, and event `start + n - operations` after that.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct CatalogPage {
    pub operations: u8,

    pub events: u8,

    pub start: u8,

    pub entries: heapless::Vec<CatalogEntry, CATALOG_PAGE>,
}

/// An operation addressed by its per-node identifier; the body is the request's postcard encoding.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct OperationCall {
    pub operation: u8,

    pub check: u8,

    pub admission: Admission,

    pub payload: Payload,
}

/// A node event tagged with its per-node kind; the body is the event's postcard encoding.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct NodeEvent {
    pub kind: u8,

    pub payload: Payload,
}

/* === Enums === */

/* === Traits === */

/// An operation a node serves: its request and response types, metadata and admission rules.
///
/// ```ignore
/// pub struct Blink;
///
/// impl Operation for Blink {
///     type Request = BlinkRequest;
///     type Response = ();
///
///     const METADATA: Metadata = Metadata::new("acme.lamp.blink", "Blink");
///     const WRITE: bool = true;
/// }
/// ```
pub trait Operation: 'static {
    type Request: Serialize + DeserializeOwned + Schema;

    type Response: Serialize + DeserializeOwned + Schema;

    const METADATA: Metadata;

    /// Whether hosts may call it over USB.
    const USB: bool = true;

    /// Whether hosts may call it through a gateway.
    const MESH: bool = true;

    /// Whether it changes node state.
    const WRITE: bool = false;

    /// Lower numbers are more important; it orders gateway forwarding and lane admission, and gateways schedule
    /// below [`URGENT_PRIORITY`] ahead of other traffic.
    const PRIORITY: u8 = DEFAULT_PRIORITY;

    /// The runtime cancels an invocation that runs longer, then runs its cleanup.
    const TIMEOUT: Option<Duration> = None;

    /// Derived from the items above; a malformed declaration fails the build wherever this is evaluated.
    const DEFINITION: OperationDefinition = OperationDefinition::of::<Self>();
}

/// An event a node emits.
pub trait Event: Serialize + DeserializeOwned + Schema + 'static {
    const METADATA: Metadata;

    /// Derived from the items above; a malformed declaration fails the build wherever this is evaluated.
    const DEFINITION: EventDefinition = EventDefinition::of::<Self>();
}

/// A tuple of events, in kind order: `(A, B, ..)`.
pub trait Events {
    const DEFINITIONS: &'static [EventDefinition];
}

/* === Implementations === */

impl Metadata {
    #[must_use]
    pub const fn new(identifier: &'static str, label: &'static str) -> Self {
        Self {
            identifier,
            label,
            description: "",
            tags: &[],
        }
    }

    #[must_use]
    pub const fn description(mut self, description: &'static str) -> Self {
        self.description = description;
        self
    }

    #[must_use]
    pub const fn tags(mut self, tags: &'static [&'static str]) -> Self {
        self.tags = tags;
        self
    }
}

impl OperationDefinition {
    /// Validates an operation declaration and derives its key and fingerprint; [`Operation::DEFINITION`] calls it.
    #[must_use]
    pub const fn of<O: Operation + ?Sized>() -> Self {
        let identifier = O::METADATA.identifier;
        assert!(
            is_identifier(identifier),
            "operation identifiers are dotted lowercase segments, such as `acme.lamp.blink`, of at most 48 bytes"
        );
        assert!(O::USB || O::MESH, "an operation is callable over USB, the mesh, or both");
        assert!(O::PRIORITY > 0, "priority 0 is reserved for the runtime");
        let timeout = match O::TIMEOUT {
            Some(timeout) => {
                assert!(timeout.as_millis() > 0 && timeout.as_millis() <= u32::MAX as u128, "a timeout is 1 ms to 49 days");
                #[expect(clippy::cast_possible_truncation, reason = "asserted to fit just above")]
                let millis = timeout.as_millis() as u32;
                millis
            }
            None => 0,
        };
        let mut hash = hash_str(FNV_OFFSET, identifier);
        hash = fnv(hash, &[O::USB as u8, O::MESH as u8, O::WRITE as u8, O::PRIORITY]);
        hash = fnv(hash, &timeout.to_le_bytes());
        hash = hash_type(hash, <O::Request as Schema>::SCHEMA);
        hash = hash_type(hash, <O::Response as Schema>::SCHEMA);
        Self {
            metadata: O::METADATA,
            key: Key::of(identifier),
            fingerprint: Fingerprint(hash),
            usb: O::USB,
            mesh: O::MESH,
            write: O::WRITE,
            priority: O::PRIORITY,
            timeout: O::TIMEOUT,
            request: <O::Request as Schema>::SCHEMA,
            response: <O::Response as Schema>::SCHEMA,
        }
    }

    #[must_use]
    pub const fn admission(&self) -> Admission {
        Admission { priority: self.priority }
    }

    /// The timeout in milliseconds; [`OperationDefinition::of`] bounds it to a `u32`.
    #[must_use]
    pub const fn timeout_ms(&self) -> Option<u32> {
        match self.timeout {
            #[expect(clippy::cast_possible_truncation, reason = "`of` asserts the timeout fits a u32")]
            Some(timeout) => Some(timeout.as_millis() as u32),
            None => None,
        }
    }

    #[must_use]
    pub const fn entry(&self) -> CatalogEntry {
        CatalogEntry {
            key: self.key,
            fingerprint: self.fingerprint,
        }
    }
}

impl EventDefinition {
    /// Validates an event declaration and derives its key and fingerprint; [`Event::DEFINITION`] calls it.
    #[must_use]
    pub const fn of<E: Event>() -> Self {
        let identifier = E::METADATA.identifier;
        assert!(
            is_identifier(identifier),
            "event identifiers are dotted lowercase segments, such as `acme.lamp.burnt_out`, of at most 48 bytes"
        );
        Self {
            metadata: E::METADATA,
            key: Key::of(identifier),
            fingerprint: Fingerprint(hash_type(hash_str(FNV_OFFSET, identifier), E::SCHEMA)),
            schema: E::SCHEMA,
        }
    }

    #[must_use]
    pub const fn entry(&self) -> CatalogEntry {
        CatalogEntry {
            key: self.key,
            fingerprint: self.fingerprint,
        }
    }
}

impl Key {
    /// The key of a dotted identifier: its 32-bit FNV-1a hash.
    #[must_use]
    pub const fn of(identifier: &str) -> Self {
        Self(fnv(FNV_OFFSET, identifier.as_bytes()))
    }
}

impl Fingerprint {
    /// The byte every call for this operation carries; it folds all four fingerprint bytes.
    #[must_use]
    pub const fn check(self) -> u8 {
        let [a, b, c, d] = self.0.to_le_bytes();
        a ^ b ^ c ^ d
    }
}

impl Admission {
    #[must_use]
    pub const fn is_urgent(self) -> bool {
        self.priority < URGENT_PRIORITY
    }
}

impl Default for Admission {
    fn default() -> Self {
        Self { priority: DEFAULT_PRIORITY }
    }
}

impl Lane {
    #[must_use]
    pub const fn new(identifier: &'static str, label: &'static str) -> Self {
        Self {
            metadata: Metadata::new(identifier, label),
        }
    }

    #[must_use]
    pub const fn description(self, description: &'static str) -> Self {
        Self {
            metadata: self.metadata.description(description),
        }
    }
}

impl Catalog {
    pub const EMPTY: Self = Self { operations: &[], events: &[] };

    /// Whether these lists fit one node: within the identifier range, with unique keys in each list.
    #[must_use]
    pub const fn fits(&self) -> bool {
        if self.operations.len() > MAX_OPERATIONS || self.events.len() > MAX_OPERATIONS {
            return false;
        }
        let mut index = 0;
        while index < self.operations.len() {
            let mut other = 0;
            while other < index {
                if self.operations[index].key.0 == self.operations[other].key.0 {
                    return false;
                }
                other += 1;
            }
            index += 1;
        }
        let mut index = 0;
        while index < self.events.len() {
            let mut other = 0;
            while other < index {
                if self.events[index].key.0 == self.events[other].key.0 {
                    return false;
                }
                other += 1;
            }
            index += 1;
        }
        true
    }

    /// The operation serving an identifier, with its index.
    #[must_use]
    pub fn resolve(&self, operation: u8) -> Option<(u8, &'static OperationDefinition)> {
        let index = operation.checked_sub(OPERATION_BASE)?;
        self.operations.get(usize::from(index)).map(|definition| (index, definition))
    }

    /// The kind an event takes on this node.
    #[must_use]
    pub fn event_kind(&self, key: Key) -> Option<u8> {
        let index = self.events.iter().position(|event| event.key == key)?;
        u8::try_from(index).ok().map(|index| OPERATION_BASE + index)
    }

    /// The page of entries starting at `start`.
    #[must_use]
    pub fn page(&self, start: u8) -> CatalogPage {
        let operations = self.operations.iter().map(OperationDefinition::entry);
        let events = self.events.iter().map(EventDefinition::entry);
        #[expect(clippy::cast_possible_truncation, reason = "`fits` bounds both lists below 256 entries")]
        let mut page = CatalogPage {
            operations: self.operations.len() as u8,
            events: self.events.len() as u8,
            start,
            entries: heapless::Vec::new(),
        };
        for entry in operations.chain(events).skip(usize::from(start)).take(CATALOG_PAGE) {
            let _ = page.entries.push(entry);
        }
        page
    }
}

impl CatalogPage {
    /// The index of the entry after this page, or `None` once the catalog is complete.
    #[must_use]
    pub fn next(&self) -> Option<u8> {
        let next = usize::from(self.start) + self.entries.len();
        if self.entries.is_empty() || next >= usize::from(self.operations) + usize::from(self.events) {
            return None;
        }
        u8::try_from(next).ok()
    }
}

impl OperationCall {
    /// Encodes a call to operation `O`, which the node's catalog placed at identifier `operation`.
    pub fn new<O: Operation>(operation: u8, request: &O::Request) -> Result<Self, Error> {
        if !(OPERATION_BASE..=OPERATION_LAST).contains(&operation) {
            return Err(Error::UnknownOperation);
        }
        Ok(Self {
            operation,
            check: O::DEFINITION.fingerprint.check(),
            admission: O::DEFINITION.admission(),
            payload: encode_payload(request)?,
        })
    }
}

impl NodeEvent {
    /// Encodes event `E`, which the node's catalog placed at `kind`.
    pub fn new<E: Event>(kind: u8, event: &E) -> Result<Self, Error> {
        if !(OPERATION_BASE..=OPERATION_LAST).contains(&kind) {
            return Err(Error::UnknownOperation);
        }
        Ok(Self { kind, payload: encode_payload(event)? })
    }
}

impl Events for () {
    const DEFINITIONS: &'static [EventDefinition] = &[];
}

macro_rules! events {
    ($($event:ident),+) => {
        impl<$($event: Event),+> Events for ($($event,)+) {
            const DEFINITIONS: &'static [EventDefinition] = &[$($event::DEFINITION),+];
        }
    };
}

events!(A);
events!(A, B);
events!(A, B, C);
events!(A, B, C, D);
events!(A, B, C, D, E);
events!(A, B, C, D, E, F);
events!(A, B, C, D, E, F, G);
events!(A, B, C, D, E, F, G, H);

impl fmt::Display for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:08x}", self.0)
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:08x}", self.0)
    }
}

// Keys And Fingerprints Encode As Four Fixed Little-Endian Bytes, Never As Varints.
impl Serialize for Key {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.to_le_bytes().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <[u8; 4]>::deserialize(deserializer).map(|bytes| Self(u32::from_le_bytes(bytes)))
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.to_le_bytes().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <[u8; 4]>::deserialize(deserializer).map(|bytes| Self(u32::from_le_bytes(bytes)))
    }
}

/* === Public Functions === */

/// Encodes an operation body; a body larger than [`MAX_PAYLOAD`] is a firmware or host defect reported as `Unavailable`.
pub fn encode_payload<T: Serialize + ?Sized>(value: &T) -> Result<Payload, Error> {
    let mut buffer = [0; MAX_PAYLOAD];
    let encoded = postcard::to_slice(value, &mut buffer).map_err(|_| Error::Unavailable)?;
    Payload::from_slice(encoded).map_err(|_| Error::Unavailable)
}

/// Decodes an operation body, refusing trailing bytes.
pub fn decode_payload<T: DeserializeOwned>(payload: &[u8]) -> Result<T, Error> {
    match postcard::take_from_bytes(payload) {
        Ok((value, [])) => Ok(value),
        _ => Err(Error::InvalidInput),
    }
}

/// Whether `identifier` is a dotted operation or event identifier: two or more `[a-z][a-z0-9_]*` segments, at most
/// [`MAX_IDENTIFIER`] bytes.
#[must_use]
pub const fn is_identifier(identifier: &str) -> bool {
    is_dotted_id(identifier, MAX_IDENTIFIER)
}

/// Whether `id` has two or more dotted `[a-z][a-z0-9_]*` segments and at most `max` bytes.
#[must_use]
pub const fn is_dotted_id(id: &str, max: usize) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > max {
        return false;
    }
    let mut segments = 0;
    let mut start = 0;
    let mut index = 0;
    while index <= bytes.len() {
        if index == bytes.len() || bytes[index] == b'.' {
            let (_, tail) = bytes.split_at(start);
            let (segment, _) = tail.split_at(index - start);
            if !is_segment(segment) {
                return false;
            }
            segments += 1;
            start = index + 1;
        }
        index += 1;
    }
    segments >= 2
}

/* === Private Functions === */

const fn is_segment(segment: &[u8]) -> bool {
    if segment.is_empty() || !segment[0].is_ascii_lowercase() {
        return false;
    }
    let mut index = 1;
    while index < segment.len() {
        let byte = segment[index];
        if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_') {
            return false;
        }
        index += 1;
    }
    true
}

pub(crate) const fn fnv(mut hash: u32, bytes: &[u8]) -> u32 {
    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u32;
        hash = hash.wrapping_mul(FNV_PRIME);
        index += 1;
    }
    hash
}

const fn hash_str(hash: u32, value: &str) -> u32 {
    #[expect(clippy::cast_possible_truncation, reason = "schema names are far shorter than 4 GiB")]
    let length = (value.len() as u32).to_le_bytes();
    fnv(fnv(hash, &length), value.as_bytes())
}

const fn hash_types(mut hash: u32, types: &[&NamedType]) -> u32 {
    #[expect(clippy::cast_possible_truncation, reason = "schemas hold far fewer than 4 billion members")]
    let length = (types.len() as u32).to_le_bytes();
    hash = fnv(hash, &length);
    let mut index = 0;
    while index < types.len() {
        hash = hash_type(hash, types[index]);
        index += 1;
    }
    hash
}

const fn hash_type(hash: u32, ty: &NamedType) -> u32 {
    hash_model(hash_str(hash, ty.name), ty.ty)
}

const fn hash_model(hash: u32, model: &DataModelType) -> u32 {
    // Each Data Model Shape Hashes Its Own Tag Ahead Of Its Members, Including Names, So A Renamed Field Changes The
    // Fingerprint Too: Hosts Map JSON Fields By Name.
    match model {
        DataModelType::Bool => fnv(hash, &[0]),
        DataModelType::I8 => fnv(hash, &[1]),
        DataModelType::U8 => fnv(hash, &[2]),
        DataModelType::I16 => fnv(hash, &[3]),
        DataModelType::I32 => fnv(hash, &[4]),
        DataModelType::I64 => fnv(hash, &[5]),
        DataModelType::I128 => fnv(hash, &[6]),
        DataModelType::U16 => fnv(hash, &[7]),
        DataModelType::U32 => fnv(hash, &[8]),
        DataModelType::U64 => fnv(hash, &[9]),
        DataModelType::U128 => fnv(hash, &[10]),
        DataModelType::Usize => fnv(hash, &[11]),
        DataModelType::Isize => fnv(hash, &[12]),
        DataModelType::F32 => fnv(hash, &[13]),
        DataModelType::F64 => fnv(hash, &[14]),
        DataModelType::Char => fnv(hash, &[15]),
        DataModelType::String => fnv(hash, &[16]),
        DataModelType::ByteArray => fnv(hash, &[17]),
        DataModelType::Option(inner) => hash_type(fnv(hash, &[18]), inner),
        DataModelType::Unit => fnv(hash, &[19]),
        DataModelType::UnitStruct => fnv(hash, &[20]),
        DataModelType::NewtypeStruct(inner) => hash_type(fnv(hash, &[21]), inner),
        DataModelType::Seq(inner) => hash_type(fnv(hash, &[22]), inner),
        DataModelType::Tuple(members) => hash_types(fnv(hash, &[23]), members),
        DataModelType::TupleStruct(members) => hash_types(fnv(hash, &[24]), members),
        DataModelType::Map { key, val } => hash_type(hash_type(fnv(hash, &[25]), key), val),
        DataModelType::Struct(fields) => {
            #[expect(clippy::cast_possible_truncation, reason = "schemas hold far fewer than 4 billion members")]
            let mut hash = fnv(fnv(hash, &[26]), &(fields.len() as u32).to_le_bytes());
            let mut index = 0;
            while index < fields.len() {
                hash = hash_type(hash_str(hash, fields[index].name), fields[index].ty);
                index += 1;
            }
            hash
        }
        DataModelType::Enum(variants) => {
            #[expect(clippy::cast_possible_truncation, reason = "schemas hold far fewer than 4 billion members")]
            let mut hash = fnv(fnv(hash, &[27]), &(variants.len() as u32).to_le_bytes());
            let mut index = 0;
            while index < variants.len() {
                hash = hash_str(hash, variants[index].name);
                hash = match variants[index].ty {
                    DataModelVariant::UnitVariant => fnv(hash, &[0]),
                    DataModelVariant::NewtypeVariant(inner) => hash_type(fnv(hash, &[1]), inner),
                    DataModelVariant::TupleVariant(members) => hash_types(fnv(hash, &[2]), members),
                    DataModelVariant::StructVariant(fields) => {
                        #[expect(clippy::cast_possible_truncation, reason = "schemas hold far fewer than 4 billion members")]
                        let mut hash = fnv(fnv(hash, &[3]), &(fields.len() as u32).to_le_bytes());
                        let mut field = 0;
                        while field < fields.len() {
                            hash = hash_type(hash_str(hash, fields[field].name), fields[field].ty);
                            field += 1;
                        }
                        hash
                    }
                };
                index += 1;
            }
            hash
        }
        DataModelType::Schema => fnv(hash, &[28]),
    }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::testing::motion;

    struct Probe;

    impl Operation for Probe {
        type Request = u8;

        type Response = ();

        const METADATA: Metadata = Metadata::new("acme.probe.run", "Run probe");

        const WRITE: bool = true;

        const PRIORITY: u8 = 16;

        const TIMEOUT: Option<Duration> = Some(Duration::from_secs(2));
    }

    #[test]
    fn identifiers_dotted() {
        assert!(is_identifier("hyphos.motion.move_to"));
        assert!(is_identifier("acme.relay_bank.v2"));
        assert!(!is_identifier("motion"));
        assert!(!is_identifier("Hyphos.motion"));
        assert!(!is_identifier("hyphos..motion"));
        assert!(!is_identifier("hyphos.motion."));
        assert!(!is_identifier("hyphos.2motion"));
        assert!(!is_identifier("a.bcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmn"));
    }

    #[test]
    fn keys_and_fingerprints_frozen() {
        // FNV-1a Over The Identifier; Changing The Hash Would Orphan Every Deployed Key.
        assert_eq!(Key::of("hyphos.motion"), Key(0x7869_2274));
        let mut bytes = [0; 8];
        assert_eq!(postcard::to_slice(&Key(0x0102_0304), &mut bytes).unwrap(), [4, 3, 2, 1]);
        assert_eq!(Fingerprint(0x0102_0304).check(), 4);
    }

    #[test]
    fn definitions_carry_rules() {
        let definition = Probe::DEFINITION;
        assert_eq!(definition.key, Key::of("acme.probe.run"));
        assert_eq!(definition.admission(), Admission { priority: 16 });
        assert_eq!(definition.timeout, Some(Duration::from_secs(2)));
        assert!(definition.admission().is_urgent() && definition.write && definition.usb && definition.mesh);
        assert!(!motion::MoveTo::DEFINITION.admission().is_urgent());
        assert!(motion::Stop::DEFINITION.admission().is_urgent());
        // The Fingerprint Covers Rules And Schemas, So Two Operations With One Request Type Still Differ.
        assert_ne!(motion::Stop::DEFINITION.fingerprint, motion::SetHome::DEFINITION.fingerprint);
    }

    #[test]
    fn catalog_pages() {
        let catalog = Catalog {
            operations: motion::OPERATIONS,
            events: &[<motion::Event as Event>::DEFINITION],
        };
        assert!(catalog.fits());
        assert!(
            !Catalog {
                operations: &[motion::MoveTo::DEFINITION, motion::MoveTo::DEFINITION],
                events: &[]
            }
            .fits()
        );
        assert_eq!(
            catalog.resolve(OPERATION_BASE + 3).map(|(index, definition)| (index, definition.key)),
            Some((3, motion::Stop::DEFINITION.key))
        );
        assert_eq!(catalog.resolve(OPERATION_BASE + 6), None);
        assert_eq!(catalog.resolve(0x3F), None);
        assert_eq!(catalog.event_kind(<motion::Event as Event>::DEFINITION.key), Some(OPERATION_BASE));
        let first = catalog.page(0);
        assert_eq!((first.operations, first.events, first.entries.len()), (6, 1, 7));
        assert_eq!(first.entries[6], <motion::Event as Event>::DEFINITION.entry());
        assert_eq!(first.next(), None);
        let tail = catalog.page(5);
        assert_eq!(tail.entries.len(), 2);
        assert_eq!(catalog.page(7).entries.len(), 0);
    }

    #[test]
    fn calls_carry_check() {
        let call = OperationCall::new::<motion::Stop>(0x53, &motion::Stop { lane: crate::node::LaneId(2) }).unwrap();
        assert_eq!(call.operation, 0x53);
        assert_eq!(call.check, motion::Stop::DEFINITION.fingerprint.check());
        assert!(call.admission.is_urgent());
        assert_eq!(call.payload.as_slice(), [2]);
        assert_eq!(OperationCall::new::<motion::Stop>(0x3F, &motion::Stop { lane: crate::node::LaneId(2) }), Err(Error::UnknownOperation));
        assert_eq!(decode_payload::<motion::Stop>(&[2, 0]), Err(Error::InvalidInput));
    }
}
