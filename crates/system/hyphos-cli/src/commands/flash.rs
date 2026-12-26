/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `flash`: write a UF2 image onto an RP2040 in BOOTSEL mode.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

// Third Party Imports
use clap::Args as ClapArgs;
use tokio::time::{Instant, sleep};

// Local Imports
use crate::{
    boot::Target,
    bootsel,
    error::{Error, Result},
    node_action,
};
use hyphos::{
    DeviceSelector, NodeHandle, UsbDevice,
    node::{Bootloader, NodeId},
};

/* === Constants === */

const VOLUME_TIMEOUT: Duration = Duration::from_secs(30);
// Boards On Maintenance Contract v1 Mount Their Bootloader Volume Well Within This After The Touch.
const TOUCH_TIMEOUT: Duration = Duration::from_secs(8);
const REENUMERATION_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const HEARTBEAT_TICKS: u32 = 10;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Debug, ClapArgs)]
pub(crate) struct Args {
    /// A UF2 file, or the name of a node binary built by `hyphos build`.
    image: String,
}

/* === Enums === */

enum RestartOutcome {
    Confirmed,

    Degraded { host: u8, device: Option<u8> },
}

#[derive(Clone, Copy)]
enum Progress {
    Silent,

    Announce,
}

enum VolumePoll {
    Ready(Result<PathBuf>),

    NotYet(Option<Error>),
}

enum VolumeWait {
    Found(PathBuf),

    TimedOut(Option<Error>),
}

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) async fn run(target: &Target, args: Args) -> Result<()> {
    if target.addresses_remote() {
        return Err(Error::Flash("flash writes over USB; --node is not supported".into()));
    }
    let image = super::build::resolve_image(&args.image)?;
    if target.selects_attached_device() { trigger_and_flash(target, &image).await } else { flash_via_volume(&image) }
}

/* === Private Functions === */

async fn trigger_and_flash(target: &Target, uf2: &Path) -> Result<()> {
    let mounted = bootsel::discover()?;
    if let Some(volume) = mounted.first() {
        return Err(Error::Flash(format!(
            "a BOOTSEL volume is already mounted at {}; flash it without \
             --device/--port, or eject it first",
            volume.display()
        )));
    }
    let (id, volume) = match touch_bootloader(target).await? {
        Some(touched) => touched,
        None => restart_via_protocol(target).await?,
    };
    flash_volume(uf2, &volume)?;
    let node = wait_for_node(id).await?;
    node_action::status(&node).await
}

// Maintenance Contract v1 Enters The Bootloader Without The Wire Protocol, So Any Host Reaches Any Newer Board.
async fn touch_bootloader(target: &Target) -> Result<Option<(NodeId, PathBuf)>> {
    let device = match hyphos::touch_bootloader(target.selector()).await {
        Ok(device) => device,
        Err(error) => {
            eprintln!("bootloader touch failed ({error}); restarting through the protocol instead");
            return Ok(None);
        }
    };
    match wait_for_volume_within(TOUCH_TIMEOUT, Progress::Silent).await? {
        VolumeWait::Found(volume) => Ok(Some((device.id, volume))),
        // The Board Left USB, So It Took The Touch And Its Bootloader Volume Is Still Mounting.
        VolumeWait::TimedOut(_) if !still_attached(&device) => Ok(Some((device.id, wait_for_volume(Progress::Announce).await?))),
        VolumeWait::TimedOut(_) => {
            eprintln!(
                "node {:06} did not answer the bootloader touch (its firmware predates maintenance contract v1); \
                 restarting it through the protocol instead",
                device.id.0
            );
            Ok(None)
        }
    }
}

fn still_attached(device: &UsbDevice) -> bool {
    hyphos::usb_devices().map_or(true, |devices| devices.iter().any(|attached| attached.port == device.port))
}

async fn restart_via_protocol(target: &Target) -> Result<(NodeId, PathBuf)> {
    let node = target.connect().await?;
    let id = node.id();
    let restart = node_action::restart(&node, Some(Bootloader::Usb)).await;
    let progress = match classify_restart(restart)? {
        RestartOutcome::Confirmed => Progress::Silent,
        RestartOutcome::Degraded { host, device } => {
            warn_protocol_mismatch(host, device);
            Progress::Announce
        }
    };
    Ok((id, wait_for_volume(progress).await?))
}

fn classify_restart(result: Result<()>) -> Result<RestartOutcome> {
    match result {
        Ok(()) => Ok(RestartOutcome::Confirmed),
        Err(Error::Hyphos(hyphos::Error::ProtocolMismatch { host, device })) => Ok(RestartOutcome::Degraded { host, device }),
        Err(error) => Err(error),
    }
}

fn warn_protocol_mismatch(host: u8, device: Option<u8>) {
    match device {
        Some(version) => eprintln!(
            "protocol version mismatch on the restart request (host speaks {host}, \
             device answered at version {version}); the device rejected the request \
             before acting on it, so it did not restart"
        ),
        None => eprintln!(
            "protocol version mismatch on the restart request (host speaks {host}); \
             the device rejected the request before acting on it, so it did not restart"
        ),
    }
    eprintln!(
        "press and hold BOOTSEL on the board (or tap RESET while holding BOOTSEL) to \
         enter the bootloader — waiting for it to appear"
    );
}

