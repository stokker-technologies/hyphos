/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Host-side operation support: node descriptors and node catalogs for identifier-based calls.
//
// A typed call needs the operation's Rust type. An identifier-based call, such as `acme.relay.toggle` with a JSON
// object, needs only the operation's descriptor: its identifier, rules and postcard schemas. Every node serves its own
// descriptor through `node.descriptor`, so hosts call any node by name without registering anything. Descriptors
// serialize to JSON for offline tools.

/* === Modules === */

/* === Re-Exports === */

pub use hyphos_protocol::contract::{
    Admission, CatalogEntry, CatalogPage, Event, EventDefinition, Fingerprint, Key, Metadata, OPERATION_BASE, Operation,
    OperationDefinition,
};
pub use hyphos_protocol::descriptor::{DESCRIPTOR_CHUNK, Descriptor, DescriptorChunk, MESH_DESCRIPTOR_CHUNK};

/* === Imports === */

// Standard Library Imports
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

// Third Party Imports
use hyphos_protocol::{contract::is_identifier, node::FirmwareVersion, schema::schema::owned::OwnedNamedType};
use serde::{Deserialize, Serialize};

// Local Imports
use crate::{Error, Result};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

type DescriptorCache = HashMap<(Fingerprint, u32), Arc<NodeDescriptor>>;

/* === Structs === */

/// Everything a host needs to call an operation without linking its type.
///
/// Its fields follow the descriptor encoding in order, so a node's descriptor decodes straight into it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OperationDescriptor {
    pub identifier: String,

    pub label: String,

    #[serde(default)]
    pub description: String,

    #[serde(default)]
    pub tags: Vec<String>,

    pub fingerprint: u32,

    pub usb: bool,

    pub mesh: bool,

    pub write: bool,

    pub priority: u8,

    /// The runtime cancels an invocation that runs longer, in milliseconds.
    #[serde(default)]
    pub timeout_ms: Option<u32>,

    pub request: OwnedNamedType,

    pub response: OwnedNamedType,
}

/// Everything a host needs to decode an event without linking its type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventDescriptor {
    pub identifier: String,

    pub label: String,

    #[serde(default)]
    pub description: String,

    #[serde(default)]
    pub tags: Vec<String>,

    pub fingerprint: u32,

    pub schema: OwnedNamedType,
}

/// The operations and events one node serves, in identifier order; read with `node.catalog`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NodeCatalog {
    pub operations: Vec<CatalogEntry>,

    pub events: Vec<CatalogEntry>,
}

/// One lane a node declares.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LaneDescriptor {
    pub identifier: String,

    pub label: String,

    #[serde(default)]
    pub description: String,

    #[serde(default)]
    pub tags: Vec<String>,
}

/// One peripheral a node declares, and whether the node needs it to serve its operations.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PeripheralDescriptor {
    pub identifier: String,

    pub label: String,

    #[serde(default)]
    pub description: String,

    #[serde(default)]
    pub tags: Vec<String>,

    pub required: bool,
}

