/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Shared node actions and printers used by the command tree.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::fmt::Write;

// Third Party Imports

// Local Imports
use crate::error::Result;
use hyphos::{
    NodeHandle,
    node::{AuxGpioId, AuxGpioMode, Bootloader, NodeInfo, PeripheralReport, PeripheralState},
};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) fn print_info(info: &NodeInfo) {
    println!("node={:06} identifier={} firmware={}", info.id.0, info.identifier(), info.firmware);
}

pub(crate) async fn describe(node: &NodeHandle) -> Result<()> {
    let description = node.describe().await?;
    print_info(&description.info);
    println!("label={}", description.label);

    println!("{}", peripheral_line(&node.peripherals().await?));
    Ok(())
}

pub(crate) async fn status(node: &NodeHandle) -> Result<()> {
    let status = node.status().await?;
    print_info(&status.info);
    for (index, mode) in status.auxiliary_gpio.into_iter().enumerate() {
        println!("gpio={} access={:?} mode={mode:?}", index + 1, status.auxiliary_gpio_access[index]);
    }
    Ok(())
}

pub(crate) async fn diagnostics(node: &NodeHandle) -> Result<()> {
    let diagnostics = node.diagnostics().await?;
    println!("node={:06} uptime_ms={}", diagnostics.node.0, diagnostics.uptime_ms);
    println!(
        "requests received={} succeeded={} failed={}",
        diagnostics.requests.received, diagnostics.requests.succeeded, diagnostics.requests.failed
    );
    println!(
        "journal retained={} oldest_sequence={} latest_sequence={} overwritten={}",
        diagnostics.journal.retained,
        diagnostics.journal.oldest_sequence,
        diagnostics.journal.latest_sequence,
        diagnostics.journal.overwritten
    );
    Ok(())
}

pub(crate) async fn events(node: &NodeHandle) -> Result<()> {
    let entries = node.journal().await?;
    let mut previous = None;
    for entry in entries {
        let delta = previous.map_or(0, |timestamp: u64| entry.timestamp_ms.saturating_sub(timestamp));
        println!("seq={} t={}ms +{}ms {:?}", entry.sequence, entry.timestamp_ms, delta, entry.event);
        previous = Some(entry.timestamp_ms);
    }
    Ok(())
}

pub(crate) async fn identify(node: &NodeHandle) -> Result<()> {
    node.identify().await?;
    println!("identified node {:06}", node.id().0);
    Ok(())
}

pub(crate) async fn gpio(node: &NodeHandle, gpio: u8, mode: AuxGpioMode) -> Result<()> {
    node.configure_aux_gpio(AuxGpioId(gpio), mode).await?;
    println!("configured node {:06} gpio={} mode={mode:?}", node.id().0, gpio);
    Ok(())
}

pub(crate) async fn restart(node: &NodeHandle, bootloader: Option<Bootloader>) -> Result<()> {
    node.restart(bootloader).await?;
    let id = node.id();
    match bootloader {
        Some(Bootloader::Usb) => println!("USB bootloader scheduled for node {:06}", id.0),
        None => println!("restart scheduled for node {:06}", id.0),
    }
    Ok(())
}

/* === Private Functions === */

fn peripheral_line(peripherals: &[PeripheralReport]) -> String {
    let mut line = String::from("peripherals:");
    for peripheral in peripherals {
        let required = if peripheral.required { "required" } else { "optional" };
        write!(line, " {}={}({required})", peripheral.identifier, peripheral_state(peripheral.state))
            .expect("writing to a String cannot fail");
    }
    line
}

const fn peripheral_state(state: PeripheralState) -> &'static str {
    match state {
        PeripheralState::Ready => "ready",
        PeripheralState::Absent => "absent",
        PeripheralState::Faulted => "faulted",
    }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peripherals_render_compactly() {
        let report = |index, identifier: &str, required, state| PeripheralReport {
            index,
            identifier: identifier.try_into().unwrap(),
            required,
            state,
        };
        let peripherals = [
            report(0, "adafruit.rfm95", false, PeripheralState::Ready),
            report(1, "adafruit.motor_featherwing", true, PeripheralState::Absent),
        ];

        assert_eq!(
            peripheral_line(&peripherals),
            "peripherals: adafruit.rfm95=ready(optional) adafruit.motor_featherwing=absent(required)"
        );
    }
}
