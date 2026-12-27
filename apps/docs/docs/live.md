---
title: Live stream and ticker
description: GET /v1/live as Server-Sent Events (ready, sync, event, resync) and the exact BigInt ticker that counts the money locally.
---

# Live stream and ticker

## The stream

```bash
curl -N "$EVER_PAY_URL/v1/live?topics=flow:flow_01JBZ…,payee:pye_01JBY…" \
  -H "Authorization: Bearer $EVER_PAY_KEY" -H "Accept: text/event-stream"
```

Topics are `flow:flow_…`, `payee:pye_…`, `payer:pyr_…` and `account` (everything of the account;
the default). A browser widget uses a publishable key, and a payee's or payer's own portal session
sees only its own party. Frames:

| Event | Data |
|---|---|
| `ready` | `{"topics":[…]}` — subscribed |
| `sync` | the **sync** of one flow (below): sent once per flow on connect, then on every change |
| `event` | the public projection of an event: `id`, `object`, `type`, `created`, `livemode`, `related_object` — never personal data |
| `resync` | this subscriber fell behind and frames were dropped: re-read what you show |

Frames carry `id:`; reconnect with `Last-Event-ID`. A comment every 15 seconds keeps proxies open.
**No money action is ever accepted over the stream**, and nothing depends on it: a client that loses
the stream still shows correct numbers, as of the last sync.

## The sync

```json
{ "flow": "flow_01JBZ…", "settled": "29.06", "residue_nano": "666666666",
  "rate": { "num": "10", "den": "3" }, "currency": "USD", "state": "accruing",
  "settled_through": "2026-10-31T14:00:00.000000000Z",
  "stops_at": "2026-10-31T15:48:09.000000000Z", "server_now": "2026-10-31T14:00:00.000000000Z" }
```

`settled` and `residue_nano` are everything booked through `settled_through` (the last checkpoint);
`rate` is nanominor per nanosecond; `stops_at` is the earliest instant the flow can stop accruing if
nothing else happens (the end of the authorized block, the cap, `ends_at`, the heartbeat lease).

## The ticker

```
earned_nano = settled × 10⁹ + residue_nano + floor(num × max(0, min(now + skew, stops_at) − settled_through) / den)
displayed   = floor(earned_nano / 10⁹) minor units
```

- **Exact**: BigInt in TypeScript, `i128` in Rust — the engine's own formula, tested against the
  same 1,000 shared vectors (`contracts/vectors/ticker.json`).
- **Rounded down**: never shows a cent that was not earned.
- **Clamped at `stops_at`**: a ticker whose stream is down never shows money past the authorized
  block or the cap.
- **Paused** (`state` other than `accruing`): shows `settled` + `residue` and does not move.

```ts
import EverPay, { earnedAmount } from "@ever-pay/sdk";

const pay = new EverPay(publishableKey);
const sub = pay.live.subscribe([`flow:${flowId}`], {
  onEvent: (e) => console.log(e.type),
  onResync: () => refresh(),
});
setInterval(() => {
  const nano = sub.earnedNano(flowId);                     // exact; skew-corrected from server_now
  const s = sub.syncs.get(flowId);
  if (s) label.textContent = earnedAmount(s, Date.now());  // "29.06", rounded down
}, 100);
```

`GET /v1/payees/{id}/balance` returns one sync per running flow in `live`, so a page can start
ticking before the stream connects. Format with `formatEarned(sync, now, locale)` (it builds the
string from integer minor units) and `font-variant-numeric: tabular-nums`; when the stream is down,
say *as of 14:32* rather than showing a stale number as current.
