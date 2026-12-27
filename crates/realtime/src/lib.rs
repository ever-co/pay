// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-realtime` — the bounded hub between the outbox and SSE (constitution V, spec 004 US3).
//!
//! Committed outbox rows reach the hub only after commit (a Postgres `NOTIFY` fired by the insert
//! is delivered at commit). The hub is a bounded broadcast: a slow subscriber lags and is told to
//! re-sync, it never makes the node buffer without limit (`unbounded_channel` is banned). What the
//! stream carries is a **public projection**: the event's type and ids and the flow's sync — never a
//! snapshot field outside the allow-list.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

/// Hub capacity per node.
pub const HUB_CAPACITY: usize = 4_096;

/// One message on the hub.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubMessage {
    /// Monotone per node (the outbox sequence), used as the SSE id.
    pub seq: i64,
    /// The tenant.
    pub account_id: Option<uuid::Uuid>,
    /// Topics it belongs to (`flow:flow_…`, `payee:pye_…`, `payer:pyr_…`, `account`).
    pub topics: Vec<String>,
    /// The event type.
    pub event_type: String,
    /// The public projection (allow-listed).
    pub public: Value,
}

/// The hub.
#[derive(Debug, Clone)]
pub struct Hub {
    tx: broadcast::Sender<HubMessage>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    /// A hub with the default capacity.
    #[must_use]
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(HUB_CAPACITY);
        Self { tx }
    }

    /// Publish (no subscriber is fine).
    pub fn publish(&self, m: HubMessage) {
        let _ = self.tx.send(m);
    }

    /// Subscribe.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<HubMessage> {
        self.tx.subscribe()
    }
}

/// The fields a public projection of an event may carry. Everything else is dropped.
pub const PUBLIC_EVENT_FIELDS: &[&str] = &[
    "id",
    "object",
    "type",
    "created",
    "livemode",
    "related_object",
];
/// The fields of a sync (doc 04 §9) — the only object data that rides the stream.
pub const PUBLIC_SYNC_FIELDS: &[&str] = &[
    "flow",
    "settled",
    "residue_nano",
    "rate",
    "currency",
    "state",
    "settled_through",
    "stops_at",
    "server_now",
    "paused_reason",
];

/// Keep only allow-listed keys.
#[must_use]
pub fn project(v: &Value, allow: &[&str]) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| allow.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        ),
        _ => Value::Null,
    }
}

/// The public projection of an event with an optional sync.
#[must_use]
pub fn public_projection(event: &Value, sync: Option<&Value>) -> Value {
    let mut out = project(event, PUBLIC_EVENT_FIELDS);
    if let (Value::Object(m), Some(s)) = (&mut out, sync) {
        m.insert("sync".into(), project(s, PUBLIC_SYNC_FIELDS));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_drops_everything_outside_the_allow_list_known_dirty_control() {
        let event = serde_json::json!({"id":"evt_1","type":"flow.paused","data":{"payer":{"email":"a@b.c"}},"secret":"x"});
        let sync = serde_json::json!({"flow":"flow_1","settled":"1.00","email":"leak@x"});
        let p = public_projection(&event, Some(&sync));
        let s = p.to_string();
        assert!(!s.contains("a@b.c") && !s.contains("leak@x") && !s.contains("secret"));
        assert!(s.contains("flow.paused") && s.contains("flow_1"));
    }
}
