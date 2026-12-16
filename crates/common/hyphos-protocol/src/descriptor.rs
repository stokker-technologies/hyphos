/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Node descriptors: everything a host needs to call a node by operation name without linking its types.
//
// A descriptor lists the node's metadata, lanes and declared peripherals, then every operation with its rules and
// request and response schemas, then every event with its schema. Nodes never hold it encoded: `node.descriptor`
// serializes it on demand and answers one window of the postcard encoding, with the encoding's total length and
// fingerprint, so hosts page through it over USB or the mesh and cache it per fingerprint.
//
// The encoding is the postcard form of the host's owned descriptor types, field for field: each metadata block is
// its identifier, label, description and tags, inlined into the entry that owns it.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use serde::{Deserialize, Serialize, Serializer, ser::SerializeStruct};

// Local Imports
use crate::{
    contract::{Catalog, EventDefinition, FNV_OFFSET, Fingerprint, Lane, Metadata, OperationDefinition, fnv},
    error::Error,
    node::FirmwareVersion,
    peripheral::PeripheralDefinition,
};

/* === Constants === */

/// The most descriptor bytes one `node.descriptor` answer carries over USB.
pub const DESCRIPTOR_CHUNK: usize = 192;

/// The most descriptor bytes one `node.descriptor` answer carries over the mesh; the worst-case answer fits one packet.
pub const MESH_DESCRIPTOR_CHUNK: usize = 63;

/* === Macros === */

/* === Type Aliases === */

pub type DescriptorBytes = heapless::Vec<u8, DESCRIPTOR_CHUNK>;

/* === Structs === */

/// A node's self-description, borrowed from its static definitions; it serializes to the descriptor encoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Descriptor<'a> {
    pub node: Metadata,

    /// The node firmware's own version, its `Node::VERSION`.
    pub version: FirmwareVersion,

    /// The Hyphos runtime the firmware was built with.
    pub runtime: FirmwareVersion,

    pub lanes: &'static [Lane],

    pub peripherals: &'a [PeripheralDefinition],

    pub catalog: Catalog,
}

/// One window of a node's descriptor encoding; the answer to `node.descriptor`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct DescriptorChunk {
    /// The FNV-1a hash of the whole encoding; it changes whenever anything in the descriptor does.
    pub fingerprint: Fingerprint,

    /// The length of the whole encoding.
    pub total: u32,

    pub offset: u32,

    pub bytes: DescriptorBytes,
}

/// Collects one window of an encoding while hashing and counting all of it.
struct Window<'a> {
    position: usize,

    start: usize,

    limit: usize,

    hash: u32,

    bytes: &'a mut DescriptorBytes,
}

struct Lanes(&'static [Lane]);

struct Peripherals<'a>(&'a [PeripheralDefinition]);

