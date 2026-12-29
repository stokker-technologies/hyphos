# Hyphos

Hyphos calls operations on RP2040 boards by name, over USB or LoRa. New here? Start with the
[Hyphos README](https://github.com/stokker-technologies/hyphos#readme).

`hyphos` is the one public Rust facade. Host support is the default; firmware uses `default-features = false` with
`features = ["firmware"]`. The Python package is a thin adapter over the same host API.

This page is an index: the host API and the wire rules are documented in [`docs/`](../../../docs/index.md).

## Rust Host API

[Set up](../../../docs/guides/sdks/rust.md) · [API](../../../docs/reference/rust.md)

## Python Host API

[Set up](../../../docs/guides/sdks/python.md) · [API](../../../docs/reference/python.md)

## Device Selection

[Connect to a node](../../../docs/guides/hosts/connect.md) · [Command line](../../../docs/reference/cli.md)

## Operations And Invocations

[Call operations](../../../docs/guides/hosts/operations.md) · [Long work](../../../docs/guides/hosts/long-work.md) ·
[Built-in operations](../../../docs/reference/operations.md)

## Leases

[One writer at a time](../../../docs/guides/hosts/leases.md)

## Transport And Diagnostics

[Wire protocol](../../../docs/reference/wire.md) · [The mesh](../../../docs/explanation/mesh.md) ·
[Troubleshooting](../../../docs/guides/troubleshooting.md)

## Crate Boundaries

[Architecture](../../../docs/explanation/architecture.md)
