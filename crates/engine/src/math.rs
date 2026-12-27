// SPDX-License-Identifier: Apache-2.0
//! `engine::math` — the algebra (doc 04 §3, doc 18). Pure functions, no I/O, no clock.
//!
//! Every quantity is an exact integer: accrual in `i128` nanominor, cents only at checkpoints with
//! the residue carried, fees as integer parts-per-million of the gross with the payee leg floored
//! and **Ever's fee leg the rounding plug** (the payee never loses a cent to rounding).

use serde::{Deserialize, Serialize};

use ever_pay_core::{EverPayError, NANO_PER_MINOR, Rate, Result};

/// A segment of a flow's history (doc 04 §2.5). Only accruing segments accrue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    /// Start, ns.
    pub from_ns: i64,
    /// End, ns; `None` while open.
    pub through_ns: Option<i64>,
    /// The rate in force.
    pub rate: Rate,
    /// Accruing or paused.
    pub accruing: bool,
}

/// `accrued(t) = Σ floor(num × (min(through, t) − from) / den)` over accruing segments.
pub fn accrue(segments: &[Seg], t_ns: i64) -> Result<i128> {
    let mut total: i128 = 0;
    for s in segments {
        if !s.accruing || s.from_ns >= t_ns {
            continue;
        }
        let end = s.through_ns.map_or(t_ns, |th| th.min(t_ns));
        let a = s.rate.accrue(end - s.from_ns)?;
        total = total
            .checked_add(a)
            .ok_or(EverPayError::Arithmetic("accrual overflow"))?;
    }
    Ok(total)
}

/// The result of a checkpoint (doc 04 §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    /// Cents this checkpoint books.
    pub post_minor: i64,
    /// New cumulative cents.
    pub settled_minor: i64,
    /// New residue, `0 ≤ residue < 10⁹`.
    pub residue: i64,
}

/// `post = floor(total / 10⁹) − settled`, `residue' = total − new × 10⁹`.
pub fn checkpoint(settled_minor: i64, total_nano: i128) -> Result<Checkpoint> {
    if total_nano < 0 {
        return Err(EverPayError::Arithmetic("negative accrual"));
    }
    let new_minor = total_nano / NANO_PER_MINOR;
    let residue = total_nano - new_minor * NANO_PER_MINOR;
    let new_minor =
        i64::try_from(new_minor).map_err(|_| EverPayError::Arithmetic("settled overflow"))?;
    let post = new_minor
        .checked_sub(settled_minor)
        .ok_or(EverPayError::Arithmetic("checkpoint"))?;
    if post < 0 {
        return Err(EverPayError::Arithmetic(
            "a checkpoint never moves backwards",
        ));
    }
    Ok(Checkpoint {
        post_minor: post,
        settled_minor: new_minor,
        residue: i64::try_from(residue).map_err(|_| EverPayError::Arithmetic("residue"))?,
    })
}

/// Residues carried between checkpoints for the fee legs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FeeResidues {
    /// The payee leg's residue, nanominor.
    pub payee: i64,
    /// The application fee leg's residue.
    pub app: i64,
    /// The payer surcharge leg's residue.
    pub surcharge: i64,
}

/// The legs of one checkpoint's gross.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeeLegs {
    /// What the payee earns.
    pub payee_minor: i64,
    /// The platform's application fee (from the gross).
    pub app_minor: i64,
    /// Ever's fee — the plug.
    pub ever_minor: i64,
    /// The payer surcharge on top of the gross (to the platform).
    pub surcharge_minor: i64,
    /// Residues to carry.
    pub residues: FeeResidues,
}

const PPM: i128 = 1_000_000;
/// gross_minor × 10⁹ × (x / 10⁶) = gross_minor × 10³ × x
const NANO_PER_PPM_MINOR: i128 = 1_000;