/// A node's self-description, as `node.descriptor` serves it: its metadata, lanes and peripherals, then its operations
/// and events in identifier order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeDescriptor {
    pub identifier: String,

    pub label: String,

    #[serde(default)]
    pub description: String,

    #[serde(default)]
    pub tags: Vec<String>,

    /// The node firmware's own version.
    pub version: FirmwareVersion,

    /// The Hyphos runtime the firmware was built with.
    pub runtime: FirmwareVersion,

    pub lanes: Vec<LaneDescriptor>,

    pub peripherals: Vec<PeripheralDescriptor>,

    pub operations: Vec<OperationDescriptor>,

    pub events: Vec<EventDescriptor>,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl OperationDescriptor {
    /// The descriptor of an operation this host links.
    #[must_use]
    pub fn of<O: Operation>() -> Self {
        Self::from(&O::DEFINITION)
    }

    /// Parses a descriptor exported as JSON.
    pub fn from_json(json: &str) -> Result<Self> {
        let descriptor: Self = serde_json::from_str(json).map_err(|error| Error::Payload(error.to_string()))?;
        if !is_identifier(&descriptor.identifier) {
            return Err(Error::InvalidArgument("operation identifiers are dotted lowercase segments"));
        }
        Ok(descriptor)
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|error| Error::Payload(error.to_string()))
    }

    #[must_use]
    pub fn key(&self) -> Key {
        Key::of(&self.identifier)
    }

    #[must_use]
    pub const fn fingerprint(&self) -> Fingerprint {
        Fingerprint(self.fingerprint)
    }

    #[must_use]
    pub const fn admission(&self) -> Admission {
        Admission { priority: self.priority }
    }

    /// Encodes a request body from JSON, following the request schema.
    pub fn encode(&self, body: &serde_json::Value) -> Result<Vec<u8>> {
        postcard_dyn::to_stdvec_dyn(&self.request, body).map_err(|error| Error::Payload(format!("{error:?}")))
    }

    /// Decodes a response body to JSON.
    pub fn decode_response(&self, payload: &[u8]) -> Result<serde_json::Value> {
        postcard_dyn::from_slice_dyn(&self.response, payload).map_err(|error| Error::Payload(format!("{error:?}")))
    }
}

impl EventDescriptor {
    /// The descriptor of an event this host links.
    #[must_use]
    pub fn of<E: Event>() -> Self {
        Self::from(&E::DEFINITION)
    }

    #[must_use]
    pub fn key(&self) -> Key {
        Key::of(&self.identifier)
    }

    /// Decodes an event body to JSON.
    pub fn decode(&self, payload: &[u8]) -> Result<serde_json::Value> {
        postcard_dyn::from_slice_dyn(&self.schema, payload).map_err(|error| Error::Payload(format!("{error:?}")))
    }
}

impl NodeCatalog {
    /// Adds a page's entries; `false` once the page does not continue where the catalog left off.
    pub(crate) fn extend(&mut self, page: &CatalogPage) -> bool {
        let start = usize::from(page.start);
        if start != self.operations.len() + self.events.len() {
            return false;
        }
        for (offset, entry) in page.entries.iter().enumerate() {
            if start + offset < usize::from(page.operations) {
                self.operations.push(*entry);
            } else {
                self.events.push(*entry);
            }
        }
        true
    }

    /// The identifier a node serves an operation at, with the fingerprint it reports.
    #[must_use]
    pub fn operation(&self, key: Key) -> Option<(u8, Fingerprint)> {
        let index = self.operations.iter().position(|entry| entry.key == key)?;
        u8::try_from(index).ok().map(|index| (OPERATION_BASE + index, self.operations[usize::from(index)].fingerprint))
    }

    /// The catalog entry behind an event kind.
    #[must_use]
    pub fn event(&self, kind: u8) -> Option<CatalogEntry> {
        self.events.get(usize::from(kind.checked_sub(OPERATION_BASE)?)).copied()
    }
}

