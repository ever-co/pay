# contractor-timer

What a desktop timer does: open a flow with a heartbeat time source when the timer starts, send a
heartbeat while it runs (a flow whose heartbeats stop pauses by itself), tick the earnings locally
from the live stream, and close the flow when the timer stops.

```sh
EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_… \
  node src/timer.ts --minutes 1 --rate 90.00 [--payer pyr_… --payee pye_…]

pnpm --filter @ever-pay/example-contractor-timer test   # end to end; skipped without the variables
```
