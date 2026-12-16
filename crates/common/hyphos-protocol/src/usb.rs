/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Shared USB identity contract for Hyphos nodes.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use crate::node::MAX_NODE_LABEL;

/* === Constants === */

pub const VENDOR_ID: u16 = 0xC0DE;
pub const PRODUCT_ID: u16 = 0x484E;
pub const MANUFACTURER: &str = "Hyphos";

// USB Discovery Identity Is Stable Across The Product Rename.
pub const PRODUCT_PREFIX: &str = "Hyphos Node";
pub const MAX_PRODUCT: usize = PRODUCT_PREFIX.len() + 1 + MAX_NODE_LABEL;

/// Smallest USB control buffer that holds every string descriptor a node serves: the 2 byte header, then at most one
/// UTF-16 unit per UTF-8 byte of the product string, plus the spare unit embassy-usb checks for before each write. A
/// smaller buffer makes embassy-usb panic while the host enumerates the device.
pub const CONTROL_BUFFER: usize = 2 + 2 * MAX_PRODUCT + 2;

// Maintenance Contract v1 Is Frozen Independently Of The Wire Protocol Version.
pub const MAINTENANCE_CONTRACT: u8 = 1;

// Setting The CDC Line Coding To This Rate Enters The USB Bootloader (Arduino And Pico SDK Convention).
pub const BOOTLOADER_TOUCH_BAUD: u32 = 1200;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

#[must_use]
pub fn product(label: &str) -> heapless::String<MAX_PRODUCT> {
    let mut product = heapless::String::new();
    // The capacity always holds the prefix and separator.
    let _ = product.push_str(PRODUCT_PREFIX);
    let _ = product.push(' ');
    for character in label.chars() {
        if product.push(character).is_err() {
            break;
        }
    }
    product
}

/// Whether a CDC `SET_LINE_CODING` payload requests the USB bootloader.
#[must_use]
pub fn requests_bootloader(line_coding: &[u8]) -> bool {
    line_coding.get(..4).and_then(|rate| rate.try_into().ok()).map(u32::from_le_bytes) == Some(BOOTLOADER_TOUCH_BAUD)
}

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maintenance_contract_frozen() {
        assert_eq!(MAINTENANCE_CONTRACT, 1);
        assert_eq!(BOOTLOADER_TOUCH_BAUD, 1200);
        assert_eq!((VENDOR_ID, PRODUCT_ID), (0xC0DE, 0x484E));
    }

    #[test]
    fn bootloader_touch_line_coding() {
        assert!(requests_bootloader(&[0xB0, 0x04, 0, 0, 0, 0, 8]));
        assert!(!requests_bootloader(&[0x00, 0xC2, 0x01, 0, 0, 0, 8]));
        assert!(!requests_bootloader(&[0xB0, 0x04]));
    }

    #[test]
    fn product_string_name() {
        assert_eq!(product("Rotator").as_str(), "Hyphos Node Rotator");
    }

    #[test]
    fn oversized_display_truncated() {
        let label = "An Unreasonably Long Display Name";
        let product = product(label);
        assert_eq!(product.len(), MAX_PRODUCT);
        assert!(product.as_str().starts_with("Hyphos Node An Unreas"));
    }

    #[test]
    fn longest_product_descriptor_fits_control_buffer() {
        // Mirrors embassy-usb's string descriptor encoder, which asserts room for each unit before writing it.
        let product = product("scaffolded_project_with_a_long_name.blink");
        let mut position = 2;
        for _ in product.encode_utf16() {
            assert!(position + 2 < CONTROL_BUFFER, "control buffer too small for {product}");
            position += 2;
        }
        assert_eq!(position, 2 + 2 * MAX_PRODUCT);
    }
}
