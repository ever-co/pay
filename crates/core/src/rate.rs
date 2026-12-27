// SPDX-License-Identifier: Apache-2.0
//! `Rate` — money per unit of time as an exact reduced rational of **nanominor per nanosecond**
//! (doc 04 §2.4). `$120/hour` is exactly `10/3`. No `month` or `year` period exists.

use serde::{Deserialize, Serialize};

use crate::currency::Currency;
use crate::error::{EverPayError, Result};
use crate::instant::Duration;
use crate::money::{NANO_PER_MINOR, format_scaled, parse_decimal_scaled};

/// The sanity bound: `num / den ≤ 10⁶` nanominor/ns, exactly $10,000 per second.
pub const MAX_RATE_NANOMINOR_PER_NS: i128 = 1_000_000;
/// Overflow bound on the reduced numerator (doc 04 §2.4).
pub const MAX_NUM: i128 = 1_000_000_000_000_000_000;
/// Overflow bound on the reduced denominator.
pub const MAX_DEN: u64 = 1_000_000_000_000_000;
/// One week in nanoseconds — the longest `per`.
pub const WEEK_NS: i64 = 7 * 86_400 * 1_000_000_000;

/// The period a rate is quoted per.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Per {
    /// Per second.
    Second,
    /// Per minute.
    Minute,
    /// Per hour.
    Hour,
    /// Per day (86,400 s; a physical day, not a calendar one).
    Day,
    /// Per week.
    Week,
    /// An ISO-8601 duration in whole seconds between 1 s and 1 week (`PT15M`).
    Iso(String),
}

impl Per {
    /// Parse the wire value. `month` and `year` are refused with the reason.
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "second" => Self::Second,
            "minute" => Self::Minute,
            "hour" => Self::Hour,
            "day" => Self::Day,
            "week" => Self::Week,
            "month" | "year" => {
                return Err(EverPayError::invalid(
                    "rate.per",
                    "a month or a year is a calendar statement, not a physical one: quote the rate per hour, day or week and use `cap` for a monthly amount",
                ));
            }
            other if other.starts_with('P') => Self::Iso(other.to_string()),
            other => {
                return Err(EverPayError::invalid(
                    "rate.per",
                    format!("unknown period `{other}`"),
                ));
            }
        })
    }

    /// The period in nanoseconds, validated to `1 s ≤ per ≤ 1 week` in whole seconds.
    pub fn nanos(&self) -> Result<i64> {
        let ns = match self {
            Self::Second => 1_000_000_000,
            Self::Minute => 60_000_000_000,
            Self::Hour => 3_600_000_000_000,
            Self::Day => 86_400_000_000_000,
            Self::Week => WEEK_NS,
            Self::Iso(s) => Duration::parse_iso(s)?.0,
        };
        if !(1_000_000_000..=WEEK_NS).contains(&ns) || ns % 1_000_000_000 != 0 {
            return Err(EverPayError::invalid(
                "rate.per",
                "`per` must be whole seconds between 1 second and 1 week",
            ));
        }
        Ok(ns)
    }

    /// The wire value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Second => "second",
            Self::Minute => "minute",
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Iso(s) => s,
        }
    }
}

/// The request shape of a rate: `{ "amount": "120.00", "currency": "USD", "per": "hour" }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateSpec {
    /// Decimal string in major units.
    pub amount: String,
    /// ISO currency code.
    pub currency: Currency,
    /// `second | minute | hour | day | week` or an ISO-8601 duration.
    pub per: String,
}

/// An exact rate: `num` nanominor per `den` nanoseconds, reduced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rate {
    num: i128,
    den: u64,
    currency: Currency,
}

const fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

