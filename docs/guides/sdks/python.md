# Python SDK

Set up a Python program that calls nodes. It needs Python 3.10 or later.

## Install

```sh
uv add hyphos
```

The wheels cover Linux and Windows on x86_64 and need no Rust.

## Call a Node

With one board attached over USB:

```python
import asyncio
import hyphos


async def main():
    node = await hyphos.NodeHandle.connect(hyphos.DeviceSelector.only())

    status = await node.status()
    print(status.info.id, "runs", status.info.identifier)

    print(await node.operation("hyphos.blink.set", {"on": True}))


asyncio.run(main())
```

Every call is a coroutine and starts when you await it. The guides leave out `main` and the imports.

## See Warnings

Warnings, such as a board that does not answer, reach the `hyphos` logger. Python prints them on standard error unless you set up
logging. To see failed requests too:

```python
import logging

logging.getLogger("hyphos").setLevel(logging.DEBUG)
```

## Next

- [Connect to a Node](../hosts/connect.md) and [Call Operations](../hosts/operations.md)
- [Python API](../../reference/python.md)
