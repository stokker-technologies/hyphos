/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Embeds the firmware workspace template that `hyphos new` writes: the files under `template/`, the board and starter
// nodes of the Feather example renamed to placeholders, and the repository's Rust toolchain. The CLI ships as a
// binary built from this repository, so the example is always next to it.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

// Third Party Imports

// Local Imports

/* === Constants === */

/// The Feather example's crates that `hyphos new` copies.
const EXAMPLE: [&str; 3] = ["board", "nodes/blink", "nodes/gateway"];

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR"));
    let repository = manifest.join("../../..");
    let example = repository.join("examples/feather");
    let mut files = Vec::new();
    collect(&manifest.join("template"), &manifest.join("template"), &mut files);
    for copied in EXAMPLE {
        collect(&example, &example.join(copied), &mut files);
    }
    files.retain(|(relative, _)| relative != "board/README.md");
    files.push(("rust-toolchain.toml".to_owned(), repository.join("rust-toolchain.toml")));
    files.sort();
    let mut source = String::from("pub(crate) const TEMPLATE: &[(&str, &str)] = &[\n");
    for (relative, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        let contents = fs::read_to_string(path).expect("read a template file");
        let contents = if path.starts_with(&example) { placeholders(&contents) } else { contents };
        let _ = writeln!(source, "    ({relative:?}, {contents:?}),");
    }
    source.push_str("];\n");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    fs::write(output.join("template.rs"), source).expect("write the embedded template");
}

/// The example names its packages and node identifiers `hyphos`; the template names them after the new workspace.
fn placeholders(contents: &str) -> String {
    contents.replace("hyphos-node-", "{{name}}-node-").replace("hyphos_node_", "{{crate}}_node_").replace("hyphos.blink", "{{crate}}.blink")
}

fn collect(root: &Path, directory: &Path, files: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", directory.display());
    for entry in fs::read_dir(directory).expect("read a template directory") {
        let path = entry.expect("read a template entry").path();
        if path.is_dir() {
            collect(root, &path, files);
        } else {
            let relative = path.strip_prefix(root).expect("template files live under their root");
            files.push((relative.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"), path));
        }
    }
}