impl Rate {
    /// Build from a reduced-or-not rational, enforcing every bound. `num = 0` is the zero rate
    /// (legal for paused segments and zero fees, never for a flow's own rate at open).
    pub fn from_parts(num: i128, den: u64, currency: Currency) -> Result<Self> {
        if den == 0 {
            return Err(EverPayError::invalid("rate", "denominator is zero"));
        }
        if num < 0 {
            return Err(EverPayError::invalid("rate", "a rate is never negative"));
        }
        let g = gcd(num.unsigned_abs(), u128::from(den)).max(1);
        let g_i = i128::try_from(g).map_err(|_| EverPayError::Arithmetic("gcd"))?;
        let num = num / g_i;
        let den =
            u64::try_from(u128::from(den) / g).map_err(|_| EverPayError::Arithmetic("gcd"))?;
        if num > MAX_NUM || den > MAX_DEN {
            return Err(EverPayError::invalid(
                "rate",
                "rate outside the representable bounds",
            ));
        }
        let max = MAX_RATE_NANOMINOR_PER_NS
            .checked_mul(i128::from(den))
            .ok_or(EverPayError::Arithmetic("rate bound"))?;
        if num > max {
            return Err(EverPayError::invalid(
                "rate",
                "rate above $10,000 per second (the sanity bound)",
            ));
        }
        Ok(Self { num, den, currency })
    }

    /// The zero rate of a currency.
    #[must_use]
    pub const fn zero(currency: Currency) -> Self {
        Self {
            num: 0,
            den: 1,
            currency,
        }
    }

    /// Parse the wire shape. The input precision is `exponent + 7` decimal places of the major
    /// unit; more digits are refused, never rounded (spec 001 US2).
    pub fn parse(spec: &RateSpec) -> Result<Self> {
        let exp = spec.currency.exponent();
        let num = parse_decimal_scaled(&spec.amount, exp + 7, exp + 9)
            .map_err(|d| EverPayError::invalid("rate.amount", d))?;
        if num <= 0 {
            return Err(EverPayError::invalid(
                "rate.amount",
                "a rate must be greater than zero",
            ));
        }
        let per = Per::parse(&spec.per)?;
        let den = u64::try_from(per.nanos()?).map_err(|_| EverPayError::Arithmetic("per"))?;
        Self::from_parts(num, den, spec.currency)
    }

    /// Reduced numerator (nanominor).
    #[must_use]
    pub const fn num(&self) -> i128 {
        self.num
    }

    /// Reduced denominator (nanoseconds).
    #[must_use]
    pub const fn den(&self) -> u64 {
        self.den
    }

    /// The currency.
    #[must_use]
    pub const fn currency(&self) -> Currency {
        self.currency
    }

    /// True for the zero rate.
    #[must_use]
    pub const fn is_zero(&self) -> bool {
        self.num == 0
    }

    /// `floor(num × Δ / den)` — a checked `i128` multiply then one integer division (doc 04 §3.1).
    /// A negative `Δ` accrues zero.
    pub fn accrue(&self, delta_ns: i64) -> Result<i128> {
        if delta_ns <= 0 || self.num == 0 {
            return Ok(0);
        }
        let p = self
            .num
            .checked_mul(i128::from(delta_ns))
            .ok_or(EverPayError::Arithmetic("accrual overflow"))?;
        Ok(p / i128::from(self.den))
    }

    /// Sum of two rates of one currency (the payer's outflow: rate + surcharge).
    pub fn checked_add(&self, other: &Self) -> Result<Self> {
        if self.currency != other.currency {
            return Err(EverPayError::Arithmetic("currency mismatch"));
        }
        if other.num == 0 {
            return Ok(*self);
        }
        if self.num == 0 {
            return Ok(*other);
        }
        let num = self
            .num
            .checked_mul(i128::from(other.den))
            .and_then(|a| a.checked_add(other.num.checked_mul(i128::from(self.den))?))
            .ok_or(EverPayError::Arithmetic("rate overflow"))?;
        let den = self
            .den
            .checked_mul(other.den)
            .ok_or(EverPayError::Arithmetic("rate overflow"))?;
        Self::from_parts(num, den, self.currency)
    }

