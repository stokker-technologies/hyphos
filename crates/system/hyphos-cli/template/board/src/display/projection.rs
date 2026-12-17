/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Projection from chassis UI snapshots onto the driver display model.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::fmt::Write as _;

// Third Party Imports

// Local Imports
use crate::display;
use hyphos_core::{
    node::StatusValue,
    ui::{ActivityDirection, ActivityState, RequestActivity, Snapshot},
};
use hyphos_protocol::{contract::Metadata, node::NodeId};

/* === Constants === */

// This is the only module that sees both the chassis's status-row budget and
// the driver's row capacity, so the tie between them lives here rather than
// as prose.
const _: () =
    assert!(display::MAX_STATUS_ROWS >= hyphos_core::node::MAX_STATUS_ROWS, "driver row capacity must fit every chassis status row");

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

#[cfg(target_arch = "arm")]
pub async fn run(mut snapshots: hyphos_core::ui::Receiver, screen: &'static display::Screen) -> ! {
    let mut snapshot = snapshots.get().await;
    loop {
        screen.publish(|view| project(&snapshot, view)).await;
        snapshot = snapshots.changed().await;
    }
}

/// Rewrites `view` from the chassis snapshot in place, one row or page at a time.
pub fn project(snapshot: &Snapshot, view: &mut display::Snapshot) {
    let local_id = snapshot.local.id;
    view.local.identity = local_identity(&snapshot.local.metadata, local_id);
    view.local.rows.clear();
    for row in snapshot.local.rows.rows() {
        push_row(&mut view.local.rows, row.label, status_value(row.value));
    }
    view.activity = activity(snapshot.activity, local_id, local_id);
    view.nearby.clear();
    for page in most_recently_seen(snapshot) {
        let _ = view.nearby.push(display::NearbyPage {
            identity: nearby_identity(page),
            rows: heapless::Vec::new(),
            activity: activity(snapshot.nearby_activity(page.id), page.id, local_id),
            last_seen_ms: page.last_seen_ms,
        });
    }
}

/* === Private Functions === */

fn most_recently_seen(snapshot: &Snapshot) -> heapless::Vec<&hyphos_core::ui::NearbyPage, { display::MAX_NEARBY_PAGES }> {
    let mut selected: heapless::Vec<&hyphos_core::ui::NearbyPage, { display::MAX_NEARBY_PAGES }> = heapless::Vec::new();
    for page in &snapshot.nearby {
        let position = selected.iter().position(|kept| page.last_seen_ms > kept.last_seen_ms).unwrap_or(selected.len());
        if selected.is_full() {
            if position == selected.len() {
                continue;
            }
            let _ = selected.pop();
        }
        let _ = selected.insert(position, page);
    }
    selected
}

fn local_identity(metadata: &Metadata, id: NodeId) -> display::Identity {
    let mut identity = display::Identity::new(id.0, metadata.label);
    if identity.label.is_empty() {
        identity.label = display::text(metadata.identifier);
    }
    identity.identifier = display::text(metadata.identifier);
    identity.description = display::text(metadata.description);
    for tag in metadata.tags {
        if identity.tags.push(display::text(tag)).is_err() {
            break;
        }
    }
    identity
}

// A gateway learns a peer's label and identifier when it describes the peer; its description and tags stay in the
// peer's own firmware. Until then the peer is known only by its id.
fn nearby_identity(page: &hyphos_core::ui::NearbyPage) -> display::Identity {
    let label = if page.label.is_empty() { "Node" } else { page.label.as_str() };
    let mut identity = display::Identity::new(page.id.0, label);
    identity.identifier = display::text(page.identifier.as_str());
    identity
}

fn push_row(rows: &mut heapless::Vec<display::Row, { display::MAX_STATUS_ROWS }>, label: &str, value: display::Value) {
    let _ = rows.push(display::Row {
        label: display::text(label),
        value,
        tone: display::Tone::Neutral,
    });
}

fn status_value(value: StatusValue) -> display::Value {
    let mut text = display::Value::new();
    match value {
        StatusValue::Count(count) => {
            let _ = write!(text, "{count}");
        }
        StatusValue::Ratio(count, total) => {
            let _ = write!(text, "{count} / {total}");
        }
        StatusValue::RoundTrip(stats) => {
            let _ = write!(text, "{} / {} ms", stats.last_ms, stats.mean_ms);
        }
        StatusValue::Text(value) => {
            let _ = text.push_str(value);
        }
    }
    text
}

