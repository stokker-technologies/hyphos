# Contributing

Bug reports, focused fixes, hardware observations and examples are welcome.
[Open an issue](https://github.com/stokker-technologies/hyphos/issues) to discuss a change.

[The contributing guide](docs/guides/contributing.md) has the setup, the tasks, the checks and how a change is released. In short:

```sh
mise trust && mise install
mise run prepare
mise run format
mise run check
```

- Branch from `dev`, use [Conventional Commits](https://www.conventionalcommits.org), and open one pull request into `dev`.
- Change the page in [`docs/`](docs/index.md) together with the behavior it describes.
- Changes to the mesh also need the [hardware bench](docs/guides/hardware-bench.md).