impl NodeDescriptor {
    /// Decodes a descriptor encoding, as assembled from `node.descriptor` chunks.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        match postcard::take_from_bytes(bytes) {
            Ok((descriptor, [])) => Ok(descriptor),
            Ok(_) => Err(Error::Payload("the descriptor has trailing bytes".to_owned())),
            Err(error) => Err(Error::Payload(format!("the descriptor does not decode: {error}"))),
        }
    }

    /// The descriptor a node built from these definitions serves.
    pub fn of(descriptor: &Descriptor<'_>) -> Result<Self> {
        let bytes = postcard::to_stdvec(descriptor).map_err(|error| Error::Payload(error.to_string()))?;
        Self::decode(&bytes)
    }

    /// Parses a descriptor exported as JSON.
    pub fn from_json(json: &str) -> Result<Self> {
        let descriptor: Self = serde_json::from_str(json).map_err(|error| Error::Payload(error.to_string()))?;
        if let Some(operation) = descriptor.operations.iter().find(|operation| !is_identifier(&operation.identifier)) {
            return Err(Error::UnknownOperation(operation.identifier.clone()));
        }
        Ok(descriptor)
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|error| Error::Payload(error.to_string()))
    }

    /// The operation with a dotted identifier such as `acme.relay.toggle`, with the per-node identifier it takes.
    #[must_use]
    pub fn operation(&self, identifier: &str) -> Option<(u8, &OperationDescriptor)> {
        let index = self.operations.iter().position(|operation| operation.identifier == identifier)?;
        u8::try_from(index).ok().map(|index| (OPERATION_BASE + index, &self.operations[usize::from(index)]))
    }

    #[must_use]
    pub fn operation_by_key(&self, key: Key) -> Option<&OperationDescriptor> {
        self.operations.iter().find(|operation| operation.key() == key)
    }

    #[must_use]
    pub fn event_by_key(&self, key: Key) -> Option<&EventDescriptor> {
        self.events.iter().find(|event| event.key() == key)
    }

    /// The event behind a per-node event kind.
    #[must_use]
    pub fn event(&self, kind: u8) -> Option<&EventDescriptor> {
        self.events.get(usize::from(kind.checked_sub(OPERATION_BASE)?))
    }
}

impl From<&OperationDefinition> for OperationDescriptor {
    fn from(definition: &OperationDefinition) -> Self {
        let metadata = definition.metadata;
        Self {
            identifier: metadata.identifier.to_owned(),
            label: metadata.label.to_owned(),
            description: metadata.description.to_owned(),
            tags: metadata.tags.iter().map(|tag| (*tag).to_owned()).collect(),
            fingerprint: definition.fingerprint.0,
            usb: definition.usb,
            mesh: definition.mesh,
            write: definition.write,
            priority: definition.priority,
            timeout_ms: definition.timeout_ms(),
            request: definition.request.into(),
            response: definition.response.into(),
        }
    }
}

impl From<&EventDefinition> for EventDescriptor {
    fn from(definition: &EventDefinition) -> Self {
        let metadata = definition.metadata;
        Self {
            identifier: metadata.identifier.to_owned(),
            label: metadata.label.to_owned(),
            description: metadata.description.to_owned(),
            tags: metadata.tags.iter().map(|tag| (*tag).to_owned()).collect(),
            fingerprint: definition.fingerprint.0,
            schema: definition.schema.into(),
        }
    }
}

/* === Public Functions === */

/// The descriptors this process has fetched, by fingerprint and length: nodes running one build share one entry.
pub(crate) fn cached(fingerprint: Fingerprint, total: u32) -> Option<Arc<NodeDescriptor>> {
    cache().lock().unwrap_or_else(PoisonError::into_inner).get(&(fingerprint, total)).cloned()
}

pub(crate) fn cache_descriptor(fingerprint: Fingerprint, total: u32, descriptor: Arc<NodeDescriptor>) {
    cache().lock().unwrap_or_else(PoisonError::into_inner).insert((fingerprint, total), descriptor);
}

/* === Private Functions === */

