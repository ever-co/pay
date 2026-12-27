// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-engine` — THE framework core: flows, segments, exact accrual, checkpoints, fees,
//! caps and the sync. `math` is pure and property-tested; `pg` is the store and the transitions,
//! inside the caller's transaction (doc 03 §2.2).

pub mod math;
pub mod pg;
