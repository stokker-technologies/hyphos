/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

//! Build-script helper for Hyphos firmware.
//!
//! Call [`configure`] from a firmware package's `build.rs`. It writes the RP2040 memory layout and, when the package is
//! built for a bare-metal ARM target, links its binaries with `cortex-m-rt` and `defmt`. Host builds of the same package
//! (its unit tests) are left alone.
//!
//! ```no_run
//! // build.rs
//! hyphos_build::configure();
//! ```

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    env, fs,
    path::{Path, PathBuf},
};

// Third Party Imports

// Local Imports

/* === Constants === */

/// The smallest flash an RP2040 board ships with (2 MiB) and the chip's 264 KiB of SRAM; every RP2040 board fits it. The
/// second-stage bootloader comes first, then the application.
const MEMORY: &str = "\
MEMORY
{
  BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
  FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100
  RAM   : ORIGIN = 0x20000000, LENGTH = 264K
}

SECTIONS {
  .boot2 ORIGIN(BOOT2) :
  {
    KEEP(*(.boot2));
  } > BOOT2
} INSERT BEFORE .text;
";

/// Linker arguments every firmware binary needs: `cortex-m-rt`'s script, then `defmt`'s.
const LINK_ARGS: [&str; 3] = ["--nmagic", "-Tlink.x", "-Tdefmt.x"];

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/// Writes `memory.x` for the RP2040 and links the package's firmware binaries with it.
///
/// # Panics
///
/// Outside a build script, or when `OUT_DIR` cannot be written.
pub fn configure() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo for build scripts"));
    let target = env::var("TARGET").unwrap_or_default();
    for directive in directives(&out, &target) {
        println!("{directive}");
    }
}

/* === Private Functions === */

/// Writes `memory.x` into `out` and returns the Cargo directives for `target`.
fn directives(out: &Path, target: &str) -> Vec<String> {
    fs::write(out.join("memory.x"), MEMORY).expect("write memory.x into OUT_DIR");
    let mut directives = vec![format!("cargo:rustc-link-search={}", out.display()), "cargo:rerun-if-changed=build.rs".to_owned()];
    // Only bare-metal ARM binaries take the firmware link scripts; host tests of the same package link normally.
    if target.starts_with("thumb") && target.ends_with("-none-eabi") {
        directives.extend(LINK_ARGS.iter().map(|argument| format!("cargo:rustc-link-arg-bins={argument}")));
    }
    directives
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_target_links_scripts() {
        let out = tempfile::tempdir().unwrap();
        let directives = directives(out.path(), "thumbv6m-none-eabi");
        assert!(directives.contains(&"cargo:rustc-link-arg-bins=-Tlink.x".to_owned()));
        assert!(directives.contains(&"cargo:rustc-link-arg-bins=-Tdefmt.x".to_owned()));
        assert_eq!(fs::read_to_string(out.path().join("memory.x")).unwrap(), MEMORY);
    }

    #[test]
    fn host_target_links_normally() {
        let out = tempfile::tempdir().unwrap();
        let directives = directives(out.path(), "x86_64-unknown-linux-gnu");
        assert!(!directives.iter().any(|directive| directive.contains("link-arg")));
    }
}