/// One line for the last call seen from `viewpoint`: where it went or came from, and how it ended.
fn activity(activity: Option<RequestActivity>, viewpoint: NodeId, observer: NodeId) -> display::Activity {
    let mut summary = display::Value::new();
    let Some((direction, state)) =
        activity.and_then(|activity| activity.direction_from(viewpoint, observer).map(|direction| (direction, activity.state)))
    else {
        let _ = summary.push_str("None yet");
        return display::Activity { summary, tone: display::Tone::Neutral };
    };
    let _ = match direction {
        ActivityDirection::Outgoing(node) => write!(summary, "To {:06}", node.0),
        ActivityDirection::Incoming(node) => write!(summary, "From {:06}", node.0),
        ActivityDirection::LocalUsb => write!(summary, "USB"),
    };
    let (outcome, tone) = match state {
        ActivityState::Pending => ("Pending", display::Tone::Pending),
        ActivityState::Succeeded => ("OK", display::Tone::Positive),
        ActivityState::Failed => ("Failed", display::Tone::Negative),
    };
    let _ = write!(summary, " {outcome}");
    display::Activity { summary, tone }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use hyphos_core::node::Origin;
    use hyphos_core::ui::{LocalPage, NearbyPage};
    use hyphos_protocol::{
        node::{NodeLabel, RequestId},
        nodes::NodeIdentifier,
    };

    use super::*;

    fn projected(snapshot: &Snapshot) -> display::Snapshot {
        let mut view = display::Snapshot::default();
        project(snapshot, &mut view);
        view
    }

    const LOCAL: NodeId = NodeId(566_114);
    const PEER: NodeId = NodeId(273_282);
    const GATEWAY: Metadata =
        Metadata::new("hyphos.gateway", "Gateway").description("Brokers mesh traffic for a USB host.").tags(&["mesh", "usb"]);

    fn nearby(id: u32, last_seen_ms: u64) -> NearbyPage {
        NearbyPage {
            id: NodeId(id),
            identifier: NodeIdentifier::try_from("hyphos.rotator").unwrap(),
            label: NodeLabel::try_from("Rotator").unwrap(),
            last_seen_ms,
        }
    }

    #[test]
    fn local_page_identity() {
        let mut snapshot = Snapshot::new(LocalPage::new(LOCAL, GATEWAY));
        snapshot.local.rows.push("Nearby Devices", StatusValue::Count(3));
        snapshot.activity = Some(RequestActivity::observed(Origin::Usb, RequestId(17), LOCAL));

        let view = projected(&snapshot);
        assert_eq!(view.local.identity.id, LOCAL.0);
        assert_eq!(view.local.identity.label.as_str(), "Gateway");
        assert_eq!(view.local.identity.identifier.as_str(), "hyphos.gateway");
        assert_eq!(view.local.identity.description.as_str(), "Brokers mesh traffic for a USB host.");
        assert_eq!(
            view.local.identity.tags.iter().map(heapless::String::as_str).collect::<heapless::Vec<_, 4>>().as_slice(),
            &["mesh", "usb"]
        );
        assert_eq!(view.local.rows[0].label.as_str(), "Nearby Devices");
        assert_eq!(view.local.rows[0].value.as_str(), "3");
        assert_eq!(view.activity.summary.as_str(), "USB Pending");
        assert_eq!(view.activity.tone, display::Tone::Pending);
    }

    #[test]
    fn unlabeled_node_titles() {
        let snapshot = Snapshot::new(LocalPage::new(LOCAL, Metadata::new("acme.probe", "")));

        assert_eq!(projected(&snapshot).local.identity.label.as_str(), "acme.probe");
    }

    #[test]
    fn forwarded_activity_page() {
        let mut snapshot = Snapshot::new(LocalPage::new(LOCAL, GATEWAY));
        snapshot.upsert_nearby(nearby(PEER.0, 5));
        let mut call = RequestActivity::observed(Origin::Usb, RequestId(20), PEER);
        call.complete(Origin::Usb, RequestId(20), false);
        snapshot.activity = Some(call);

        let view = projected(&snapshot);
        assert_eq!(view.activity.summary.as_str(), "To 273282 Failed");
        assert_eq!(view.activity.tone, display::Tone::Negative);
        assert_eq!(view.nearby[0].identity.label.as_str(), "Rotator");
        assert_eq!(view.nearby[0].identity.identifier.as_str(), "hyphos.rotator");
        assert_eq!(view.nearby[0].activity.summary.as_str(), "From 566114 Failed");
    }

    #[test]
    fn undescribed_peer_titles() {
        let mut snapshot = Snapshot::new(LocalPage::new(LOCAL, GATEWAY));
        snapshot.upsert_nearby(NearbyPage {
            id: PEER,
            identifier: NodeIdentifier::new(),
            label: NodeLabel::new(),
            last_seen_ms: 0,
        });

        let view = projected(&snapshot);
        assert_eq!(view.nearby[0].identity.label.as_str(), "Node");
        assert!(view.nearby[0].identity.identifier.is_empty());
    }

    #[test]
    fn nearby_pages_devices() {
        let mut snapshot = Snapshot::new(LocalPage::new(LOCAL, GATEWAY));
        for offset in 0..=display::MAX_NEARBY_PAGES {
            let offset = u32::try_from(offset).unwrap();
            snapshot.upsert_nearby(nearby(200_000 + offset, u64::from(offset)));
        }

        let view = projected(&snapshot);
        assert_eq!(view.nearby.len(), display::MAX_NEARBY_PAGES);
        // The oldest sighting (offset zero) is the one evicted.
        assert!(view.nearby.iter().all(|page| page.identity.id != 200_000));
        assert_eq!(view.nearby[0].identity.id, 200_008);
    }
}
