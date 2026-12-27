<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/stokker-technologies/hyphos/dev/assets/logos/transparent-on-dark.svg">
    <img src="https://raw.githubusercontent.com/stokker-technologies/hyphos/dev/assets/logos/transparent-on-light.svg" width="140" alt="">
  </picture>
  <br>
  Hyphos for Python
</h1>

<p align="center">
  <b>Call your hardware by name.</b><br>
  Control RP2040 boards that run <a href="https://github.com/stokker-technologies/hyphos#readme">Hyphos</a> firmware, over USB or LoRa.
</p>

```sh
uv add hyphos
```

```python
import asyncio
import hyphos


async def main():
    node = await hyphos.NodeHandle.connect(hyphos.DeviceSelector.only())

    for operation in await node.operations():
        print(operation["identifier"], operation["description"])

    print(await node.operation("hyphos.blink.set", {"on": True}))


asyncio.run(main())
```

A gateway on USB reaches boards by radio: connect a `GatewayNode`, then `gateway.remote(hyphos.NodeId(100004))`.

Wheels are for Python 3.10 and later on Linux and Windows, x86_64. Keep the package and the board's firmware on the
same Hyphos version.

[Python API](https://github.com/stokker-technologies/hyphos/blob/dev/crates/system/hyphos/README.md#python-host-api) ·
[Write a node](https://github.com/stokker-technologies/hyphos#write-a-node) ·
[Flash a board](https://github.com/stokker-technologies/hyphos#flash)
