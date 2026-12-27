# Contract: the dated Stripe pricing fixture (005 FR-050)

**Path**: `crates/plugins/rail-stripe/fixtures/stripe-pricing-2026-10-31.json`. The date in the name is
the day the figures were read; a monthly manual check either keeps the file (adds a `rechecked[]`
date) or adds a new dated file and points `economics.rs` at it. **No test scrapes the pricing page.**
Figures are doc 06 §2, read 2026-10-31. The calculation uses the rail's published prices. They are
never shown as a percentage on a public surface — `/v1/meta` and `fees.rail[]` render them as amounts
per event.

```jsonc
{
  "provider": "stripe",
  "read_at": "2026-10-31",
  "rechecked": [],
  "sources": ["docs/06-rails-and-connectors.md §2.1"],
  "currency": "USD",
  "request_budget_per_second": { "live": 100, "test": 25 },
  "methods": {
    "card": {
      "fixed_fee_minor": 30, "proportional_bps": 290, "fee_cap_minor": null,
      "international_extra_bps": 150, "fx_extra_bps": 100,          // unused while USD only
      "min_amount_minor": 50, "min_draw_minor": 50, "max_amount_minor": null,
      "availability": { "delayed_seconds": 172800 },                // funds T+2
      "reversal": { "disputable_days": 120 }, "dispute_fee_minor": 1500,
      "authorization_horizon": "P4DT18H"                             // Visa MIT; the PaymentIntent's capture_before wins when shorter or longer
    },
    "us_bank_account": {
      "fixed_fee_minor": 0, "proportional_bps": 80, "fee_cap_minor": 500,
      "min_amount_minor": 50, "min_draw_minor": 50, "max_amount_minor": null,
      "availability": { "delayed_business_days": 4 },                // T+4 standard settlement
      "reversal": { "within_window_days": 60 }, "failure_fee_minor": 400,
      "authorization_horizon": null
    }
  },
  "payee_payouts_informational": "Standard accounts set and pay for their own payouts with Stripe; Ever creates none on stripe_direct"
}
```

Rules:
- `economics(method)` maps each block to `RailEconomics` (doc 06 §1); unknown keys fail the load.
- The block floor (≥ 1 h, longer at low rates from the $0.30 fixed fee — doc 06 §3) is the funding
  policy's computation over these numbers (spec 003), not a constant here.
- A unit test asserts the example of doc 08 §3.1: a $120.00 card capture costs **$3.78**
  (`$120.00 × 290 bps + $0.30 = $3.48 + $0.30`, exact — no rounding involved); the amount Stripe
  reports on the balance transaction is the truth in the ledger, and a difference opens a
  reconciliation case (doc 05 §9).