/// The one fee algorithm (doc 04 §3.4), in parts per million of the gross:
/// `payee = floor((gross × 10³ × (10⁶ − c − a) + r_payee) / 10⁹)`, `app = min(floor((gross × 10³ ×
/// a + r_app) / 10⁹), gross − payee)`, `ever = gross − payee − app` (the plug, ≥ 0), and the
/// payer-side surcharge on top: `floor((gross × 10³ × s + r_s) / 10⁹)`.
pub fn fee_split(
    gross_minor: i64,
    ever_ppm: u32,
    app_ppm: u32,
    surcharge_ppm: u32,
    r: FeeResidues,
) -> Result<FeeLegs> {
    let fee_ppm = i128::from(ever_ppm) + i128::from(app_ppm);
    if fee_ppm > PPM {
        return Err(EverPayError::invalid("fees", "fees cannot exceed the rate"));
    }
    if gross_minor < 0 {
        return Err(EverPayError::Arithmetic("negative gross"));
    }
    let g = i128::from(gross_minor);
    let payee_exact = g * NANO_PER_PPM_MINOR * (PPM - fee_ppm) + i128::from(r.payee);
    let payee = payee_exact / NANO_PER_MINOR;
    let payee_res = payee_exact - payee * NANO_PER_MINOR;
    let fees = g - payee;
    let app_exact = g * NANO_PER_PPM_MINOR * i128::from(app_ppm) + i128::from(r.app);
    // Ever's fee is the rounding plug; on a zero-fee flow (Ever's own products) the plug is the
    // application fee's, so Ever never books a cent it does not charge
    let (app, app_res) = if ever_ppm == 0 {
        (fees, 0)
    } else {
        let a = (app_exact / NANO_PER_MINOR).min(fees);
        (a, app_exact - a * NANO_PER_MINOR)
    };
    let ever = fees - app;
    let s_exact = g * NANO_PER_PPM_MINOR * i128::from(surcharge_ppm) + i128::from(r.surcharge);
    let surcharge = s_exact / NANO_PER_MINOR;
    let s_res = s_exact - surcharge * NANO_PER_MINOR;
    let to_i64 = |v: i128| i64::try_from(v).map_err(|_| EverPayError::Arithmetic("fee overflow"));
    Ok(FeeLegs {
        payee_minor: to_i64(payee)?,
        app_minor: to_i64(app)?,
        ever_minor: to_i64(ever)?,
        surcharge_minor: to_i64(surcharge)?,
        residues: FeeResidues {
            payee: to_i64(payee_res)?,
            app: to_i64(app_res)?,
            surcharge: to_i64(s_res)?,
        },
    })
}

/// The instant a cap is reached: `from + ceil((cap − accrued_before) × den / num)` — rounded **up** so
/// the cap is reached (doc 04 §7). `None` when the cap is already reached.
pub fn cap_instant(
    from_ns: i64,
    accrued_before_nano: i128,
    cap_nano: i128,
    rate: &Rate,
) -> Result<Option<i64>> {
    let left = cap_nano - accrued_before_nano;
    if left <= 0 {
        return Ok(None);
    }
    if rate.is_zero() {
        return Ok(None);
    }
    let ns = rate.ns_to_accrue(left)?;
    Ok(Some(
        from_ns
            .checked_add(ns)
            .ok_or(EverPayError::Arithmetic("cap instant"))?,
    ))
}

/// Balance pipes (doc 04 §6.2): the instant the payer's available runs out at a total outflow,
/// floored to the nanosecond.
pub fn exhaustion_instant(
    now_ns: i64,
    available_nano: i128,
    outflow: &Rate,
) -> Result<Option<i64>> {
    if outflow.is_zero() {
        return Ok(None);
    }
    let ns = outflow.ns_affordable(available_nano)?;
    Ok(now_ns.checked_add(ns))
}

/// Split `post` cents by integer shares; the remainder goes to the remaining member (doc 18 —
/// the split at the checkpoint is the ledger truth; derived member rates are display only).
pub fn pool_split(post_minor: i64, shares: &[u64], remaining_member: usize) -> Result<Vec<i64>> {
    if shares.is_empty() || remaining_member >= shares.len() {
        return Err(EverPayError::invalid(
            "pool",
            "a pool needs members and a remaining member among them",
        ));
    }
    let total: u128 = shares.iter().map(|s| u128::from(*s)).sum();
    if total == 0 {
        return Err(EverPayError::invalid("pool", "shares must be positive"));
    }
    let p = u128::try_from(post_minor).map_err(|_| EverPayError::Arithmetic("negative post"))?;
    let mut legs: Vec<i64> = Vec::with_capacity(shares.len());
    let mut sum: i64 = 0;
    for s in shares {
        let leg = i64::try_from(p * u128::from(*s) / total)
            .map_err(|_| EverPayError::Arithmetic("split"))?;
        sum += leg;
        legs.push(leg);
    }
    if let Some(r) = legs.get_mut(remaining_member) {
        *r += post_minor - sum;
    }
    Ok(legs)
}

/// The sync a client ticks from (doc 04 §9). Big integers are carried as strings on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncState {
    /// Cents booked through `settled_through`.
    pub settled_minor: i64,
    /// Nanominor residue through `settled_through`.
    pub residue_nano: i64,
    /// The open segment's rate (zero when not accruing).
    pub rate: Rate,
    /// Whether it ticks.
    pub accruing: bool,
    /// The last checkpoint's instant.
    pub settled_through_ns: i64,
    /// The first instant the engine will stop the flow if nothing else happens.
    pub stops_at_ns: Option<i64>,
}

