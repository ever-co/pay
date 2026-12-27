// SPDX-License-Identifier: Apache-2.0
//! `time-heartbeat` — lease-based flows (doc 04 §5.2): a heartbeat extends `lease_until` and sets
//! the `attended` gate; a missing heartbeat ends the segment at `last + lease` with reason
//! `lease_expired`, even when the sweeper runs late. The engine owns the arithmetic; this plugin
//! owns the defaults and the rate limit.

use ever_pay_plugin_api::{Manifest, Plugin, Registrar};

/// Default lease (60 seconds).
pub const DEFAULT_LEASE_NS: i64 = 60_000_000_000;
/// Shortest lease.
pub const MIN_LEASE_NS: i64 = 15_000_000_000;
/// Longest lease.
pub const MAX_LEASE_NS: i64 = 3_600_000_000_000;

/// The plugin.
#[derive(Debug, Default, Clone, Copy)]
pub struct TimeHeartbeatPlugin;

impl Plugin for TimeHeartbeatPlugin {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "time-heartbeat",
            version: env!("CARGO_PKG_VERSION"),
            description: "Lease-based flows: heartbeats keep a flow accruing",
        }
    }
    fn register(&self, _r: &mut dyn Registrar) -> Result<(), String> {
        Ok(())
    }
}
