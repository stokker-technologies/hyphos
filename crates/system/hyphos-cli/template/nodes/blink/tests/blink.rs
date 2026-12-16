/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Host tests of the blink handlers through the runtime's test harness, with a stand-in LED.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::convert::Infallible;

// Third Party Imports
use embedded_hal::digital::{ErrorType, OutputPin};
use serde::de::DeserializeOwned;

// Local Imports
use hyphos::Node as _;
use hyphos_core::node::testing::{Harness, clock};
use {{crate}}_node_blink::{Blink, Set, State, Toggle};
use hyphos_protocol::node::{InvocationId, InvocationState};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// An LED that only remembers its level.
#[derive(Default)]
struct Led {
    high: bool,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl ErrorType for Led {
    type Error = Infallible;
}

impl OutputPin for Led {
    fn set_high(&mut self) -> Result<(), Self::Error> {
        self.high = true;
        Ok(())
    }

    fn set_low(&mut self) -> Result<(), Self::Error> {
        self.high = false;
        Ok(())
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn response<T: DeserializeOwned>(harness: &Harness<Blink<Led>>, id: InvocationId) -> T {
    let snapshot = harness.status(id);
    assert_eq!(snapshot.state, InvocationState::Completed, "{snapshot:?}");
    postcard::from_bytes(snapshot.response.as_deref().expect("a response")).unwrap()
}

/* === Tests === */

#[test]
fn set_and_toggle() {
    let _clock = clock();
    let mut harness = Harness::new(Blink::new(Some(Led::default())));
    let id = harness.call::<Set>(&Set { on: true }).unwrap();
    assert_eq!(response::<State>(&harness, id), State { on: true });
    let id = harness.call::<Toggle>(&Toggle {}).unwrap();
    assert_eq!(response::<State>(&harness, id), State { on: false });
    let id = harness.call::<Toggle>(&Toggle {}).unwrap();
    assert_eq!(response::<State>(&harness, id), State { on: true });
}

#[test]
fn catalog_lists_operations() {
    let identifiers: Vec<_> = Blink::<Led>::CATALOG.operations.iter().map(|definition| definition.metadata.identifier).collect();
    assert_eq!(identifiers, ["{{crate}}.blink.set", "{{crate}}.blink.toggle"]);
}
