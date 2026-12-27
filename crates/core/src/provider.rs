// SPDX-License-Identifier: Apache-2.0
//! The time-and-id provider (spec 001 FR-002, doc 04 §2.1): every write takes its instants and its
//! ids from one injected source, so a test clock replays byte-identically (doc 15 test 10).

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use ulid::Ulid;

use crate::id::Id;
use crate::instant::Instant;

/// Where `now` and new ids come from.
pub trait TimeIdProvider: Send + Sync {
    /// The current instant.
    fn now(&self) -> Instant;
    /// A new time-ordered id.
    fn new_id(&self) -> Id;
}

/// Production: the system clock (microseconds widened to nanoseconds) and random ULIDs.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemProvider;

impl TimeIdProvider for SystemProvider {
    fn now(&self) -> Instant {
        let ns = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
        // observed instants are microsecond-precise, widened (doc 04 §2.1)
        let us = ns / 1_000;
        Instant(i64::try_from(us * 1_000).unwrap_or(i64::MAX))
    }

    fn new_id(&self) -> Id {
        Id::from_ulid(Ulid::new())
    }
}

/// A frozen instant with a deterministic id sequence (test clocks and tests).
#[derive(Debug)]
pub struct FixedProvider {
    now: AtomicI64,
    seq: AtomicU64,
    seed: u64,
}

impl FixedProvider {
    /// A provider frozen at `now_ns`, with ids derived from `seed`.
    #[must_use]
    pub const fn new(now_ns: i64, seed: u64) -> Self {
        Self {
            now: AtomicI64::new(now_ns),
            seq: AtomicU64::new(0),
            seed,
        }
    }

    /// Move the frozen instant.
    pub fn set(&self, now_ns: i64) {
        self.now.store(now_ns, Ordering::SeqCst);
    }
}

impl TimeIdProvider for FixedProvider {
    fn now(&self) -> Instant {
        Instant(self.now.load(Ordering::SeqCst))
    }

    fn new_id(&self) -> Id {
        let n = self.seq.fetch_add(1, Ordering::SeqCst);
        let ms = u64::try_from(self.now.load(Ordering::SeqCst) / 1_000_000).unwrap_or(0);
        Id::from_ulid(Ulid::from_parts(
            ms,
            (u128::from(self.seed) << 64) | u128::from(n),
        ))
    }
}
