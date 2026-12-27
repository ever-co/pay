// SPDX-License-Identifier: Apache-2.0
//! ISO 4217 currencies with their minor-unit exponent. USD is the one currency flows accept; the
//! others exist so that exponents 0 and 3 are exercised (spec 001 edge cases).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::error::EverPayError;

/// A currency the engine can represent. Which ones a deployment accepts is configuration
/// ([`Currency::launch_allowed`]); the type itself knows only codes and exponents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "UPPERCASE")]
pub enum Currency {
    /// US dollar, exponent 2 — the one currency flows accept.
    Usd,
    /// Euro, exponent 2.
    Eur,
    /// Pound sterling, exponent 2.
    Gbp,
    /// Japanese yen, exponent 0.
    Jpy,
    /// Kuwaiti dinar, exponent 3.
    Kwd,
}

impl Currency {
    /// Digits after the decimal point in the major unit.
    #[must_use]
    pub const fn exponent(self) -> u32 {
        match self {
            Self::Usd | Self::Eur | Self::Gbp => 2,
            Self::Jpy => 0,
            Self::Kwd => 3,
        }
    }

    /// The ISO code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Usd => "USD",
            Self::Eur => "EUR",
            Self::Gbp => "GBP",
            Self::Jpy => "JPY",
            Self::Kwd => "KWD",
        }
    }

    /// Whether flows may be opened in this currency (USD only).
    #[must_use]
    pub const fn launch_allowed(self) -> bool {
        matches!(self, Self::Usd)
    }

    /// Minor units per major unit (`10^exponent`).
    #[must_use]
    pub const fn minor_per_major(self) -> i64 {
        10_i64.pow(self.exponent())
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl FromStr for Currency {
    type Err = EverPayError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_uppercase().as_str() {
            "USD" => Ok(Self::Usd),
            "EUR" => Ok(Self::Eur),
            "GBP" => Ok(Self::Gbp),
            "JPY" => Ok(Self::Jpy),
            "KWD" => Ok(Self::Kwd),
            _ => Err(EverPayError::invalid(
                "currency",
                format!("unknown currency `{s}`"),
            )),
        }
    }
}
