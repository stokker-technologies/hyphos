# Feather Board

The hardware the ready images and `hyphos new` are made for: the Adafruit Feather RP2040 with RFM95 radio.

## Images

Each release has them in `hyphos-firmware-<version>-thumbv6m-none-eabi.zip`.

| Image | Hardware | Auxiliary pins | Does |
| --- | --- | --- | --- |
| Gateway | Radio, TFT FeatherWing V2 | None | Reaches the other nodes over LoRa |
| Blink | Radio, red LED (D13) | None | Lights the onboard LED |
| Sidecar | Radio, OLED FeatherWing | GPIO 1 = D11, GPIO 2 = D12 | Switches and pulses two pins |
| Rotator | Radio, Motor FeatherWing | None | Moves two stepper axes |

Only the Rotator's motor wing is required. The others run without their radio or screen.

Sidecar's pins drive 12 mA and idle at high impedance with a pull-up. A pulse pulls them low, then releases them.

## Pins

| Pin | GPIO | Notes |
| --- | --- | --- |
| TX, RX | 0, 1 | Digital |
| SDA, SCL | 2, 3 | The I2C bus; claim an address, not the pins |
| D5, D6 | 5, 6 | Digital |
| MISO, SCK, MOSI | 8, 14, 15 | The SPI bus, shared with the radio |
| D9, D10 | 9, 10 | Digital |
| D11, D12 | 11, 12 | Digital; auxiliary GPIO 1 and 2 |
| D13 | 13 | The red LED |
| D24, D25 | 24, 25 | Digital; auxiliary GPIO 3 and 4 |
| A0 to A3 | 26 to 29 | Analog |

Logic is 3.3 V. The board can give its peripherals 500 mA in total.

## FeatherWings

| Wing | Identifier | Uses | Current |
| --- | --- | --- | --- |
| Onboard RFM95 radio | `adafruit.rfm95` | SPI; its other lines are not on the header | 120 mA |
| TFT FeatherWing V2 | `adafruit.tft_featherwing_v2` | SPI, D9 (display), D10 (data/command), D6 (touch), D5 (SD card), I2C for touch | 100 mA |
| 128x64 OLED FeatherWing (4650) | `adafruit.oled_featherwing` | D9, D6, D5 (buttons A, B, C), I2C `0x3C` | 20 mA |
| DC Motor + Stepper FeatherWing (2927) | `adafruit.motor_featherwing` | I2C `0x60` and `0x70` | 10 mA |

These are the standard jumpers. The TFT and the OLED both use D9, D6 and D5, so an image cannot have both.

## Motors

The tested Rotator uses the motor wing with two 12 V, 350 mA, 200-step NEMA-17 steppers (Adafruit 324). Connect the motor supply to the
wing's own terminal.

There are no encoders or limit switches: positions are estimates, and unknown after every restart until you set home.

## Status Light

| Light | Meaning |
| --- | --- |
| Slow blue breathing | Ready |
| Brief dim cyan | Radio or USB traffic |
| Three magenta pulses | `hyphos identify` |

## Status Screens

A screen shows a page for the node itself, then one for each nearby node, most recent first.

| | The node itself | A nearby node |
| --- | --- | --- |
| Gateway, TFT | ![The gateway's own page](../screenshots/gateway-dark.png) | ![The gateway's page for a rotator](../screenshots/gateway-nearby-dark.png) |
| Sidecar, OLED | ![The sidecar's own page](../screenshots/sidecar-dark.png) | ![The sidecar's page for a gateway](../screenshots/sidecar-nearby-dark.png) |

| | Call pending | Call failed |
| --- | --- | --- |
| Gateway, TFT | ![The gateway's page with a pending call](../screenshots/gateway-pending-dark.png) | ![The gateway's page with a failed call](../screenshots/gateway-failed-dark.png) |
| Sidecar, OLED | | ![The sidecar's page with a failed call](../screenshots/sidecar-failed-dark.png) |

Touch the left or right half of the TFT to turn the page; on the OLED, press A or C. The OLED leaves out the description and tags.

## Radio

| | |
| --- | --- |
| Band | 869.40–869.65 MHz, centred on 869.525 MHz |
| Modulation | LoRa, spreading factor 7, 250 kHz, coding rate 4/5 |
| Power | 10 dBm; at most 17 dBm |
| Duty cycle | 10% of each hour |

[Choose a Radio Band](../guides/nodes/radio.md) changes the band and power.

## Identity

Each board derives its six-digit ID from its flash chip. The ID stays the same after every update.

Over USB, a node shows as `Hyphos Node`, vendor `0xC0DE`, product `0x484E`, with its ID as the serial number.
