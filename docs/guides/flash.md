# Flash a Board

Put an image on a board over USB, one board at a time. There are no updates over the air.

## A New Board

A board that never ran Hyphos needs its button once. Hold **BOOTSEL** while you plug it in, then:

```sh
hyphos flash hyphos-node-gateway.uf2
```

The command writes only when exactly one bootloader drive is mounted. You can also copy the file to the `RPI-RP2` drive yourself.

## A Board That Runs Hyphos

Name it by its ID. The command puts it into its bootloader, copies the image and checks that it comes back:

```sh
hyphos --device 100004 flash hyphos-node-blink.uf2
```

## Your Own Firmware

Build the images in your workspace, then flash one by name:

```sh
hyphos build -p 'my-firmware-node-*' -F firmware
hyphos --device 100004 flash my-firmware-node-blink
```

`hyphos build` writes `target/hyphos/<binary>.uf2`. In a workspace from `hyphos new`, `mise run build` does the same.

## Update Every Board

Boards and hosts must speak the same wire version, so a release that changes it means flashing every board. Flashing itself does not depend on
the wire version: a new command can flash old boards.

After flashing, check each one:

```sh
hyphos --device 100004 status
```

## If a Board Does Not Enter Its Bootloader

Press **RESET** twice within half a second, or hold **BOOTSEL** while you plug the board in. Then flash without `--device`.
