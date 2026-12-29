# Command Line

Every command of `hyphos`. Add `--help` to any of them for its options.

![The commands of hyphos](../screenshots/command-help-dark.png)

## Choose a Board

These go before or after any command:

| Option | Selects |
| --- | --- |
| none | The only attached board, or the only gateway among several |
| `--device <id>` | The attached board with this six-digit ID |
| `--port <port>` | The attached board on this serial port |
| `--node <id>` | A node behind the attached gateway |
| `--env-file <file>` | Nothing: loads environment variables from this file instead of `.env` |

## Ask a Node

| Command | Prints |
| --- | --- |
| `status` | Its ID, identifier, firmware version and pins |
| `describe` | Its label and peripherals |
| `descriptor [-o <file>]` | Its operations, events and schemas, as JSON |
| `nodes` | The nodes the attached gateway knows, and when each was last heard |
| `diagnostics` | Its uptime, request counters and journal summary |
| `events` | The entries its journal still holds |
| `record <file>` | Nothing: follows the journal into a new JSONL file until Ctrl-C |

## Call a Node

| Command | Does |
| --- | --- |
| `call <operation> [json]` | Calls an operation, waits for it, and prints its response as JSON |
| `gpio <id> <high-z\|high\|low>` | Sets an auxiliary pin |
| `gpio-pulse <id> <ms>` | Pulses an auxiliary pin and waits for the end |
| `identify` | Makes the board pulse its status light |
| `restart [--bootloader]` | Restarts the node, or puts it into its USB bootloader |

## Firmware

| Command | Does |
| --- | --- |
| `new <directory>` | Creates a firmware workspace, pinned to this Hyphos release |
| `build [-p <package>] [--bin <binary>] [-F <features>] [--profile <profile>]` | Builds node images into `target/hyphos/<binary>.uf2` |
| `flash <image>` | Writes a UF2 file, or an image built by `build`, to an attached board |

`flash` works on attached boards only, not with `--node`. With `--device` or `--port` it puts the board into its bootloader first and checks
it afterwards; without, it writes to the only mounted bootloader drive.

The directory's name in `new` starts with a letter, and `<name>.blink` fits in 24 characters.

## Measure

| Command | Does |
| --- | --- |
| `bench rtt [--seconds 60]` | Calls the node back to back and reports round-trip times |
| `bench soak [--minutes 120]` | Calls nodes through a gateway for hours; see [Hardware Bench](../guides/hardware-bench.md) |

## Output and Exit Codes

Results go to standard output; errors and warnings go to standard error.

| Code | Meaning |
| --- | --- |
| `0` | It worked |
| `2` | An argument or the environment file was invalid |
| `3` | Anything else failed |
