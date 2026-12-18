/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Follows the starter's README from `hyphos new` to its images, with the Hyphos crates and command of this checkout.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

// Third Party Imports

// Local Imports
use super::executable;

/* === Constants === */

const CRATES: [(&str, &str); 4] = [
    ("hyphos", "crates/system/hyphos"),
    ("hyphos-build", "crates/system/hyphos-build"),
    ("hyphos-core", "crates/firmware/hyphos-core"),
    ("hyphos-protocol", "crates/common/hyphos-protocol"),
];

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/// Runs a mise command in the generated workspace, with this build's `hyphos` in place of the released one.
fn mise(workspace: &Path, arguments: &[&str]) {
    let directory = executable().parent().unwrap().to_path_buf();
    let path = env::join_paths([directory].into_iter().chain(env::split_paths(&env::var_os("PATH").unwrap()))).unwrap();
    let mut command = Command::new("mise");
    command
        .current_dir(workspace)
        .args(arguments)
        .env("PATH", path)
        .env("MISE_TRUSTED_CONFIG_PATHS", workspace)
        .env("MISE_DISABLE_TOOLS", "github:stokker-technologies/hyphos")
        .env("MISE_LOCKED", "0");
    // This repository's own build settings, such as coverage flags, do not belong to the generated workspace.
    for variable in ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_TARGET_DIR"] {
        command.env_remove(variable);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "mise {arguments:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/* === Tests === */

#[test]
fn starter_workspace_builds() {
    let repository = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../..").canonicalize().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("acme-firmware");
    let created = Command::new(executable()).current_dir(directory.path()).args(["new", "acme-firmware"]).output().unwrap();
    assert!(created.status.success(), "{}", String::from_utf8_lossy(&created.stderr));

    let mut manifest = fs::read_to_string(workspace.join("Cargo.toml")).unwrap();
    manifest.push_str("\n[patch.crates-io]\n");
    for (name, path) in CRATES {
        writeln!(manifest, "{name} = {{ path = {:?} }}", repository.join(path)).unwrap();
    }
    fs::write(workspace.join("Cargo.toml"), manifest).unwrap();
    fs::copy(repository.join("Cargo.lock"), workspace.join("Cargo.lock")).unwrap();

    mise(&workspace, &["tasks", "validate"]);
    mise(&workspace, &["run", "test"]);
    mise(&workspace, &["run", "build"]);
    for node in ["blink", "gateway"] {
        assert!(workspace.join(format!("target/hyphos/acme-firmware-node-{node}.uf2")).is_file());
    }
}