    /// This rate scaled by `ppm / 10⁶` (a fee rate derived from a flow's rate). Exact.
    pub fn scale_ppm(&self, ppm: u32) -> Result<Self> {
        if ppm == 0 {
            return Ok(Self::zero(self.currency));
        }
        let num = self
            .num
            .checked_mul(i128::from(ppm))
            .ok_or(EverPayError::Arithmetic("fee rate"))?;
        let den = self
            .den
            .checked_mul(1_000_000)
            .ok_or(EverPayError::Arithmetic("fee rate"))?;
        Self::from_parts(num, den, self.currency)
    }

    /// `floor(other / self × 10⁶)` — the fraction another rate of the same currency is of this
    /// one, in parts per million (fee legs are held as integer fractions, doc 04 §3.4).
    pub fn ppm_of(&self, other: &Self) -> Result<u32> {
        if self.currency != other.currency {
            return Err(EverPayError::invalid(
                "fees",
                "a fee rate must be in the flow's currency",
            ));
        }
        if self.num == 0 {
            return Err(EverPayError::Arithmetic("division by the zero rate"));
        }
        // other.num/other.den ÷ self.num/self.den × 10⁶
        let n = other
            .num
            .checked_mul(i128::from(self.den))
            .and_then(|x| x.checked_mul(1_000_000))
            .ok_or(EverPayError::Arithmetic("fee fraction"))?;
        let d = self
            .num
            .checked_mul(i128::from(other.den))
            .ok_or(EverPayError::Arithmetic("fee fraction"))?;
        u32::try_from(n / d)
            .map_err(|_| EverPayError::invalid("fees", "a fee cannot exceed the rate"))
    }

    /// The nanoseconds needed to accrue `nanominor` at this rate, rounded **up** (used for cap
    /// instants, doc 04 §7: the cap is reached, never fallen short of).
    pub fn ns_to_accrue(&self, nanominor: i128) -> Result<i64> {
        if self.num == 0 {
            return Err(EverPayError::Arithmetic("the zero rate never accrues"));
        }
        if nanominor <= 0 {
            return Ok(0);
        }
        let p = nanominor
            .checked_mul(i128::from(self.den))
            .ok_or(EverPayError::Arithmetic("instant overflow"))?;
        let q = (p + self.num - 1) / self.num;
        i64::try_from(q).map_err(|_| EverPayError::Arithmetic("instant overflow"))
    }

    /// The nanoseconds this rate can run on `nanominor` before it is spent, rounded **down**
    /// (runway, doc 04 §6.2).
    pub fn ns_affordable(&self, nanominor: i128) -> Result<i64> {
        if self.num == 0 {
            return Ok(i64::MAX);
        }
        if nanominor <= 0 {
            return Ok(0);
        }
        let p = nanominor
            .checked_mul(i128::from(self.den))
            .ok_or(EverPayError::Arithmetic("instant overflow"))?;
        Ok(i64::try_from(p / self.num).unwrap_or(i64::MAX))
    }

    /// The amount accrued over `period_ns`, as a decimal string in major units with `places`
    /// decimals, rounded half-up — display only (fees per second and per hour, doc 08 §1).
    pub fn display_per(&self, period_ns: i64, places: u32) -> Result<String> {
        let nano = self
            .num
            .checked_mul(i128::from(period_ns))
            .ok_or(EverPayError::Arithmetic("display overflow"))?;
        // nanominor → major units scaled by 10^places: nano / den / 10⁹ / 10^exp × 10^places
        let exp = self.currency.exponent();
        let scale_up = 10_i128.pow(places);
        let divisor = i128::from(self.den)
            .checked_mul(NANO_PER_MINOR)
            .and_then(|d| d.checked_mul(10_i128.pow(exp)))
            .ok_or(EverPayError::Arithmetic("display overflow"))?;
        let scaled = nano
            .checked_mul(scale_up)
            .ok_or(EverPayError::Arithmetic("display overflow"))?;
        let rounded = (scaled * 2 + divisor) / (divisor * 2);
        Ok(format_scaled(rounded, places))
    }

