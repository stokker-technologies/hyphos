/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// ELF to UF2 conversion for RP2040 firmware: the flash image the BOOTSEL bootloader accepts.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::collections::BTreeMap;

// Third Party Imports

// Local Imports

/* === Constants === */

/// The RP2040's UF2 family id.
pub const RP2040_FAMILY: u32 = 0xE48B_FF56;

/// Bytes of image data per UF2 block, one flash page.
pub const PAGE: u32 = 256;

const BLOCK: usize = 512;
const MAGIC_START_0: u32 = 0x0A32_4655;
const MAGIC_START_1: u32 = 0x9E5D_5157;
const MAGIC_END: u32 = 0x0AB1_6F30;
const FLAG_FAMILY_ID: u32 = 0x0000_2000;
const FLASH: core::ops::Range<u32> = 0x1000_0000..0x1100_0000;
const PT_LOAD: u32 = 1;
const EM_ARM: u16 = 40;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/// Why an ELF image cannot become a UF2 image.
#[derive(Debug, thiserror::Error, Eq, PartialEq)]
pub enum Error {
    #[error("not a 32-bit little-endian ARM ELF image")]
    NotArmElf,

    #[error("ELF image is truncated")]
    Truncated,

    #[error("segment at {0:#010x} lies outside the RP2040's flash")]
    OutsideFlash(u32),

    #[error("ELF image has no loadable flash segments")]
    Empty,
}

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/// Converts an RP2040 ELF image into UF2: every loadable segment at its load address, in 256-byte flash pages.
///
/// # Errors
///
/// When the image is not a 32-bit ARM ELF, is truncated, loads outside flash, or loads nothing.
pub fn from_elf(elf: &[u8]) -> Result<Vec<u8>, Error> {
    let pages = pages(elf)?;
    let count = u32::try_from(pages.len()).map_err(|_| Error::OutsideFlash(FLASH.end))?;
    let mut uf2 = Vec::with_capacity(pages.len() * BLOCK);
    for (index, (address, data)) in (0u32..).zip(pages) {
        let mut block = [0u8; BLOCK];
        for (slot, word) in
            [MAGIC_START_0, MAGIC_START_1, FLAG_FAMILY_ID, address, PAGE, index, count, RP2040_FAMILY].into_iter().enumerate()
        {
            block[slot * 4..slot * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        block[32..32 + PAGE as usize].copy_from_slice(&data);
        block[BLOCK - 4..].copy_from_slice(&MAGIC_END.to_le_bytes());
        uf2.extend_from_slice(&block);
    }
    Ok(uf2)
}

/* === Private Functions === */

/// The image's flash pages, keyed by address; bytes no segment covers are zero.
fn pages(elf: &[u8]) -> Result<BTreeMap<u32, [u8; PAGE as usize]>, Error> {
    if elf.get(..6) != Some(b"\x7fELF\x01\x01".as_slice()) || u16_at(elf, 18)? != EM_ARM {
        return Err(Error::NotArmElf);
    }
    let table = u32_at(elf, 28)? as usize;
    let entry_size = usize::from(u16_at(elf, 42)?);
    let entries = usize::from(u16_at(elf, 44)?);
    let mut pages = BTreeMap::new();
    for entry in 0..entries {
        let header = table + entry * entry_size;
        if u32_at(elf, header)? != PT_LOAD {
            continue;
        }
        let offset = u32_at(elf, header + 4)? as usize;
        let physical = u32_at(elf, header + 12)?;
        let length = u32_at(elf, header + 16)?;
        if length == 0 {
            continue;
        }
        if !FLASH.contains(&physical) || physical.checked_add(length).is_none_or(|end| end > FLASH.end) {
            return Err(Error::OutsideFlash(physical));
        }
        let data = elf.get(offset..offset + length as usize).ok_or(Error::Truncated)?;
        for (address, byte) in (physical..).zip(data) {
            let page = pages.entry(address & !(PAGE - 1)).or_insert([0u8; PAGE as usize]);
            page[(address % PAGE) as usize] = *byte;
        }
    }
    if pages.is_empty() {
        return Err(Error::Empty);
    }
    Ok(pages)
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Error> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(Error::Truncated)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Error> {
    bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(Error::Truncated)
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal ARM ELF with the given `(physical address, data)` load segments.
    fn elf(segments: &[(u32, &[u8])]) -> Vec<u8> {
        let table = 52usize;
        let data_start = table + 32 * segments.len();
        let mut image = vec![0u8; data_start];
        image[..6].copy_from_slice(b"\x7fELF\x01\x01");
        image[18..20].copy_from_slice(&EM_ARM.to_le_bytes());
        image[28..32].copy_from_slice(&u32::try_from(table).unwrap().to_le_bytes());
        image[42..44].copy_from_slice(&32u16.to_le_bytes());
        image[44..46].copy_from_slice(&u16::try_from(segments.len()).unwrap().to_le_bytes());
        for (index, (address, data)) in segments.iter().enumerate() {
            let header = table + index * 32;
            let offset = u32::try_from(image.len()).unwrap();
            image[header..header + 4].copy_from_slice(&PT_LOAD.to_le_bytes());
            image[header + 4..header + 8].copy_from_slice(&offset.to_le_bytes());
            image[header + 8..header + 12].copy_from_slice(&address.to_le_bytes());
            image[header + 12..header + 16].copy_from_slice(&address.to_le_bytes());
            image[header + 16..header + 20].copy_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            image.extend_from_slice(data);
        }
        image
    }

    fn word(block: &[u8], slot: usize) -> u32 {
        u32::from_le_bytes(block[slot * 4..slot * 4 + 4].try_into().unwrap())
    }

    #[test]
    fn segments_become_pages() {
        let boot2 = [0xAAu8; 256];
        let text = [0x55u8; 300];
        let uf2 = from_elf(&elf(&[(0x1000_0000, &boot2), (0x1000_0100, &text)])).unwrap();
        assert_eq!(uf2.len(), 3 * BLOCK);
        for (index, block) in uf2.chunks(BLOCK).enumerate() {
            assert_eq!(word(block, 0), MAGIC_START_0);
            assert_eq!(word(block, 1), MAGIC_START_1);
            assert_eq!(word(block, 2), FLAG_FAMILY_ID);
            assert_eq!(word(block, 3), 0x1000_0000 + 256 * u32::try_from(index).unwrap());
            assert_eq!(word(block, 4), PAGE);
            assert_eq!(word(block, 5), u32::try_from(index).unwrap());
            assert_eq!(word(block, 6), 3);
            assert_eq!(word(block, 7), RP2040_FAMILY);
            assert_eq!(word(block, 127), MAGIC_END);
        }
        assert!(uf2[32..288].iter().all(|byte| *byte == 0xAA));
        assert!(uf2[BLOCK + 32..BLOCK + 288].iter().all(|byte| *byte == 0x55));
        // The last page holds the text's final 44 bytes, then zeros.
        let last = &uf2[2 * BLOCK + 32..2 * BLOCK + 288];
        assert!(last[..44].iter().all(|byte| *byte == 0x55));
        assert!(last[44..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn ram_segment_rejected() {
        assert_eq!(from_elf(&elf(&[(0x2000_0000, &[1, 2, 3])])), Err(Error::OutsideFlash(0x2000_0000)));
    }

    #[test]
    fn non_elf_rejected() {
        assert_eq!(from_elf(b"not an elf image at all, clearly"), Err(Error::NotArmElf));
        assert_eq!(from_elf(&elf(&[])), Err(Error::Empty));
    }
}