struct Operations(&'static [OperationDefinition]);

struct Events(&'static [EventDefinition]);

struct LaneEntry(&'static Lane);

struct PeripheralEntry<'a>(&'a PeripheralDefinition);

struct OperationEntry(&'static OperationDefinition);

struct EventEntry(&'static EventDefinition);

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Descriptor<'_> {
    /// The window of the encoding starting at `offset`, at most `length` bytes long.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidInput`] for an offset past the end of the encoding.
    pub fn chunk(&self, offset: u32, length: usize) -> Result<DescriptorChunk, Error> {
        let mut bytes = DescriptorBytes::new();
        let window = Window {
            position: 0,
            start: usize::try_from(offset).map_err(|_| Error::InvalidInput)?,
            limit: length.min(DESCRIPTOR_CHUNK),
            hash: FNV_OFFSET,
            bytes: &mut bytes,
        };
        let (total, hash) = postcard::serialize_with_flavor(self, window).map_err(|_| Error::Unavailable)?;
        let total = u32::try_from(total).map_err(|_| Error::Unavailable)?;
        if offset > total {
            return Err(Error::InvalidInput);
        }
        Ok(DescriptorChunk {
            fingerprint: Fingerprint(hash),
            total,
            offset,
            bytes,
        })
    }

    /// The fingerprint of the whole encoding, as every chunk reports it.
    ///
    /// # Errors
    ///
    /// [`Error::Unavailable`] when the descriptor does not serialize.
    pub fn fingerprint(&self) -> Result<Fingerprint, Error> {
        self.chunk(0, 0).map(|chunk| chunk.fingerprint)
    }
}

impl DescriptorChunk {
    /// The offset after this chunk, or `None` once it reaches the end of the encoding.
    #[must_use]
    pub fn next(&self) -> Option<u32> {
        let length = u32::try_from(self.bytes.len()).ok()?;
        let next = self.offset.checked_add(length)?;
        (!self.bytes.is_empty() && next < self.total).then_some(next)
    }
}

impl postcard::ser_flavors::Flavor for Window<'_> {
    type Output = (usize, u32);

    fn try_push(&mut self, data: u8) -> postcard::Result<()> {
        self.hash = fnv(self.hash, &[data]);
        if self.position >= self.start && self.bytes.len() < self.limit {
            let _ = self.bytes.push(data);
        }
        self.position += 1;
        Ok(())
    }

    fn finalize(self) -> postcard::Result<Self::Output> {
        Ok((self.position, self.hash))
    }
}

impl Serialize for Descriptor<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("NodeDescriptor", 10)?;
        metadata(&mut state, &self.node)?;
        state.serialize_field("version", &self.version)?;
        state.serialize_field("runtime", &self.runtime)?;
        state.serialize_field("lanes", &Lanes(self.lanes))?;
        state.serialize_field("peripherals", &Peripherals(self.peripherals))?;
        state.serialize_field("operations", &Operations(self.catalog.operations))?;
        state.serialize_field("events", &Events(self.catalog.events))?;
        state.end()
    }
}

impl Serialize for Lanes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(LaneEntry))
    }
}

impl Serialize for LaneEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("LaneDescriptor", 4)?;
        metadata(&mut state, &self.0.metadata)?;
        state.end()
    }
}

impl Serialize for Peripherals<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(PeripheralEntry))
    }
}

impl Serialize for PeripheralEntry<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("PeripheralDescriptor", 5)?;
        metadata(&mut state, &self.0.metadata)?;
        state.serialize_field("required", &self.0.required)?;
        state.end()
    }
}

impl Serialize for Operations {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(OperationEntry))
    }
}

impl Serialize for OperationEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let operation = self.0;
        let mut state = serializer.serialize_struct("OperationDescriptor", 12)?;
        metadata(&mut state, &operation.metadata)?;
        state.serialize_field("fingerprint", &operation.fingerprint.0)?;
        state.serialize_field("usb", &operation.usb)?;
        state.serialize_field("mesh", &operation.mesh)?;
        state.serialize_field("write", &operation.write)?;
        state.serialize_field("priority", &operation.priority)?;
        state.serialize_field("timeout_ms", &operation.timeout_ms())?;
        state.serialize_field("request", operation.request)?;
        state.serialize_field("response", operation.response)?;
        state.end()
    }
}

impl Serialize for Events {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(EventEntry))
    }
}

impl Serialize for EventEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let event = self.0;
        let mut state = serializer.serialize_struct("EventDescriptor", 6)?;
        metadata(&mut state, &event.metadata)?;
        state.serialize_field("fingerprint", &event.fingerprint.0)?;
        state.serialize_field("schema", event.schema)?;
        state.end()
    }
}

/* === Public Functions === */

/// The fingerprint of a descriptor encoding, to check one assembled from chunks.
#[must_use]
pub fn fingerprint(bytes: &[u8]) -> Fingerprint {
    Fingerprint(fnv(FNV_OFFSET, bytes))
}

/* === Private Functions === */

fn metadata<S: SerializeStruct>(state: &mut S, metadata: &Metadata) -> Result<(), S::Error> {
    state.serialize_field("identifier", metadata.identifier)?;
    state.serialize_field("label", metadata.label)?;
    state.serialize_field("description", metadata.description)?;
    state.serialize_field("tags", metadata.tags)
}

