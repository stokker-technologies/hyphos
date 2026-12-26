/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `build`: cross-compile a firmware package's node binaries and write one UF2 image per node.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

// Third Party Imports
use clap::Args as ClapArgs;
use serde::Deserialize;

// Local Imports
use crate::error::{Error, Result};
use hyphos_cli::uf2;

/* === Constants === */

/// The RP2040's Rust target.
pub(crate) const TARGET: &str = "thumbv6m-none-eabi";

/// Where `build` writes images, under Cargo's target directory.
const IMAGES: &str = "hyphos";

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// Builds every node binary of a firmware package, in release, and writes `target/hyphos/<node>.uf2`.
#[derive(Debug, ClapArgs)]
pub(crate) struct Args {
    /// The firmware package; the current one by default.
    #[arg(short, long)]
    package: Option<String>,

    /// Only this node binary.
    #[arg(long)]
    bin: Option<String>,

    /// Cargo features to enable.
    #[arg(short = 'F', long)]
    features: Option<String>,

    /// The Cargo profile.
    #[arg(long, default_value = "release")]
    profile: String,
}

/// One line of `cargo build --message-format=json`.
#[derive(Deserialize)]
struct Message {
    reason: String,
    #[serde(default)]
    target: Option<Target>,
    #[serde(default)]
    executable: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

#[derive(Deserialize)]
struct Metadata {
    target_directory: PathBuf,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) fn run(args: &Args) -> Result<()> {
    let images = images_directory()?;
    let binaries = cargo_build(args)?;
    if binaries.is_empty() {
        return Err(Error::Build("the package has no node binaries for the RP2040".into()));
    }
    std::fs::create_dir_all(&images)?;
    for (name, elf) in binaries {
        let image = uf2::from_elf(&std::fs::read(&elf)?).map_err(|error| Error::Build(format!("{}: {error}", elf.display())))?;
        let destination = images.join(format!("{name}.uf2"));
        std::fs::write(&destination, image)?;
        println!("{name}: {}", destination.display());
    }
    Ok(())
}

/// The UF2 image to flash: a file path as given, or the image `build` wrote for a node binary of that name.
pub(crate) fn resolve_image(image: &str) -> Result<PathBuf> {
    let path = Path::new(image);
    if path.is_file() {
        return Ok(path.to_path_buf());
    }
    let looks_like_name = path.extension().is_none() && path.components().count() == 1;
    if looks_like_name && let Ok(directory) = images_directory() {
        let built = directory.join(format!("{image}.uf2"));
        if built.is_file() {
            return Ok(built);
        }
        return Err(Error::Flash(format!("no UF2 image for node {image} at {}; run `hyphos build` first", built.display())));
    }
    Err(Error::Flash(format!("UF2 image {} not found", path.display())))
}

/* === Private Functions === */

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

fn images_directory() -> Result<PathBuf> {
    let output = cargo().args(["metadata", "--format-version", "1", "--no-deps"]).stderr(Stdio::inherit()).output()?;
    if !output.status.success() {
        return Err(Error::Build("cargo metadata failed; run inside a firmware package".into()));
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    Ok(metadata.target_directory.join(IMAGES))
}

/// Runs the cross build and returns each node binary's name and ELF path.
fn cargo_build(args: &Args) -> Result<Vec<(String, PathBuf)>> {
    let mut command = cargo();
    command.args(["build", "--target", TARGET, "--profile", &args.profile, "--message-format=json-render-diagnostics"]);
    if let Some(package) = &args.package {
        command.args(["--package", package]);
    }
    match &args.bin {
        Some(bin) => command.args(["--bin", bin]),
        None => command.arg("--bins"),
    };
    if let Some(features) = &args.features {
        command.args(["--features", features]);
    }
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| Error::Build("cargo build produced no output".into()))?;
    let mut binaries = Vec::new();
    for line in BufReader::new(stdout).lines() {
        if let Some(binary) = binary(&line?) {
            binaries.push(binary);
        }
    }
    if !child.wait()?.success() {
        return Err(Error::Build("cargo build failed".into()));
    }
    Ok(binaries)
}

/// The node binary a Cargo message announces, if it announces one.
fn binary(line: &str) -> Option<(String, PathBuf)> {
    let message: Message = serde_json::from_str(line).ok()?;
    let target = message.target?;
    (message.reason == "compiler-artifact" && target.kind.iter().any(|kind| kind == "bin")).then_some((target.name, message.executable?))
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_artifacts_named() {
        let line = r#"{"reason":"compiler-artifact","target":{"name":"lamp","kind":["bin"]},"executable":"/t/lamp"}"#;
        assert_eq!(binary(line), Some(("lamp".into(), PathBuf::from("/t/lamp"))));
        let library = r#"{"reason":"compiler-artifact","target":{"name":"lamp","kind":["lib"]},"executable":null}"#;
        assert_eq!(binary(library), None);
        assert_eq!(binary(r#"{"reason":"build-finished","success":true}"#), None);
        assert_eq!(binary("Compiling lamp"), None);
    }
}
