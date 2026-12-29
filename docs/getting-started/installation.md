# Installation

Hyphos has a command, a Python package and a Rust crate. Install what you use, all on one version.

## Before You Start

- Linux or Windows on x86_64. CI builds and tests both; nothing is tested on macOS.
- [mise](https://mise.jdx.dev) for the command, or an archive from the
  [latest release](https://github.com/stokker-technologies/hyphos/releases/latest).

## The Command

```sh
mise use -g github:stokker-technologies/hyphos
hyphos --version
```

To pin it in a project, put the version in that project's `mise.toml` and run `mise install`:

```toml
[tools]
"github:stokker-technologies/hyphos" = "<version>"
```

`hyphos new` writes this entry for you, pinned to the release that created the workspace.

## Python

Python 3.10 or later:

```sh
uv add hyphos
```

## Rust

```sh
cargo add hyphos
```

On Linux, building the crate needs `pkg-config` and the libudev headers. On Debian and Ubuntu:

```sh
sudo apt-get install pkg-config libudev-dev
```

## Allow Access to the Board

On Linux, your user needs access to the serial device. Fedora and Debian family systems use the `dialout` group:

```sh
sudo usermod -aG dialout $USER
```

Log in again for it to take effect. Windows shows a node as a COM port and needs no driver.

## Keep One Version

Keep the command, the package, the crate and the firmware on one Hyphos version. A host and a board talk only when they speak
the same wire version; a mismatch fails with an error that says so. Hyphos is before 1.0, so a release can change the API: pin
the version you use.

[Downloads](../reference/downloads.md) lists every file of a release, and the nightly build.

## Next

Flash two boards in the [Quickstart](quickstart.md), or [build a node](../tutorials/first-node.md) without one.
