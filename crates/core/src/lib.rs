// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-core` — the T0 types every Ever Pay crate shares.
//!
//! Money is exact everywhere: [`Money`] is `i64` minor units, [`Rate`] is a reduced rational of
//! nanominor per nanosecond, accrual is `i128` nanominor. No float constructor exists for any of
//! them, and `clippy::float_arithmetic` is denied workspace-wide (constitution III).

pub mod currency;
pub mod error;
pub mod event;
pub mod id;
pub mod instant;
pub mod money;
pub mod provider;
pub mod rate;

pub use currency::Currency;
pub use error::{EverPayError, Result, TRANSIENT_DATABASE};
pub use event::{EventEnvelope, EventType};
pub use id::{Id, IdKind};
pub use instant::{Duration, Instant};
pub use money::{Money, NANO_PER_MINOR};
pub use provider::{SystemProvider, TimeIdProvider};
pub use rate::{Per, Rate, RateSpec};
