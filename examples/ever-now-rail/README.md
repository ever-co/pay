# ever-now-rail

Spec 008 FR-081: the contract Ever Now's `payments-ever-pay` plugin relies on, as tests that drive
the same calls it makes (`src/rail.ts`):

- connect the seller's own account; save the buyer's card once;
- a sold slot becomes a scheduled flow (rate, `cap`, `ends_at` = slot end, clock time) with Ever
  Now's seller fee as `fees.application` and its buyer fee as `fees.surcharge` — both **rates**;
- on a test clock the slot starts, half of it passes, the seller ends it: one capture for the time
  worked plus the surcharge, the checkpoint books both fee legs, and the capture is refunded;
- a slot cancelled before it starts closes at zero; a disconnected seller cannot be sold to;
- the seller's payouts are their own at the provider.

```sh
EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_… pnpm --filter @ever-pay/example-ever-now-rail test
```

Against Stripe TEST the hosted pages need a person; set the same variables to a server whose test
rail is Stripe and complete the two links the first tests print.