    /// The wire shape echoed for this rate when no original spec was kept: per hour, exponent
    /// places, rounded half-up.
    pub fn spec_per_hour(&self) -> Result<RateSpec> {
        Ok(RateSpec {
            amount: self.display_per(3_600_000_000_000, self.currency.exponent().max(2))?,
            currency: self.currency,
            per: "hour".into(),
        })
    }

    /// `{ "num": "10", "den": "3" }` — the exact rational as strings.
    #[must_use]
    pub fn exact_json(&self) -> serde_json::Value {
        serde_json::json!({ "num": self.num.to_string(), "den": self.den.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(amount: &str, per: &str) -> RateSpec {
        RateSpec {
            amount: amount.into(),
            currency: Currency::Usd,
            per: per.into(),
        }
    }

    #[test]
    fn worked_example_is_ten_thirds() -> Result<()> {
        let r = Rate::parse(&usd("120.00", "hour"))?;
        assert_eq!((r.num(), r.den()), (10, 3));
        // 14 m 32 s = 872 s → 2,906,666,666,666 nanominor (spec 002 US1)
        assert_eq!(r.accrue(872_000_000_000)?, 2_906_666_666_666);
        Ok(())
    }

    #[test]
    fn refuses_month_extra_digits_and_bounds() {
        assert!(Rate::parse(&usd("120", "month")).is_err());
        // exponent + 7 = 9 places allowed for USD; 10 refused
        assert!(Rate::parse(&usd("0.000000001", "second")).is_ok());
        assert!(Rate::parse(&usd("0.0000000001", "second")).is_err());
        assert!(Rate::parse(&usd("10000", "second")).is_ok());
        assert!(Rate::parse(&usd("100000", "second")).is_err());
        assert!(Rate::parse(&usd("1", "P8D")).is_err());
        assert!(Rate::parse(&usd("0", "hour")).is_err());
    }

    #[test]
    fn ten_years_at_the_bound_evaluates() -> Result<()> {
        let r = Rate::parse(&usd("10000", "second"))?;
        let ten_years: i64 = 316_000_000_000_000_000;
        assert!(r.accrue(ten_years).is_ok());
        Ok(())
    }

    #[test]
    fn fee_rates_and_display() -> Result<()> {
        let r = Rate::parse(&usd("120.00", "hour"))?;
        let fee = r.scale_ppm(5_000)?; // 0.5 %
        assert_eq!((fee.num(), fee.den()), (1, 60));
        assert_eq!(fee.display_per(1_000_000_000, 6)?, "0.000167");
        assert_eq!(fee.display_per(3_600_000_000_000, 2)?, "0.60");
        let app = Rate::parse(&usd("12.00", "hour"))?;
        assert_eq!(r.ppm_of(&app)?, 100_000);
        assert_eq!(app.display_per(1_000_000_000, 6)?, "0.003333");
        Ok(())
    }

    #[test]
    fn cap_instant_rounds_up() -> Result<()> {
        let r = Rate::parse(&usd("120.00", "hour"))?;
        // $1.00 = 10^11 nanominor at 10/3 → 3·10^10 ns exactly
        assert_eq!(r.ns_to_accrue(100_000_000_000)?, 30_000_000_000);
        // one nanominor needs ceil(3/10) = 1 ns
        assert_eq!(r.ns_to_accrue(1)?, 1);
        Ok(())
    }

    proptest::proptest! {
        #[test]
        fn parse_round_trips_through_display(cents in 1_i64..10_000_000, ) {
            let amount = format_scaled(i128::from(cents), 2);
            let r = Rate::parse(&usd(&amount, "hour")).map_err(|e| proptest::test_runner::TestCaseError::fail(e.to_string()))?;
            let back = r.display_per(3_600_000_000_000, 2).map_err(|e| proptest::test_runner::TestCaseError::fail(e.to_string()))?;
            proptest::prop_assert_eq!(back, amount);
        }
    }
}
