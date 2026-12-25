/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Runs the gateway and its leaves under paced traffic for hours, logs every call
// and the gateway's journal, and checks that nothing rebooted, wedged, or drifted.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

// Third Party Imports
use clap::Args as ClapArgs;
use serde::Serialize;
use serde_json::json;
use tokio::time::{MissedTickBehavior, interval, sleep};

// Local Imports
use super::percentile;
use crate::{
    boot::Target,
    commands::parse_node_id,
    error::{Error, Result},
};
use hyphos::{
    DeviceSelector, GatewayNode, NodeHandle,
    journal::{self, Cursor, Record},
    node::{JournalEvent, NodeDiagnostics, NodeId},
};

/* === Constants === */

const BLINK: &str = "hyphos.blink";

const GATEWAY_OPERATION: &str = "node.status";

// Pages read from the gateway journal per tick; a page holds two entries.
const JOURNAL_PAGES_PER_TICK: usize = 32;

const RECONNECT_BACKOFF: Duration = Duration::from_secs(2);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Debug, ClapArgs)]
pub(crate) struct Args {
    /// How long to run, in minutes.
    #[arg(long, default_value_t = 120)]
    minutes: u64,

    /// Leaf to call through the gateway; repeat for several. Defaults to every node the gateway reports.
    #[arg(long = "remote", value_parser = parse_node_id)]
    remotes: Vec<NodeId>,

    /// Pause between calls to leaves, in milliseconds; each tick calls one leaf.
    #[arg(long, default_value_t = 1000)]
    interval_ms: u64,

    /// Period of the diagnostics and roster snapshots, in seconds.
    #[arg(long, default_value_t = 60)]
    snapshot_s: u64,

    /// Length of a reporting window, in minutes.
    #[arg(long, default_value_t = 10)]
    window_minutes: u64,

    /// Highest share of failed calls, in percent, that still passes.
    #[arg(long, default_value_t = 1.0)]
    max_failure_percent: f64,

    /// Directory for the logs and the summary; defaults to `.stkr/soak/<start time>`.
    #[arg(long)]
    output: Option<PathBuf>,
}

/// Latency samples and failures for one operation on one node.
#[derive(Debug, Default)]
struct Series {
    latencies_ms: Vec<u64>,
    failures: u64,
    errors: BTreeMap<String, u64>,
}

#[derive(Debug, Serialize, PartialEq)]
struct SeriesSummary {
    calls: u64,
    failures: u64,
    failure_percent: f64,
    min_ms: u64,
    mean_ms: f64,
    p50_ms: u64,
    p95_ms: u64,
    p99_ms: u64,
    max_ms: u64,
    errors: BTreeMap<String, u64>,
}

/// One node's health as the periodic snapshots see it.
#[derive(Debug, Default)]
struct Health {
    identifier: String,
    firmware: String,
    first: Option<NodeDiagnostics>,
    last: Option<NodeDiagnostics>,
    reboots: u64,
    snapshot_failures: u64,
    // Consecutive failed calls right now, and the worst run and outage seen.
    failing_since: Option<Instant>,
    failing_run: u64,
    longest_failing_run: u64,
    longest_outage_ms: u64,
    state_mismatches: u64,
    last_silent_for_s: Option<u16>,
    max_silent_for_s: u16,
    missing_from_roster: u64,
}

/// Gateway journal figures that the host cannot see from its own clock.
#[derive(Debug, Default)]
struct MeshStats {
    round_trip_ms: BTreeMap<u32, Vec<u64>>,
    retries: BTreeMap<u32, u64>,
    evictions: BTreeMap<u32, u64>,
    turnaround_ms: Vec<u64>,
    preparation_ms: Vec<u64>,
    transmit_ms: Vec<u64>,
    entries: u64,
    missed_entries: u64,
    events: BTreeMap<&'static str, u64>,
}

