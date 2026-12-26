/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Implement boot for firmware hyphos core tests runtime.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_futures::block_on;

// Local Imports
use hyphos_core::{
    boot::{Boot, CatalogError, Outcome},
    peripheral::{Claim, Optional, Peripheral, Required},
};
use hyphos_protocol::{contract::Metadata, peripheral::PeripheralState};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

struct Radio;

struct Display;

struct MotorWing;

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Peripheral for Radio {
    const METADATA: Metadata = Metadata::new("test.radio", "Radio");
    const CLAIMS: &'static [Claim] = &[Claim::Spi];

    type Resources = ();
    type Ready = u8;
    type Fault = ();

    fn initialize((): ()) -> impl core::future::Future<Output = Outcome<Self::Ready, Self::Fault>> {
        core::future::ready(Outcome::Ready(42))
    }
}

impl Peripheral for Display {
    const METADATA: Metadata = Metadata::new("test.display", "Display");
    const CLAIMS: &'static [Claim] = &[Claim::I2c { address: 0x3C }];

    type Resources = ();
    type Ready = ();
    type Fault = ();

    fn initialize((): ()) -> impl core::future::Future<Output = Outcome<Self::Ready, Self::Fault>> {
        core::future::ready(Outcome::Absent)
    }
}

impl Peripheral for MotorWing {
    const METADATA: Metadata = Metadata::new("test.motor_wing", "Motor wing");
    const CLAIMS: &'static [Claim] = &[Claim::I2c { address: 0x60 }];

    type Resources = ();
    type Ready = ();
    type Fault = u8;

    fn initialize((): ()) -> impl core::future::Future<Output = Outcome<Self::Ready, Self::Fault>> {
        core::future::ready(Outcome::Faulted(7))
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[test]
fn outcomes_seal_sequence() {
    let mut boot = Boot::new();

    assert_eq!(block_on(boot.initialize::<Optional<Radio>>(Some(()))).unwrap(), Some(42));
    assert_eq!(block_on(boot.initialize::<Optional<Display>>(Some(()))).unwrap(), None);
    assert_eq!(block_on(boot.initialize::<Optional<MotorWing>>(Some(()))).unwrap(), None);

    let report = boot.seal();
    assert_eq!(report.state("test.radio"), Some(PeripheralState::Ready));
    assert_eq!(report.state("test.display"), Some(PeripheralState::Absent));
    assert_eq!(report.state("test.motor_wing"), Some(PeripheralState::Faulted));
    assert_eq!(report.state("test.oled"), None);
    assert!(report.is_ready_of::<Radio>());
    assert!(!report.is_ready_of::<MotorWing>());
    // Optional peripherals never fault the node.
    assert!(!report.faulted());
    let named = report.report(2).unwrap();
    assert_eq!((named.index, named.identifier.as_str(), named.required), (2, "test.motor_wing", false));
    assert!(report.report(3).is_none());
    assert!(report.declares::<(Optional<Radio>, Optional<Display>, Optional<MotorWing>)>());
    assert!(!report.declares::<(Optional<Radio>, Optional<Display>, Required<MotorWing>)>());
    assert!(!report.declares::<(Optional<Radio>, Optional<Display>)>());
}

#[test]
fn required_failure_faults_node() {
    let mut boot = Boot::new();
    assert_eq!(block_on(boot.initialize::<Required<Radio>>(Some(()))).unwrap(), Some(42));
    assert!(!boot.clone().seal().faulted());
    // A required peripheral the board had no resources for counts as absent.
    assert_eq!(block_on(boot.initialize::<Required<MotorWing>>(None)).unwrap(), None);
    let report = boot.seal();
    assert_eq!(report.state("test.motor_wing"), Some(PeripheralState::Absent));
    assert!(report.faulted());
}

#[test]
fn duplicate_catalog_rejected() {
    let mut boot = Boot::new();

    assert_eq!(block_on(boot.initialize::<Optional<Radio>>(Some(()))).unwrap(), Some(42));
    assert!(matches!(
        block_on(boot.initialize::<Required<Radio>>(Some(()))),
        Err(hyphos_core::Error::Catalog(CatalogError::Duplicate("test.radio")))
    ));
    assert_eq!(boot.seal().entries().len(), 1);
}