/// The client's formula, run on the server (vectors, tests, the read model's `accrued`):
/// `earned = settled × 10⁹ + residue + floor(num × max(0, t − settled_through) / den)` with `t`
/// clamped at `stops_at`. The client rounds the result down to cents.
pub fn earned_at(sync: &SyncState, t_ns: i64) -> Result<i128> {
    let base = i128::from(sync.settled_minor) * NANO_PER_MINOR + i128::from(sync.residue_nano);
    if !sync.accruing {
        return Ok(base);
    }
    let t = sync.stops_at_ns.map_or(t_ns, |s| s.min(t_ns));
    let more = sync.rate.accrue((t - sync.settled_through_ns).max(0))?;
    Ok(base + more)
}

/// The earliest of the computed stop instants (`stops_at`).
#[must_use]
pub fn earliest(instants: &[Option<i64>]) -> Option<i64> {
    instants.iter().flatten().copied().min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_ever_fee_flow_never_books_a_ever_cent() {
        // Ever Now: no Ever fee, a 10% seller fee; every rounding cent goes to the application fee
        let mut r = FeeResidues::default();
        for gross in [1_i64, 3, 7, 99, 101, 12_345, 6_000] {
            let legs = fee_split(gross, 0, 100_000, 0, r).expect("split");
            assert_eq!(legs.ever_minor, 0, "gross {gross}");
            assert_eq!(legs.payee_minor + legs.app_minor, gross);
            r = legs.residues;
        }
    }
    use ever_pay_test_utils::{T0_NS, s, usd_rate};
    use proptest::prelude::*;

    fn seg(from: i64, through: Option<i64>, rate: Rate, accruing: bool) -> Seg {
        Seg {
            from_ns: from,
            through_ns: through,
            rate,
            accruing,
        }
    }

    #[test]
    fn worked_example_checkpoint_and_fees() -> Result<()> {
        let r = usd_rate("120.00", "hour")?;
        let segs = [seg(T0_NS, None, r, true)];
        let total = accrue(&segs, T0_NS + s(872))?;
        assert_eq!(total, 2_906_666_666_666);
        let c = checkpoint(0, total)?;
        assert_eq!((c.post_minor, c.residue), (2_906, 666_666_666));
        // 0.5 % Ever fee: payee $28.91, Ever $0.15
        let l = fee_split(c.post_minor, 5_000, 0, 0, FeeResidues::default())?;
        assert_eq!((l.payee_minor, l.ever_minor, l.app_minor), (2_891, 15, 0));
        // with a 1 % platform fee: $28.62 / $0.29 / $0.15
        let l = fee_split(c.post_minor, 5_000, 10_000, 0, FeeResidues::default())?;
        assert_eq!((l.payee_minor, l.app_minor, l.ever_minor), (2_862, 29, 15));
        Ok(())
    }

    #[test]
    fn pause_accrues_nothing_and_segments_sum() -> Result<()> {
        let r = usd_rate("120.00", "hour")?;
        let segs = [
            seg(0, Some(s(600)), r, true),
            seg(s(600), Some(s(1200)), r, false),
            seg(s(1200), None, r, true),
        ];
        assert_eq!(accrue(&segs, s(1800))?, r.accrue(s(1200))?);
        Ok(())
    }

    #[test]
    fn cap_reached_exactly() -> Result<()> {
        let r = usd_rate("120.00", "hour")?;
        let cap = 12_000 * NANO_PER_MINOR; // $120
        let t = cap_instant(T0_NS, 0, cap, &r)?.unwrap_or_default();
        assert_eq!(t - T0_NS, s(3_600));
        assert!(accrue(&[seg(T0_NS, None, r, true)], t)? >= cap);
        Ok(())
    }

    #[test]
    fn exhaustion_spec_002_us3() -> Result<()> {
        // $60/h + $120/h on $60.00 → 20 minutes; on $100.00 → 2,000 s
        let out = usd_rate("180.00", "hour")?;
        assert_eq!(
            exhaustion_instant(0, 6_000 * NANO_PER_MINOR, &out)?,
            Some(s(1_200))
        );
        assert_eq!(
            exhaustion_instant(0, 10_000 * NANO_PER_MINOR, &out)?,
            Some(s(2_000))
        );
        Ok(())
    }

    #[test]
    fn pool_split_spec_002_us8() -> Result<()> {
        // $12.75 split 2:1:1, two remainder cents on the remaining member
        assert_eq!(pool_split(1_275, &[2, 1, 1], 0)?, vec![639, 318, 318]);
        Ok(())
    }

    #[test]
    fn sync_worked_example_doc_04_s9() -> Result<()> {
        let r = usd_rate("120.00", "hour")?;
        let stops = s(6_489);
        let sync = SyncState {
            settled_minor: 2_906,
            residue_nano: 666_666_666,
            rate: r,
            accruing: true,
            settled_through_ns: 0,
            stops_at_ns: Some(stops),
        };
        assert_eq!(earned_at(&sync, 0)? / NANO_PER_MINOR, 2_906);
        assert_eq!(earned_at(&sync, s(60))? / NANO_PER_MINOR, 3_106);
        assert_eq!(earned_at(&sync, s(100_000))? / NANO_PER_MINOR, 24_536);
        Ok(())
    }

    fn arb_rate() -> impl Strategy<Value = Rate> {
        (
            1_i64..2_000_000,
            prop_oneof![Just("hour"), Just("minute"), Just("day"), Just("second")],
        )
            .prop_filter_map("rate", |(cents, per)| {
                usd_rate(
                    &ever_pay_core::money::format_scaled(i128::from(cents), 2),
                    per,
                )
                .ok()
            })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(10_000))]

        /// Law: checkpoints sum exactly — Σ posts + final residue = one exact evaluation (spec 002 US1.2).
        #[test]
        fn checkpoints_sum_exactly(rate in arb_rate(), cuts in proptest::collection::vec(0_i64..86_400_000_000_000, 1..12)) {
            let segs = [seg(0, None, rate, true)];
            let mut cuts = cuts;
            cuts.sort_unstable();
            let mut settled = 0_i64;
            let mut posted = 0_i64;
            let mut residue = 0_i64;
            for t in &cuts {
                let total = accrue(&segs, *t).map_err(|e| TestCaseError::fail(e.to_string()))?;
                let c = checkpoint(settled, total).map_err(|e| TestCaseError::fail(e.to_string()))?;
                prop_assert!(c.residue >= 0 && i128::from(c.residue) < NANO_PER_MINOR);
                prop_assert_eq!(i128::from(c.settled_minor) * NANO_PER_MINOR + i128::from(c.residue), total);
                posted += c.post_minor;
                settled = c.settled_minor;
                residue = c.residue;
            }
            let last = *cuts.last().unwrap_or(&0);
            let exact = accrue(&segs, last).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(i128::from(posted) * NANO_PER_MINOR + i128::from(residue), exact);
        }

        /// Law: fee legs sum to the gross, none negative, and the payee leg over a run is
        /// `floor(Σgross × (1 − φ))` (spec 002 US8.6).
        #[test]
        fn fee_legs_are_exact(grosses in proptest::collection::vec(0_i64..1_000_000, 1..40), c in 0_u32..10_000, a in 0_u32..200_000) {
            let mut r = FeeResidues::default();
            let mut payee_total: i128 = 0;
            let mut gross_total: i128 = 0;
            for g in &grosses {
                let l = fee_split(*g, c, a, 0, r).map_err(|e| TestCaseError::fail(e.to_string()))?;
                prop_assert!(l.payee_minor >= 0 && l.app_minor >= 0 && l.ever_minor >= 0);
                prop_assert_eq!(l.payee_minor + l.app_minor + l.ever_minor, *g);
                r = l.residues;
                payee_total += i128::from(l.payee_minor);
                gross_total += i128::from(*g);
            }
            let expect = gross_total * 1_000 * (1_000_000 - i128::from(c) - i128::from(a)) / NANO_PER_MINOR;
            prop_assert_eq!(payee_total, expect);
        }

        /// Law: split exactness — Σ legs = post (spec 002 US8.2).
        #[test]
        fn pool_split_is_exact(post in 0_i64..10_000_000, shares in proptest::collection::vec(1_u64..1_000, 1..8)) {
            let legs = pool_split(post, &shares, 0).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(legs.iter().sum::<i64>(), post);
            prop_assert!(legs.iter().all(|l| *l >= 0));
        }

        /// The ticker never exceeds the engine (spec 002 US7).
        #[test]
        fn ticker_never_exceeds_engine(rate in arb_rate(), mid in 0_i64..3_600_000_000_000, later in 0_i64..3_600_000_000_000, stop in 0_i64..7_200_000_000_000) {
            let segs = [seg(0, None, rate, true)];
            let total = accrue(&segs, mid).map_err(|e| TestCaseError::fail(e.to_string()))?;
            let c = checkpoint(0, total).map_err(|e| TestCaseError::fail(e.to_string()))?;
            let sync = SyncState { settled_minor: c.settled_minor, residue_nano: c.residue, rate, accruing: true, settled_through_ns: mid, stops_at_ns: Some(mid + stop) };
            let t = mid + later;
            let ticker = earned_at(&sync, t).map_err(|e| TestCaseError::fail(e.to_string()))?;
            let engine = accrue(&segs, t.min(mid + stop)).map_err(|e| TestCaseError::fail(e.to_string()))?;
            // splitting a segment at a checkpoint can only lose < 1 nanominor per split
            prop_assert!(ticker <= engine && engine - ticker <= 1);
        }
    }
}