struct Logs {
    directory: PathBuf,
    calls: BufWriter<File>,
    snapshots: BufWriter<File>,
    journal: BufWriter<File>,
    windows: BufWriter<File>,
}

struct Soak {
    args: Args,
    selector: DeviceSelector,
    gateway: GatewayNode,
    remotes: Vec<(NodeId, NodeHandle)>,
    logs: Logs,
    started: Instant,
    total: BTreeMap<(u32, &'static str), Series>,
    window: BTreeMap<(u32, &'static str), Series>,
    window_index: u64,
    health: BTreeMap<u32, Health>,
    mesh: MeshStats,
    cursor: Cursor,
    journal_position: u64,
    blink_on: BTreeMap<u32, bool>,
    reconnects: u64,
    ticks: u64,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Series {
    fn record(&mut self, latency_ms: u64, outcome: Option<&str>) {
        match outcome {
            None => self.latencies_ms.push(latency_ms),
            Some(kind) => {
                self.failures = self.failures.saturating_add(1);
                *self.errors.entry(kind.to_owned()).or_default() += 1;
            }
        }
    }

    fn summary(&self) -> SeriesSummary {
        let mut sorted = self.latencies_ms.clone();
        sorted.sort_unstable();
        let succeeded = sorted.len() as u64;
        let calls = succeeded.saturating_add(self.failures);
        let stat = |percentile_rank| if sorted.is_empty() { 0 } else { percentile(&sorted, percentile_rank) };
        #[allow(clippy::cast_precision_loss)]
        let (mean_ms, failure_percent) = (
            if sorted.is_empty() { 0.0 } else { round_tenth(sorted.iter().sum::<u64>() as f64 / sorted.len() as f64) },
            if calls == 0 { 0.0 } else { round_tenth(self.failures as f64 * 100.0 / calls as f64) },
        );
        SeriesSummary {
            calls,
            failures: self.failures,
            failure_percent,
            min_ms: sorted.first().copied().unwrap_or(0),
            mean_ms,
            p50_ms: stat(50),
            p95_ms: stat(95),
            p99_ms: stat(99),
            max_ms: sorted.last().copied().unwrap_or(0),
            errors: self.errors.clone(),
        }
    }
}

impl Health {
    /// Folds one diagnostics read in; an uptime that went backwards means the node restarted.
    fn observe(&mut self, diagnostics: NodeDiagnostics) -> bool {
        let rebooted = self.last.is_some_and(|last| diagnostics.uptime_ms < last.uptime_ms);
        if rebooted {
            self.reboots = self.reboots.saturating_add(1);
        }
        self.first.get_or_insert(diagnostics);
        self.last = Some(diagnostics);
        rebooted
    }

    fn call_outcome(&mut self, succeeded: bool, now: Instant) {
        if succeeded {
            if let Some(since) = self.failing_since.take() {
                let outage = u64::try_from(now.duration_since(since).as_millis()).unwrap_or(u64::MAX);
                self.longest_outage_ms = self.longest_outage_ms.max(outage);
            }
            self.failing_run = 0;
        } else {
            self.failing_since.get_or_insert(now);
            self.failing_run = self.failing_run.saturating_add(1);
            self.longest_failing_run = self.longest_failing_run.max(self.failing_run);
        }
    }

    fn summary(&self, id: u32) -> serde_json::Value {
        let delta = |pick: fn(&NodeDiagnostics) -> u64| match (self.first, self.last) {
            (Some(first), Some(last)) => Some(pick(&last).saturating_sub(pick(&first))),
            _ => None,
        };
        json!({
            "node": format!("{id:06}"),
            "identifier": self.identifier,
            "firmware": self.firmware,
            "reboots": self.reboots,
            "uptime_ms": self.last.map(|last| last.uptime_ms),
            "requests_received_delta": delta(|d| u64::from(d.requests.received)),
            "requests_failed_delta": delta(|d| u64::from(d.requests.failed)),
            "journal_overwritten_delta": delta(|d| u64::from(d.journal.overwritten)),
            "snapshot_failures": self.snapshot_failures,
            "longest_failing_run": self.longest_failing_run,
            "longest_outage_ms": self.longest_outage_ms,
            "state_mismatches": self.state_mismatches,
            "max_silent_for_s": self.max_silent_for_s,
            "missing_from_roster": self.missing_from_roster,
        })
    }
}

impl MeshStats {
    fn observe(&mut self, event: &JournalEvent) {
        self.entries = self.entries.saturating_add(1);
        *self.events.entry(event.name()).or_default() += 1;
        match *event {
            JournalEvent::MeshRoundTrip { peer, duration_ms, .. } => {
                self.round_trip_ms.entry(peer.0).or_default().push(u64::from(duration_ms));
            }
            JournalEvent::RequestRetried { peer, .. } => *self.retries.entry(peer.0).or_default() += 1,
            JournalEvent::NodeEvicted { node } => *self.evictions.entry(node.0).or_default() += 1,
            JournalEvent::MeshTransmit {
                turnaround_ms,
                preparation_ms,
                transmit_ms,
                ..
            } => {
                self.turnaround_ms.push(u64::from(turnaround_ms));
                self.preparation_ms.push(u64::from(preparation_ms));
                self.transmit_ms.push(u64::from(transmit_ms));
            }
            _ => {}
        }
    }

    fn summary(&self) -> serde_json::Value {
        let spread = |samples: &[u64]| {
            let series = Series {
                latencies_ms: samples.to_vec(),
                ..Series::default()
            };
            let summary = series.summary();
            json!({ "count": summary.calls, "min_ms": summary.min_ms, "mean_ms": summary.mean_ms, "p50_ms": summary.p50_ms,
                "p95_ms": summary.p95_ms, "p99_ms": summary.p99_ms, "max_ms": summary.max_ms })
        };
        let by_peer = |map: &BTreeMap<u32, u64>| map.iter().map(|(id, count)| (format!("{id:06}"), *count)).collect::<BTreeMap<_, _>>();
        json!({
            "entries": self.entries,
            "missed_entries": self.missed_entries,
            "events": self.events,
            "round_trip": self.round_trip_ms.iter().map(|(id, samples)| (format!("{id:06}"), spread(samples))).collect::<BTreeMap<_, _>>(),
            "retries": by_peer(&self.retries),
            "evictions": by_peer(&self.evictions),
            "transmit_turnaround": spread(&self.turnaround_ms),
            "transmit_preparation": spread(&self.preparation_ms),
            "transmit_airtime": spread(&self.transmit_ms),
        })
    }
}

impl Logs {
    fn create(directory: PathBuf) -> Result<Self> {
        fs::create_dir_all(&directory)?;
        let open = |name: &str| -> Result<BufWriter<File>> { Ok(BufWriter::new(File::create_new(directory.join(name))?)) };
        Ok(Self {
            calls: open("calls.jsonl")?,
            snapshots: open("snapshots.jsonl")?,
            journal: open("gateway-journal.jsonl")?,
            windows: open("windows.jsonl")?,
            directory,
        })
    }
}

impl Soak {
    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Logs a connection or journal event to the snapshot log, stamped with the run's clock.
    fn note(&mut self, mut line: serde_json::Value) -> Result<()> {
        line["t_ms"] = json!(self.elapsed_ms());
        write_line(&mut self.logs.snapshots, &line)
    }

    fn record_call(
        &mut self, node: NodeId, operation: &'static str, latency: Duration, outcome: Option<&str>, detail: Option<&str>,
    ) -> Result<()> {
        let latency_ms = u64::try_from(latency.as_millis()).unwrap_or(u64::MAX);
        let key = (node.0, operation);
        self.total.entry(key).or_default().record(latency_ms, outcome);
        self.window.entry(key).or_default().record(latency_ms, outcome);
        self.health.entry(node.0).or_default().call_outcome(outcome.is_none(), Instant::now());
        let line = json!({
            "t_ms": self.elapsed_ms(),
            "at_us": journal::now_us(),
            "node": format!("{:06}", node.0),
            "operation": operation,
            "ok": outcome.is_none(),
            "latency_ms": latency_ms,
            "error": outcome,
            "detail": detail,
        });
        write_line(&mut self.logs.calls, &line)
    }

    /// Calls one leaf: a read on odd ticks, and on even ticks a write that blink nodes must echo back.
    async fn call_remote(&mut self, index: usize) -> Result<()> {
        let (id, node) = self.remotes[index].clone();
        let identifier = self.health.get(&id.0).map(|health| health.identifier.clone()).unwrap_or_default();
        let write = identifier == BLINK && self.ticks / self.remotes.len() as u64 % 2 == 1;
        if !write {
            let started = Instant::now();
            let result = node.status().await;
            let latency = started.elapsed();
            let error = result.err().map(|error| (error_kind(&error), error.to_string()));
            return self.record_call(
                id,
                GATEWAY_OPERATION,
                latency,
                error.as_ref().map(|e| e.0.as_str()),
                error.as_ref().map(|e| e.1.as_str()),
            );
        }

        let on = !self.blink_on.get(&id.0).copied().unwrap_or(false);
        let started = Instant::now();
        let result = node.operation("hyphos.blink.set", &json!({ "on": on })).await;
        let latency = started.elapsed();
        match result {
            Ok(response) if response.get("on").and_then(serde_json::Value::as_bool) == Some(on) => {
                self.blink_on.insert(id.0, on);
                self.record_call(id, "hyphos.blink.set", latency, None, None)
            }
            Ok(response) => {
                self.health.entry(id.0).or_default().state_mismatches += 1;
                let detail = format!("asked on={on}, answered {response}");
                self.record_call(id, "hyphos.blink.set", latency, Some("StateMismatch"), Some(&detail))
            }
            Err(error) => self.record_call(id, "hyphos.blink.set", latency, Some(&error_kind(&error)), Some(&error.to_string())),
        }
    }

    /// Calls the next leaf and the gateway, then catches up with the journal.
    async fn tick(&mut self) -> Result<()> {
        let index = usize::try_from(self.ticks % self.remotes.len() as u64).unwrap_or(0);
        self.call_remote(index).await?;
        self.call_gateway().await?;
        self.drain_journal().await?;
        self.ticks = self.ticks.saturating_add(1);
        Ok(())
    }

    /// Reads the gateway's own status over USB, reconnecting when the port went away.
    async fn call_gateway(&mut self) -> Result<()> {
        let id = self.gateway.id();
        let started = Instant::now();
        let result = self.gateway.node().status().await;
        let latency = started.elapsed();
        let Err(error) = result else {
            return self.record_call(id, GATEWAY_OPERATION, latency, None, None);
        };
        let kind = error_kind(&error);
        self.record_call(id, GATEWAY_OPERATION, latency, Some(&kind), Some(&error.to_string()))?;
        if matches!(error, hyphos::Error::Connection(_) | hyphos::Error::Device(_)) {
            self.reconnect().await?;
        }
        Ok(())
    }

    async fn reconnect(&mut self) -> Result<()> {
        self.reconnects = self.reconnects.saturating_add(1);
        println!("[{}] gateway connection lost; reconnecting", clock(self.elapsed_ms()));
        while self.started.elapsed() < self.duration() {
            sleep(RECONNECT_BACKOFF).await;
            match GatewayNode::connect(self.selector.clone()).await {
                Ok(gateway) => {
                    self.remotes = self.remotes.iter().map(|(id, _)| (*id, gateway.remote(*id))).collect();
                    self.gateway = gateway;
                    self.cursor = Cursor::new();
                    self.note(json!({ "kind": "reconnected" }))?;
                    println!("[{}] gateway reconnected", clock(self.elapsed_ms()));
                    return Ok(());
                }
                Err(error) => self.note(json!({ "kind": "reconnect_failed", "error": error.to_string() }))?,
            }
        }
        Ok(())
    }

    /// Follows the gateway journal over USB; this spends no airtime.
    async fn drain_journal(&mut self) -> Result<()> {
        let id = self.gateway.id();
        for _ in 0..JOURNAL_PAGES_PER_TICK {
            let before = self.cursor.position();
            let entries = match self.cursor.next(self.gateway.node()).await {
                Ok(entries) => entries,
                Err(error) => {
                    self.note(json!({ "kind": "journal_failed", "error": error.to_string() }))?;
                    return Ok(());
                }
            };
            if let Some(first) = entries.first()
                && before != 0
                && first.sequence > before.saturating_add(1)
            {
                self.mesh.missed_entries = self.mesh.missed_entries.saturating_add(u64::from(first.sequence - before - 1));
            }
            for entry in &entries {
                self.journal_position = self.journal_position.saturating_add(1);
                write_line(&mut self.logs.journal, &Record::new(self.journal_position, id, entry))?;
                self.mesh.observe(&entry.event);
            }
            if self.cursor.is_caught_up() {
                break;
            }
        }
        Ok(())
    }

    /// Reads diagnostics from every node and the gateway's roster.
    async fn snapshot(&mut self) -> Result<()> {
        let t_ms = self.elapsed_ms();
        let mut nodes = vec![(self.gateway.id(), self.gateway.node().clone())];
        nodes.extend(self.remotes.iter().cloned());
        for (id, node) in nodes {
            let result = node.diagnostics().await;
            let health = self.health.entry(id.0).or_default();
            let line = match result {
                Ok(diagnostics) => {
                    if health.observe(diagnostics) {
                        println!("[{}] node {:06} rebooted (uptime went back to {} ms)", clock(t_ms), id.0, diagnostics.uptime_ms);
                    }
                    json!({ "t_ms": t_ms, "kind": "diagnostics", "node": format!("{:06}", id.0), "diagnostics": diagnostics })
                }
                Err(error) => {
                    health.snapshot_failures = health.snapshot_failures.saturating_add(1);
                    json!({ "t_ms": t_ms, "kind": "diagnostics_failed", "node": format!("{:06}", id.0), "error": error.to_string() })
                }
            };
            write_line(&mut self.logs.snapshots, &line)?;
        }

        let line = match self.gateway.scan().await {
            Ok(roster) => {
                for (id, _) in &self.remotes {
                    let health = self.health.entry(id.0).or_default();
                    match roster.iter().find(|summary| summary.info.id == *id) {
                        Some(summary) => {
                            health.last_silent_for_s = Some(summary.silent_for_s);
                            health.max_silent_for_s = health.max_silent_for_s.max(summary.silent_for_s);
                        }
                        None => health.missing_from_roster = health.missing_from_roster.saturating_add(1),
                    }
                }
                json!({ "t_ms": t_ms, "kind": "roster", "nodes": roster })
            }
            Err(error) => json!({ "t_ms": t_ms, "kind": "roster_failed", "error": error.to_string() }),
        };
        write_line(&mut self.logs.snapshots, &line)
    }

    fn close_window(&mut self) -> Result<()> {
        self.window_index = self.window_index.saturating_add(1);
        let t_ms = self.elapsed_ms();
        let mut series = BTreeMap::new();
        for ((node, operation), window) in std::mem::take(&mut self.window) {
            let summary = window.summary();
            println!(
                "[{}] window {} node {node:06} {operation}: calls={} failed={} p50={}ms p95={}ms max={}ms",
                clock(t_ms),
                self.window_index,
                summary.calls,
                summary.failures,
                summary.p50_ms,
                summary.p95_ms,
                summary.max_ms
            );
            series.insert(format!("{node:06} {operation}"), summary);
        }
        write_line(&mut self.logs.windows, &json!({ "t_ms": t_ms, "window": self.window_index, "series": series }))?;
        for writer in [&mut self.logs.calls, &mut self.logs.snapshots, &mut self.logs.journal, &mut self.logs.windows] {
            writer.flush()?;
        }
        Ok(())
    }

    const fn duration(&self) -> Duration {
        Duration::from_secs(self.args.minutes.saturating_mul(60))
    }

    /// Writes `summary.json`, prints the verdict, and lists every check that failed.
    fn finish(&mut self, interrupted: bool) -> Result<Vec<String>> {
        if !self.window.is_empty() {
            self.close_window()?;
        }
        let mut failures = Vec::new();
        let mut series = BTreeMap::new();
        for ((node, operation), total) in &self.total {
            let summary = total.summary();
            if summary.failure_percent > self.args.max_failure_percent {
                failures.push(format!("node {node:06} {operation} failed {}% of {} calls", summary.failure_percent, summary.calls));
            }
            series.insert(format!("{node:06} {operation}"), summary);
        }
        for (id, health) in &self.health {
            if health.reboots > 0 {
                failures.push(format!("node {id:06} rebooted {} times", health.reboots));
            }
            if health.state_mismatches > 0 {
                failures.push(format!("node {id:06} answered {} writes with the wrong LED state", health.state_mismatches));
            }
            if health.missing_from_roster > 0 {
                failures.push(format!("node {id:06} was missing from {} gateway rosters", health.missing_from_roster));
            }
        }
        if self.reconnects > 0 {
            failures.push(format!("the gateway's USB connection dropped {} times", self.reconnects));
        }
        if !self.mesh.evictions.is_empty() {
            failures.push(format!("the gateway evicted leaves {:?}", self.mesh.evictions));
        }

        let summary = json!({
            "passed": failures.is_empty(),
            "failures": failures,
            "interrupted": interrupted,
            "duration_ms": self.elapsed_ms(),
            "interval_ms": self.args.interval_ms,
            "gateway": format!("{:06}", self.gateway.id().0),
            "reconnects": self.reconnects,
            "calls": series,
            "nodes": self.health.iter().map(|(id, health)| health.summary(*id)).collect::<Vec<_>>(),
            "mesh": self.mesh.summary(),
        });
        let path = self.logs.directory.join("summary.json");
        fs::write(&path, serde_json::to_string_pretty(&summary)?)?;

        println!();
        println!("soak {} after {}", if failures.is_empty() { "PASSED" } else { "FAILED" }, clock(self.elapsed_ms()));
        for (name, summary) in summary["calls"].as_object().into_iter().flatten() {
            println!(
                "  {name}: calls={} failed={} ({}%) min={}ms mean={}ms p50={}ms p95={}ms p99={}ms max={}ms",
                summary["calls"],
                summary["failures"],
                summary["failure_percent"],
                summary["min_ms"],
                summary["mean_ms"],
                summary["p50_ms"],
                summary["p95_ms"],
                summary["p99_ms"],
                summary["max_ms"]
            );
        }
        for (peer, round_trip) in summary["mesh"]["round_trip"].as_object().into_iter().flatten() {
            println!(
                "  gateway round trip to {peer}: count={} p50={}ms p95={}ms max={}ms retries={}",
                round_trip["count"],
                round_trip["p50_ms"],
                round_trip["p95_ms"],
                round_trip["max_ms"],
                summary["mesh"]["retries"].get(peer).unwrap_or(&json!(0))
            );
        }
        for failure in &failures {
            println!("  FAIL {failure}");
        }
        println!("logs and summary in {}", self.logs.directory.display());
        Ok(failures)
    }
}

/* === Public Functions === */

pub(crate) async fn run(target: &Target, args: Args) -> Result<()> {
    if target.addresses_remote() {
        return Err(Error::Bench("soak calls leaves through the gateway: pass leaves with --remote, not --node".into()));
    }
    let gateway = GatewayNode::connect(target.selector()).await?;
    let description = gateway.node().describe().await?;
    let mut health = BTreeMap::new();
    health.insert(
        gateway.id().0,
        Health {
            identifier: description.info.identifier().to_owned(),
            firmware: description.info.firmware.to_string(),
            ..Health::default()
        },
    );

    let remotes = connect_leaves(&gateway, &args.remotes, &mut health).await?;

    let directory =
        args.output.clone().unwrap_or_else(|| Path::new(".stkr/soak").join(journal::now_us().div_euclid(1_000_000).to_string()));
    let logs = Logs::create(directory)?;
    let mut soak = Soak {
        selector: target.selector(),
        gateway,
        remotes,
        logs,
        started: Instant::now(),
        total: BTreeMap::new(),
        window: BTreeMap::new(),
        window_index: 0,
        health,
        mesh: MeshStats::default(),
        cursor: Cursor::new(),
        journal_position: 0,
        blink_on: BTreeMap::new(),
        reconnects: 0,
        ticks: 0,
        args,
    };
    let header = json!({
        "kind": "header",
        "at_us": journal::now_us(),
        "minutes": soak.args.minutes,
        "interval_ms": soak.args.interval_ms,
        "nodes": soak.health.iter().map(|(id, health)| json!({ "node": format!("{id:06}"), "identifier": health.identifier, "firmware": health.firmware })).collect::<Vec<_>>(),
    });
    write_line(&mut soak.logs.snapshots, &header)?;
    for (id, health) in &soak.health {
        println!("node {id:06} {} firmware {}", health.identifier, health.firmware);
    }
    println!(
        "soaking for {} min, one leaf call every {} ms; logs in {}; press Ctrl-C to stop early",
        soak.args.minutes,
        soak.args.interval_ms,
        soak.logs.directory.display()
    );

    let interrupted = tokio::signal::ctrl_c();
    tokio::pin!(interrupted);
    let mut ticker = interval(Duration::from_millis(soak.args.interval_ms.max(1)));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let snapshot_every = Duration::from_secs(soak.args.snapshot_s.max(1));
    let window_every = Duration::from_secs(soak.args.window_minutes.max(1).saturating_mul(60));
    let mut next_snapshot = Instant::now();
    let mut next_window = Instant::now() + window_every;
    let mut was_interrupted = false;

    while soak.started.elapsed() < soak.duration() {
        tokio::select! {
            result = &mut interrupted => {
                result?;
                was_interrupted = true;
                break;
            }
            result = async {
                ticker.tick().await;
                soak.tick().await
            } => result?,
        }
        if Instant::now() >= next_snapshot {
            soak.snapshot().await?;
            next_snapshot += snapshot_every;
        }
        if Instant::now() >= next_window {
            soak.close_window()?;
            next_window += window_every;
        }
    }

    soak.snapshot().await?;
    soak.drain_journal().await?;
    let failures = soak.finish(was_interrupted)?;
    if failures.is_empty() { Ok(()) } else { Err(Error::Bench(format!("soak failed {} checks; see summary.json", failures.len()))) }
}

/* === Private Functions === */

/// Describes each leaf once, so the first timed call does not also fetch its descriptor.
async fn connect_leaves(
    gateway: &GatewayNode, requested: &[NodeId], health: &mut BTreeMap<u32, Health>,
) -> Result<Vec<(NodeId, NodeHandle)>> {
    let ids =
        if requested.is_empty() { gateway.scan().await?.into_iter().map(|summary| summary.info.id).collect() } else { requested.to_vec() };
    if ids.is_empty() {
        return Err(Error::Bench("the gateway reports no leaves; pass one with --remote".into()));
    }
    let mut remotes = Vec::new();
    for id in ids {
        let node = gateway.remote(id);
        let info = node.describe().await?.info;
        node.descriptor().await?;
        health.insert(
            id.0,
            Health {
                identifier: info.identifier().to_owned(),
                firmware: info.firmware.to_string(),
                ..Health::default()
            },
        );
        remotes.push((id, node));
    }
    Ok(remotes)
}

fn write_line(writer: &mut impl Write, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    Ok(())
}

/// The error's variant name, such as `Timeout` or `NodeUnreachable`, for bucketing.
fn error_kind(error: &hyphos::Error) -> String {
    let debug = format!("{error:?}");
    debug.split(|character: char| !character.is_alphanumeric()).next().unwrap_or_default().to_owned()
}

fn clock(elapsed_ms: u64) -> String {
    let seconds = elapsed_ms / 1000;
    format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

fn round_tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;
    use hyphos::{
        RequestId,
        node::{JournalSummary, RequestDiagnostics},
    };

    fn diagnostics(uptime_ms: u64) -> NodeDiagnostics {
        NodeDiagnostics {
            node: NodeId(471_810),
            uptime_ms,
            requests: RequestDiagnostics { received: 0, succeeded: 0, failed: 0 },
            journal: JournalSummary {
                retained: 0,
                oldest_sequence: 0,
                latest_sequence: 0,
                overwritten: 0,
            },
        }
    }

    #[test]
    fn series_summarizes_latencies_and_failures() {
        let mut series = Series::default();
        for latency in [40, 10, 30, 20] {
            series.record(latency, None);
        }
        series.record(8000, Some("Timeout"));

        let summary = series.summary();

        assert_eq!((summary.calls, summary.failures, summary.failure_percent), (5, 1, 20.0));
        assert_eq!((summary.min_ms, summary.p50_ms, summary.max_ms, summary.mean_ms), (10, 20, 40, 25.0));
        assert_eq!(summary.errors.get("Timeout"), Some(&1));
    }

    #[test]
    fn empty_series_reports_zeroes() {
        let summary = Series::default().summary();

        assert_eq!((summary.calls, summary.p99_ms, summary.mean_ms), (0, 0, 0.0));
    }

    #[test]
    fn uptime_going_back_counts_a_reboot() {
        let mut health = Health::default();

        assert!(!health.observe(diagnostics(1_000)));
        assert!(!health.observe(diagnostics(61_000)));
        assert!(health.observe(diagnostics(500)));
        assert_eq!(health.reboots, 1);
    }

    #[test]
    fn outages_track_the_longest_failing_run() {
        let mut health = Health::default();
        let start = Instant::now();

        health.call_outcome(false, start);
        health.call_outcome(false, start + Duration::from_millis(1000));
        health.call_outcome(true, start + Duration::from_millis(2500));
        health.call_outcome(false, start + Duration::from_millis(3000));

        assert_eq!((health.longest_failing_run, health.longest_outage_ms, health.failing_run), (2, 2500, 1));
    }

    #[test]
    fn errors_bucket_by_variant() {
        assert_eq!(error_kind(&hyphos::Error::Timeout), "Timeout");
        assert_eq!(error_kind(&hyphos::Error::NodeUnreachable { node: NodeId(471_810), silent_for_s: 9 }), "NodeUnreachable");
        assert_eq!(error_kind(&hyphos::Error::Connection("gone".into())), "Connection");
    }

    #[test]
    fn mesh_stats_collect_round_trips_and_retries() {
        let mut mesh = MeshStats::default();
        let peer = NodeId(471_810);
        let request_id = RequestId(1);

        mesh.observe(&JournalEvent::MeshRoundTrip { peer, request_id, duration_ms: 120 });
        mesh.observe(&JournalEvent::RequestRetried { peer, request_id, retry: 1 });

        assert_eq!(mesh.round_trip_ms.get(&peer.0), Some(&vec![120]));
        assert_eq!(mesh.retries.get(&peer.0), Some(&1));
        assert_eq!(mesh.entries, 2);
    }

    #[test]
    fn clock_formats_hours() {
        assert_eq!(clock(7_261_000), "02:01:01");
    }
}