/* === Tests === */

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::{
        contract::Event,
        node::{self, NodeId, RequestId, SessionId},
        testing::motion,
        wire::{
            PROTOCOL_VERSION,
            mesh::{self, Envelope, MAX_PACKET_SIZE, Message},
        },
    };

    const LANES: &[Lane] = &[Lane::new("hyphos.rotator.lane_a", "Lane A"), Lane::new("hyphos.rotator.lane_b", "Lane B")];

    const PERIPHERALS: &[PeripheralDefinition] = &[PeripheralDefinition {
        metadata: Metadata::new("adafruit.motor_featherwing", "Motor FeatherWing"),
        required: true,
    }];

    fn descriptor() -> Descriptor<'static> {
        Descriptor {
            node: Metadata::new("hyphos.rotator", "Rotator").description("Two stepper lanes"),
            version: FirmwareVersion::new(1, 2, 3),
            runtime: crate::node::RUNTIME_VERSION,
            lanes: LANES,
            peripherals: PERIPHERALS,
            catalog: Catalog {
                operations: motion::OPERATIONS,
                events: &[<motion::Event as Event>::DEFINITION],
            },
        }
    }

    #[test]
    fn chunks_reassemble() {
        let encoded = postcard::to_allocvec(&descriptor()).unwrap();
        let mut assembled = std::vec::Vec::new();
        let mut offset = 0;
        loop {
            let chunk = descriptor().chunk(offset, MESH_DESCRIPTOR_CHUNK).unwrap();
            assert_eq!(chunk.total as usize, encoded.len());
            assert_eq!(chunk.fingerprint, fingerprint(&encoded));
            assembled.extend_from_slice(&chunk.bytes);
            match chunk.next() {
                Some(next) => offset = next,
                None => break,
            }
        }
        std::println!("rotator_descriptor_bytes={}", encoded.len());
        assert_eq!(assembled, encoded);
        assert_eq!(descriptor().chunk(0, 1000).unwrap().bytes.len(), DESCRIPTOR_CHUNK);
        let end = u32::try_from(encoded.len()).unwrap();
        assert!(descriptor().chunk(end, 8).unwrap().bytes.is_empty());
        assert_eq!(descriptor().chunk(end + 1, 8), Err(Error::InvalidInput));
    }

    #[test]
    fn fingerprint_covers_metadata() {
        let mut relabeled = descriptor();
        relabeled.node = relabeled.node.description("Two lanes");
        assert_ne!(relabeled.fingerprint().unwrap(), descriptor().fingerprint().unwrap());
    }

    #[test]
    fn mesh_chunk_fits_packet() {
        let chunk = DescriptorChunk {
            fingerprint: Fingerprint(u32::MAX),
            total: u32::MAX,
            offset: u32::MAX,
            bytes: DescriptorBytes::from_slice(&[0xFF; MESH_DESCRIPTOR_CHUNK]).unwrap(),
        };
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            source: NodeId(NodeId::MAX_DEVICE),
            session: SessionId(u16::MAX),
            destination: NodeId(NodeId::MAX_DEVICE),
            request_id: RequestId(u32::MAX),
            message: Message::Response {
                response: node::Response::Descriptor(chunk).into(),
                event: None,
            },
        };
        let mut buffer = [0; MAX_PACKET_SIZE];
        let length = mesh::encode(&envelope, &mut buffer).unwrap().len();
        std::println!("worst_descriptor_packet_bytes={length} packet_budget_bytes={MAX_PACKET_SIZE}");
        assert!(length <= MAX_PACKET_SIZE);
    }

    #[test]
    fn usb_chunk_fits_frame() {
        let response = crate::wire::ResponseEnvelope {
            version: PROTOCOL_VERSION,
            request_id: RequestId(u32::MAX),
            response: node::Response::Descriptor(DescriptorChunk {
                fingerprint: Fingerprint(u32::MAX),
                total: u32::MAX,
                offset: u32::MAX,
                bytes: DescriptorBytes::from_slice(&[0; DESCRIPTOR_CHUNK]).unwrap(),
            })
            .into(),
        };
        let mut buffer = [0; crate::codec::MAX_FRAME_SIZE];
        assert!(crate::codec::encode_response(&response, &mut buffer).is_ok());
    }
}
