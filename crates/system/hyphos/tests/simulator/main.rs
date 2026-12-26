/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Drive A Custom Node Simulated On The Host Through A Serial Port, As A Downstream Project Would.

#![cfg(unix)]
// Handlers here finish without awaiting; real ones usually await a lock or a timer.
#![allow(clippy::unused_async_trait_impl)]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{cell::Cell, thread};

// Third Party Imports
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use postcard_schema::Schema;
use serde::{Deserialize, Serialize};
use serde_json::json;

// Local Imports
use hyphos::{DeviceSelector, Error, FirmwareVersion, Metadata, NodeHandle, NodeId, Operation, RequestError};
use hyphos_core::{
    node::{Context, Handle, Node},
    simulator::Simulator,
};

/* === Constants === */

const ID: NodeId = NodeId(900_042);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
struct Echo {
    value: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
struct Count {
    step: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
struct Total {
    total: u32,
}

struct Demo {
    total: Mutex<CriticalSectionRawMutex, Cell<u32>>,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Operation for Echo {
    type Request = Self;
    type Response = Self;
    const METADATA: Metadata = Metadata::new("acme.demo.echo", "Echo");
}

impl Operation for Count {
    type Request = Self;
    type Response = Total;
    const METADATA: Metadata = Metadata::new("acme.demo.count", "Count");
    const WRITE: bool = true;
}

impl Node for Demo {
    type Config = ();
    type Operations = (Echo, Count);
    type Events = ();
    const METADATA: Metadata = Metadata::new("acme.demo", "Demo");
    const VERSION: FirmwareVersion = FirmwareVersion::new(3, 1, 4);
}

impl Handle<Echo> for Demo {
    async fn call(&self, _cx: &Context<'_, Self>, request: Echo) -> Result<Echo, RequestError> {
        Ok(Echo {
            value: request.value.checked_add(1).ok_or(RequestError::InvalidInput)?,
        })
    }
}

impl Handle<Count> for Demo {
    async fn call(&self, _cx: &Context<'_, Self>, request: Count) -> Result<Total, RequestError> {
        let total = self.total.lock(|total| {
            total.set(total.get() + u32::from(request.step));
            total.get()
        });
        Ok(Total { total })
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn simulate() -> String {
    let simulator = Simulator::new(Demo { total: Mutex::new(Cell::new(0)) }).id(ID).open().unwrap();
    let port = simulator.port().to_owned();
    thread::spawn(move || simulator.run());
    port
}

/* === Tests === */

#[tokio::test]
async fn custom_node_serves_over_a_port() {
    let port = simulate();
    let node = NodeHandle::connect(DeviceSelector::Port(port)).await.unwrap();
    assert_eq!(node.id(), ID);
    let description = node.describe().await.unwrap();
    assert_eq!((description.info.identifier(), description.info.firmware), ("acme.demo", FirmwareVersion::new(3, 1, 4)));
    let descriptor = node.descriptor().await.unwrap();
    assert_eq!((descriptor.version, descriptor.runtime), (FirmwareVersion::new(3, 1, 4), hyphos::RUNTIME_VERSION));
    assert_eq!(node.operation("acme.demo.echo", &json!({ "value": 41 })).await.unwrap(), json!({ "value": 42 }));
    node.operation("acme.demo.count", &json!({ "step": 2 })).await.unwrap();
    assert_eq!(node.operation("acme.demo.count", &json!({ "step": 3 })).await.unwrap(), json!({ "total": 5 }));
    assert!(matches!(node.operation("acme.demo.echo", &json!({ "value": u32::MAX })).await, Err(Error::InvalidInput)));
}