fn flash_via_volume(uf2: &Path) -> Result<()> {
    bootsel::discover().and_then(bootsel::exactly_one).and_then(|volume| flash_volume(uf2, &volume))
}

fn flash_volume(uf2: &Path, volume: &Path) -> Result<()> {
    let destination = bootsel::write_uf2(uf2, volume)?;
    println!("flashed {}", destination.display());
    Ok(())
}

fn classify_volume_poll(outcome: Result<Vec<PathBuf>>) -> VolumePoll {
    match outcome {
        Ok(volumes) if volumes.is_empty() => VolumePoll::NotYet(None),
        Ok(volumes) => VolumePoll::Ready(bootsel::exactly_one(volumes)),
        Err(error) => VolumePoll::NotYet(Some(error)),
    }
}

async fn wait_for_volume(progress: Progress) -> Result<PathBuf> {
    match wait_for_volume_within(VOLUME_TIMEOUT, progress).await? {
        VolumeWait::Found(volume) => Ok(volume),
        VolumeWait::TimedOut(last_error) => Err(last_error
            .unwrap_or_else(|| Error::Flash(format!("no RPI-RP2 BOOTSEL volume appeared within {} seconds", VOLUME_TIMEOUT.as_secs())))),
    }
}

async fn wait_for_volume_within(timeout: Duration, progress: Progress) -> Result<VolumeWait> {
    let deadline = Instant::now() + timeout;
    // Sticky: once discovery reports a diagnostic (for example `udisksctl`
    // racing the automounter), keep it through later empty-but-error-free
    // polls, so a timeout after the race clears still explains what raced.
    let mut last_error: Option<Error> = None;
    let mut tick = 0_u32;
    loop {
        last_error = match classify_volume_poll(bootsel::discover()) {
            VolumePoll::Ready(result) => return result.map(VolumeWait::Found),
            VolumePoll::NotYet(error) => error.or(last_error),
        };
        if Instant::now() >= deadline {
            return Ok(VolumeWait::TimedOut(last_error));
        }
        maybe_heartbeat(progress, tick, "a BOOTSEL volume");
        tick += 1;
        sleep(POLL_INTERVAL).await;
    }
}

fn maybe_heartbeat(progress: Progress, tick: u32, subject: &str) {
    if matches!(progress, Progress::Announce) && tick > 0 && tick.is_multiple_of(HEARTBEAT_TICKS) {
        let elapsed = (POLL_INTERVAL * tick).as_secs();
        eprintln!(
            "... still waiting for {subject} ({elapsed}s elapsed) — press BOOTSEL on \
             the board if it has not restarted"
        );
    }
}

async fn wait_for_node(id: NodeId) -> Result<NodeHandle> {
    let deadline = Instant::now() + REENUMERATION_TIMEOUT;
    loop {
        if let Ok(node) = NodeHandle::connect(DeviceSelector::Id(id)).await
            && node.status().await.is_ok()
        {
            return Ok(node);
        }
        if Instant::now() >= deadline {
            return Err(Error::Flash(format!(
                "node {:06} did not answer within {} seconds of flashing",
                id.0,
                REENUMERATION_TIMEOUT.as_secs()
            )));
        }
        sleep(POLL_INTERVAL).await;
    }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_confirmation_silently() {
        assert!(matches!(classify_restart(Ok(())), Ok(RestartOutcome::Confirmed)));
    }

    #[test]
    fn protocol_mismatch_it() {
        let result = classify_restart(Err(Error::Hyphos(hyphos::Error::ProtocolMismatch { host: 3, device: Some(2) })));
        assert!(matches!(result, Ok(RestartOutcome::Degraded { host: 3, device: Some(2) })));
    }

    #[test]
    fn other_restart_fatal() {
        let result = classify_restart(Err(Error::Hyphos(hyphos::Error::Timeout)));
        assert!(matches!(result, Err(Error::Hyphos(hyphos::Error::Timeout))));
    }

    #[test]
    fn volume_poll_yet() {
        assert!(matches!(classify_volume_poll(Ok(Vec::new())), VolumePoll::NotYet(None)));
    }

    #[test]
    fn volume_poll_diagnostic() {
        let error = Error::Flash("udisksctl could not mount BOOTSEL device /dev/sda1: Device or resource busy".into());
        match classify_volume_poll(Err(error)) {
            VolumePoll::NotYet(Some(kept)) => {
                assert!(kept.to_string().contains("udisksctl"));
            }
            _ => panic!("expected NotYet to retain the discovery diagnostic"),
        }
    }

    #[test]
    fn volume_poll_found() {
        let volume = PathBuf::from("/run/media/user/RPI-RP2");
        match classify_volume_poll(Ok(vec![volume.clone()])) {
            VolumePoll::Ready(Ok(found)) => assert_eq!(found, volume),
            _ => panic!("expected a ready volume"),
        }
    }

    #[test]
    fn volume_poll_mounted() {
        let volumes = vec![PathBuf::from("/run/media/user/RPI-RP2"), PathBuf::from("/run/media/user/RPI-RP21")];
        match classify_volume_poll(Ok(volumes)) {
            VolumePoll::Ready(Err(error)) => assert!(error.to_string().contains("found 2")),
            _ => panic!("expected a ready ambiguity error, not another retry"),
        }
    }
}