fn cache() -> &'static Mutex<DescriptorCache> {
    static CACHE: OnceLock<Mutex<DescriptorCache>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use hyphos_protocol::{
        contract::{Catalog, Lane},
        peripheral::PeripheralDefinition,
        testing::motion,
    };

    use super::*;

    #[test]
    fn descriptors_roundtrip_json() {
        let descriptor = OperationDescriptor::of::<motion::MoveTo>();
        assert_eq!(descriptor.fingerprint(), motion::MoveTo::DEFINITION.fingerprint);
        assert_eq!(descriptor.admission(), motion::MoveTo::DEFINITION.admission());
        let json = descriptor.to_json().unwrap();
        assert_eq!(OperationDescriptor::from_json(&json).unwrap(), descriptor);
        assert!(OperationDescriptor::from_json(&json.replace("fixture.motion.move_to", "Hyphos")).is_err());
    }

    #[test]
    fn json_bodies_match_typed() {
        // Identifier-based calls must put the same bytes on the wire as typed ones.
        let descriptor = OperationDescriptor::of::<motion::MoveTo>();
        let typed = motion::MoveTo {
            lane: crate::LaneId(1),
            target: motion::Target::Rotational { microdegrees: -45_000_000 },
            settings: motion::Settings { speed: Some(60), acceleration: None },
        };
        let body = serde_json::to_value(typed).unwrap();
        assert_eq!(descriptor.encode(&body).unwrap(), postcard::to_stdvec(&typed).unwrap());

        let configure = OperationDescriptor::of::<motion::Configure>();
        let configured = postcard::to_stdvec(&motion::Response::Configured).unwrap();
        assert_eq!(configure.decode_response(&configured).unwrap(), serde_json::json!("Configured"));
    }

    #[test]
    fn node_descriptors_decode() {
        // The node's borrowed encoding decodes field for field into the host's owned descriptor.
        const LANES: &[Lane] = &[Lane::new("hyphos.rotator.lane_a", "Lane A").description("First stepper")];
        let peripherals = [PeripheralDefinition {
            metadata: Metadata::new("adafruit.motor_featherwing", "Motor FeatherWing").tags(&["motor"]),
            required: true,
        }];
        let descriptor = NodeDescriptor::of(&Descriptor {
            node: Metadata::new("hyphos.rotator", "Rotator"),
            version: FirmwareVersion::new(2, 0, 1),
            runtime: hyphos_protocol::node::RUNTIME_VERSION,
            lanes: LANES,
            peripherals: &peripherals,
            catalog: Catalog {
                operations: motion::OPERATIONS,
                events: &[<motion::Event as Event>::DEFINITION],
            },
        })
        .unwrap();
        assert_eq!((descriptor.identifier.as_str(), descriptor.label.as_str()), ("hyphos.rotator", "Rotator"));
        assert_eq!((descriptor.version, descriptor.runtime), (FirmwareVersion::new(2, 0, 1), hyphos_protocol::node::RUNTIME_VERSION));
        assert_eq!(descriptor.lanes[0].description, "First stepper");
        assert_eq!(descriptor.peripherals[0].tags, ["motor"]);
        assert!(descriptor.peripherals[0].required);
        let expected: Vec<_> = motion::OPERATIONS.iter().map(OperationDescriptor::from).collect();
        assert_eq!(descriptor.operations, expected);
        assert_eq!(descriptor.operation("fixture.motion.stop").map(|(id, _)| id), Some(OPERATION_BASE + 3));
        assert_eq!(descriptor.event(OPERATION_BASE), Some(&EventDescriptor::of::<motion::Event>()));
        assert!(descriptor.operation("fixture.motion.spin").is_none());
        let json = descriptor.to_json().unwrap();
        assert_eq!(NodeDescriptor::from_json(&json).unwrap(), descriptor);
        assert!(NodeDescriptor::decode(&[0xFF]).is_err());
    }

    #[test]
    fn catalogs_assemble_pages() {
        let catalog = hyphos_protocol::contract::Catalog {
            operations: motion::OPERATIONS,
            events: &[<motion::Event as Event>::DEFINITION],
        };
        let mut assembled = NodeCatalog::default();
        assert!(assembled.extend(&catalog.page(0)));
        assert!(!assembled.extend(&catalog.page(0)));
        assert_eq!(assembled.operations.len(), 6);
        assert_eq!(assembled.operation(motion::Stop::DEFINITION.key), Some((OPERATION_BASE + 3, motion::Stop::DEFINITION.fingerprint)));
        assert_eq!(assembled.event(OPERATION_BASE).map(|entry| entry.key), Some(<motion::Event as Event>::DEFINITION.key));
    }
}
