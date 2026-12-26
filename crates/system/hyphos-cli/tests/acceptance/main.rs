/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Implement main for system hyphos cli tests acceptance.

/* === Modules === */

mod starter;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{fs, path::PathBuf, process::Command};

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

fn executable() -> PathBuf {
    if let Some(path) = std::env::var_os("NEXTEST_BIN_EXE_hyphos") {
        return PathBuf::from(path);
    }
    match option_env!("CARGO_BIN_EXE_hyphos") {
        Some(path) => PathBuf::from(path),
        None => panic!("Build must supply the CLI executable"),
    }
}

/* === Tests === */

#[test]
fn help_version_loading() {
    for option in ["--help", "--version"] {
        let output = Command::new(executable()).args(["--env-file", "/missing/hyphos.env", option]).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stderr, Vec::<u8>::new());
    }
}

#[test]
fn invalid_environment_access() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join(".env"), "INVALID='unterminated").unwrap();

    let output = Command::new(executable()).current_dir(directory.path()).arg("status").output().unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid environment configuration"));
}

#[test]
fn missing_explicit_error() {
    let output = Command::new(executable()).args(["--env-file", "/missing/hyphos.env", "status"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn malformed_argument_values() {
    for (arguments, argument) in [(["--device", "27328", "status"], "--device"), (["call", "acme.demo.echo", "{bad"], "[REQUEST]")] {
        let output = Command::new(executable()).args(arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains(argument));
    }
}

/// `call` drives a custom operation on a node simulated behind a pseudo-terminal.
#[cfg(unix)]
mod simulated {
    // The handler finishes without awaiting.
    #![allow(clippy::unused_async_trait_impl)]

    use std::{process::Command, thread};

    use hyphos::{Context, FirmwareVersion, Handle, Metadata, Node, Operation, RequestError};
    use hyphos_core::simulator::Simulator;
    use postcard_schema::Schema;
    use serde::{Deserialize, Serialize};

    use super::executable;

    #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
    struct Echo {
        value: u32,
    }

    struct Demo;

    impl Operation for Echo {
        type Request = Self;
        type Response = Self;
        const METADATA: Metadata = Metadata::new("acme.demo.echo", "Echo");
    }

    impl Node for Demo {
        type Config = ();
        type Operations = (Echo,);
        type Events = ();
        const METADATA: Metadata = Metadata::new("acme.demo", "Demo");
        const VERSION: FirmwareVersion = FirmwareVersion::new(1, 0, 0);
    }

    impl Handle<Echo> for Demo {
        async fn call(&self, _cx: &Context<'_, Self>, request: Echo) -> Result<Echo, RequestError> {
            Ok(Echo { value: request.value + 1 })
        }
    }

    #[test]
    fn call_custom_operation() {
        let simulator = Simulator::new(Demo).open().unwrap();
        let port = simulator.port().to_owned();
        thread::spawn(move || simulator.run());
        let directory = tempfile::tempdir().unwrap();
        let output = Command::new(executable())
            .current_dir(directory.path())
            .args(["--port", &port, "call", "acme.demo.echo", r#"{"value": 41}"#])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response, serde_json::json!({ "value": 42 }));
        let output =
            Command::new(executable()).current_dir(directory.path()).args(["--port", &port, "call", "acme.demo.missing"]).output().unwrap();
        assert_eq!(output.status.code(), Some(3));
    }
}
