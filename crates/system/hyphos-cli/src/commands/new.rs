/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `new`: write a downstream firmware workspace pinned to this Hyphos release.
//
// The workspace copies the Feather RP2040 RFM95 board and the blink and gateway starter nodes from the Hyphos example,
// with the project's name in their package names and node identifiers. Each node is its own crate under `nodes/`.
// Its third-party versions are the ones this release builds with, so the generated workspace builds as written.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    fs,
    path::{Path, PathBuf},
};

// Third Party Imports
use clap::Args as ClapArgs;

// Local Imports
use crate::error::{Error, Result};
use hyphos::kinds::is_node_identifier;

include!(concat!(env!("OUT_DIR"), "/template.rs"));

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Debug, ClapArgs)]
pub(crate) struct Args {
    /// The directory to create; its name names the packages and node identifiers, such as `acme-firmware`.
    path: PathBuf,
}

/// The values substituted into the template.
struct Names {
    name: String,
    krate: String,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) fn run(args: &Args) -> Result<()> {
    let names = names(&args.path)?;
    if args.path.exists() && fs::read_dir(&args.path)?.next().is_some() {
        return Err(Error::New(format!("{} already exists and is not empty", args.path.display())));
    }
    for (relative, contents) in TEMPLATE {
        let target = args.path.join(destination(relative));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(target, substitute(contents, &names))?;
    }
    println!("created {} (nodes `{}.blink` and the gateway)", args.path.display(), names.krate);
    println!("next: cd {} && mise trust && mise install && mise run test && mise run build", args.path.display());
    Ok(())
}

/* === Private Functions === */

fn names(path: &Path) -> Result<Names> {
    let base = path.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut name = String::new();
    for character in base.chars() {
        let character = if character.is_ascii_alphanumeric() { character } else { '-' };
        if !(character == '-' && (name.is_empty() || name.ends_with('-'))) {
            name.push(character);
        }
    }
    let name = name.trim_end_matches('-').to_owned();
    if !name.starts_with(|character: char| character.is_ascii_lowercase()) {
        return Err(Error::New(format!("{} does not start with a letter, so it cannot name the packages", path.display())));
    }
    let krate = name.replace('-', "_");
    let identifier = format!("{krate}.blink");
    if !is_node_identifier(&identifier) {
        return Err(Error::New(format!(
            "`{identifier}` is not a node identifier (dotted lowercase segments, at most 24 bytes); choose a shorter directory name"
        )));
    }
    Ok(Names { name, krate })
}

/// Where a template file lands: `.tmpl` keeps manifests out of the CLI's own package, and `gitignore` from git.
fn destination(relative: &str) -> String {
    match relative.strip_suffix(".tmpl") {
        Some("gitignore") => ".gitignore".to_owned(),
        Some(stripped) => stripped.to_owned(),
        None => relative.to_owned(),
    }
}

fn substitute(contents: &str, names: &Names) -> String {
    contents.replace("{{name}}", &names.name).replace("{{crate}}", &names.krate).replace("{{version}}", env!("CARGO_PKG_VERSION"))
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

    #[test]
    fn names_come_from_the_directory() {
        let derived = names(Path::new("/tmp/Acme Firmware")).unwrap();
        assert_eq!((derived.name.as_str(), derived.krate.as_str()), ("acme-firmware", "acme_firmware"));
        assert!(names(Path::new("1st")).is_err());
        assert!(names(Path::new("a-very-long-firmware-name")).is_err());
    }

    #[test]
    fn destinations_drop_template_suffixes() {
        assert_eq!(destination("Cargo.toml.tmpl"), "Cargo.toml");
        assert_eq!(destination("board/Cargo.toml.tmpl"), "board/Cargo.toml");
        assert_eq!(destination("gitignore.tmpl"), ".gitignore");
        assert_eq!(destination("nodes/src/lib.rs"), "nodes/src/lib.rs");
    }

    /// The board and starter nodes are the Feather example's: byte for byte once named `hyphos`, the name the example
    /// uses. The pins are the workspace's own.
    #[test]
    fn template_matches_the_repository() {
        let repository = Path::new(REPOSITORY);
        let example = repository.join("examples/feather");
        if !example.is_dir() {
            return;
        }
        let template: BTreeMap<_, _> = TEMPLATE.iter().copied().collect();
        let hyphos = Names {
            name: "hyphos".to_owned(),
            krate: "hyphos".to_owned(),
        };
        for crate_name in ["board", "nodes/blink", "nodes/gateway"] {
            let mut expected = Vec::new();
            collect(&example, &example.join(crate_name), &mut expected);
            let copied: Vec<_> =
                template.keys().filter(|path| path.starts_with(&format!("{crate_name}/"))).map(|path| destination(path)).collect();
            assert_eq!(copied, expected, "template/{crate_name} lists the same files as examples/feather/{crate_name}");
            for path in &expected {
                let source = fs::read_to_string(example.join(path)).unwrap();
                let key = if path.ends_with("Cargo.toml") { format!("{path}.tmpl") } else { path.clone() };
                assert_eq!(substitute(template[key.as_str()], &hyphos), source, "template/{key} matches examples/feather/{path}");
            }
        }
        assert_eq!(template["rust-toolchain.toml"], fs::read_to_string(repository.join("rust-toolchain.toml")).unwrap());
        let rust = |manifest: &str| manifest.lines().find(|line| line.starts_with("rust = ")).map(str::to_owned);
        let pinned_rust = rust(&fs::read_to_string(repository.join("mise.toml")).unwrap());
        assert!(pinned_rust.is_some(), "the repository's mise.toml pins Rust");
        assert_eq!(rust(template["mise.toml"]), pinned_rust, "template/mise.toml pins the repository's Rust");
        // A TOML literal string ('...') keeps `\n` as two characters, which mise's usage parser rejects;
        // multi-line usage specs belong in ''' blocks.
        for line in template["mise.toml"].lines().filter(|line| line.starts_with("usage = '")) {
            assert!(!line.contains("\\n"), "template/mise.toml writes a multi-line usage spec in a literal string: {line}");
        }
        // Requirements are single `name = value` lines in both manifests.
        let workspace = fs::read_to_string(repository.join("Cargo.toml")).unwrap();
        let generated = template["Cargo.toml.tmpl"];
        let required = generated.split("# Required by").nth(1).unwrap().split("\n\n").next().unwrap();
        for line in required.lines().skip(1) {
            assert!(workspace.lines().any(|pin| pin == line), "the workspace requires `{line}` as the template does");
        }
    }

    fn collect(root: &Path, directory: &Path, files: &mut Vec<String>) {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(root, &path, files);
            } else if path != root.join("board/README.md") {
                files.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
        files.sort();
    }
}
