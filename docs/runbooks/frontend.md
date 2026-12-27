# Runbook — the frontend (dashboard, admin, widgets)

*What exists in `packages/` and `apps/`, how to run it, and the behaviour the code settles. The API
surface it uses is `specs/004-api-and-developer-surface/contracts/mvp-surface.md`.*

## 1. What is where

| Path | Package | What |
|---|---|---|
| `packages/api-client` | `@ever-pay/api-client` | Typed `fetch` client for every MVP route (`src/client.ts`), hand-written types (`src/types.ts`, shaped for regeneration from `contracts/openapi/ever-pay.v1.json`), RFC 9457 `EverPayError`, a fresh `Idempotency-Key` on every POST, cookie credentials, cursor pagination (`paginate`, `listAll`, `Pager`), exact decimal ↔ minor and RFC 3339-nanosecond helpers, the notes catalogue fallback (`src/notes.ts`), and the dev mock (`@ever-pay/api-client/mock`). |
| `packages/live` | `@ever-pay/live` | The ticker of doc 04 §9 in `bigint` (`earnedNano`, `displayMinor`), a fetch-based SSE client (`SseConnection`: backoff with jitter, `retry:` floor, `Last-Event-ID`), the per-page `LiveHub` (topics, newest sync per flow, `event`/`resync`), the payee total (`EarnedTotal`), and Solid bindings (`@ever-pay/live/solid`: pause, reduced-motion stepping, freeze when the stream is down). |
| `packages/kit` | `@ever-pay/kit` | Tokens (dark by default, `.light` on `<html>` for light), the no-flash `theme-init.js`, Kobalte-based components, money/rate/fee/instant formatters (fees only per second and per hour), the product's sentences (`copy.ts`), the earned ticker with its page-wide pause control. |
| `packages/widgets` | `@ever-pay/widgets` | `<ever-pay-ticker>`, `<ever-pay-connect>`, `<ever-pay-save-method>`, `<ever-pay-charges>`, `<ever-pay-statement>` (solid-element, Shadow DOM). Each is its own bundle in `dist/`; `all.js` registers every one. |
| `apps/dashboard` | `@ever-pay/dashboard` | The Vite SPA the Rust binary serves at `/` (`dist/`). |
| `apps/admin` | `@ever-pay/admin` | The staff SPA the admin listener serves (`dist/`). |

## 2. Commands (Windows Git Bash, macOS, Linux)

```bash
pnpm install
pnpm build            # turbo: every package's build (typecheck; widgets bundle + byte budget; apps vite build)
pnpm test             # turbo: vitest everywhere (1 000 shared ticker vectors included)
pnpm lint             # biome check .
pnpm -r build && pnpm -r test   # the same without turbo

pnpm dev              # dashboard on :5180, proxying /v1 /auth /hooks /admin /p/portal?token=… to :8790
pnpm dev:mock         # dashboard on :5180 with NO backend: the in-browser mock, a $120/h flow ticking
pnpm --filter @ever-pay/admin dev        # staff console on :5181, proxying /admin to :8791
pnpm --filter @ever-pay/admin dev:mock   # staff console on the mock
pnpm e2e              # Playwright smoke; skipped unless PAY_E2E_URL is set
```

- `PAY_API_URL` / `PAY_ADMIN_URL` override the proxy targets (defaults `http://localhost:8790`,
  `http://localhost:8791`, the server's `--bind` / `--admin-bind`).
- The ticker widget's budget (12 KB gzipped, spec 006 US5) is enforced by
  `packages/widgets/scripts/budget.mjs` at build time (gzip level 9).
- **Biome in a worktree under `.claude/`:** `biome.json` ignores `**/.claude`, so `biome check .`
  there checks nothing. Run `npx biome check apps packages` in such a worktree; the root `pnpm lint` is right in a normal checkout.
- Playwright browsers are not installed by `pnpm install`: `pnpm --filter @ever-pay/dashboard exec
  playwright install chromium`, then `PAY_E2E_URL=http://localhost:8790 pnpm e2e` against a server
  with `EVER_PAY_DEV_LOGIN=1` on the fake rail.

## 3. Serving

- The Rust binary serves `apps/dashboard/dist` same-origin at `/` (SPA fallback to `index.html`)
  and `apps/admin/dist` on the admin listener. Both read `/theme-init.js` (emitted into `dist/`),
  so the CSP needs no inline script.
- CSP for the hosted save-method page on the Stripe rail: `script-src https://js.stripe.com`,
  `frame-src https://js.stripe.com https://hooks.stripe.com`, `connect-src https://api.stripe.com`.
- `/p/portal?token=…` is the server's (it sets the read-only party session); it should then send
  the browser to `/p/portal`, which is the SPA's page. When the SPA is served with the credential
  still in the address, the page exchanges it itself (`GET /p/portal?token=`) and removes it.
- `/p/authenticated` (the Stripe rail's 3D Secure return) and a redirect back to
  `/p/save-method/{cs}` carry the intent's client secret in the query: both pages read only what
  they need (`redirect_status`, `setup_intent`) and replace their back/forward history entry with
  one without the query. The browser's own record of visited pages still has the full URL; nothing
  on the page can remove that.
- The dev mock never reaches a production bundle: it is imported behind
  `import.meta.env.MODE === "mock"` (checked: no mock data in `dist/`).

## 4. Rules the code holds (and the tests that hold them)

| Rule | Where | Test |
|---|---|---|
| Ticker = doc 04 §9 exactly: `bigint`, clamp at `stops_at`, round down, nothing ticks unless `accruing` | `packages/live/src/ticker.ts` | `packages/live/test/ticker.test.ts` runs `contracts/vectors/ticker.json` (1 000) + 77 own edge cases |
| Fees never a percentage; always per second and per hour; rail cost its own line with who pays | `packages/kit/src/format.ts`, `FeeText` | `packages/kit/test/format.test.ts` (six locales), `apps/dashboard/test/copy.test.ts` (source scan) |
| No banned words (docs/01 §5) where people read | all UI strings | `apps/dashboard/test/copy.test.ts` (scans dashboard, admin, kit, widgets) |
| *earned* ticks; *charged so far* and *in your Stripe balance* step, the latter labelled as Stripe's with its as-of | `PayeeHome.tsx` | `apps/dashboard/test/pages.test.tsx` |
| Payer view leads with the next charge; the per-second counter only on request | `PayerHome.tsx` | `pages.test.tsx` |
| Pause control on every ticker (WCAG 2.2.2); reduced motion steps per minute; per-frame number `aria-hidden`; polite atomic announcements, off while paused | `packages/kit/src/ticker.tsx`, `packages/widgets/src/ticker.tsx` | `packages/kit/test/components.test.tsx`, `packages/widgets/test/widgets.test.tsx`, `packages/live/test/solid.test.ts` |
| Money actions are HTTPS POSTs with an idempotency key kept across a network retry, never over the stream | `apps/dashboard/src/lib/actions.ts`, `packages/api-client/src/http.ts` | `packages/api-client/test/client.test.ts` |
| Every page works with the stream down: "as of …", polling once a minute, tickers freeze one sync interval after the last sync | `apps/dashboard/src/lib/live.ts` | `packages/live/test/sse.test.ts`, `solid.test.ts` |
| No celebration, streaks or money nudges; toasts confirm only what the person did | kit `toast.tsx` | review |

## 5. Behaviour the code settles

- **Widget authentication** (`packages/widgets/src/common.ts`): `publishable-key` → `Authorization:
  Bearer pk_…`; `client-secret` → the `Ever-Pay-Client-Secret` header; `portal-link` (the portal URL,
  opened once to set the party session, then cookie requests; needs third-party cookies across
  sites); or nothing (the page's own session).
- **Ticker with the stream down**: it ticks for one sync interval (60 s) past the last sync, then
  freezes and the page says "as of …"; REST polling once a minute brings it back. It never ticks past
  `stops_at` (`apps/dashboard/src/lib/live.ts`, the widget ticker).
- **The payee's ticking total** (`packages/live/src/total.ts`): `EarnedTotal` is the floored `earned`
  plus each running flow's exact accrual after its own `server_now`. It lags the engine by under a
  cent and never leads. A sync for a flow the snapshot did not include re-reads the balance.
- **Period totals** ("charged today / this week") are computed in the browser from the payee's
  succeeded charges in the viewer's time zone (`PayeeHome.tsx`).
- **Statements** (hours by flow and rate, CSV) are derived from the party's charges: each succeeded
  capture or charge's block is time worked, refunds subtract, and the rate is the flow's current one
  (`packages/widgets/src/statement-data.ts`).
- **Test clocks**: the dashboard tries `GET /v1/test_clocks`, then falls back to the clocks created in
  this browser (localStorage). "What fired" uses `last_advance.events` when the server sends it, else
  `GET /v1/events?test_clock=…`, else the events since the advance began (`TestClocks.tsx`).
- **Portal sessions are read-only** (`Need::Read`): connect, change method and pause are hidden there,
  and the other party is shown as "your client" or "the payee" (`Portal.tsx`).
- **Admin sign-in**: a cookie for `pay-app.ever.co` does not reach `pay-admin.ever.co`. The console
  works with a staff session on the same host (in development, cookies ignore ports) or with the
  deployment's admin key (`Authorization: Bearer`, kept in the tab's session storage)
  (`apps/admin/src/App.tsx`).
- **Fees are printed as the server sends them**, never re-rounded up (`packages/kit/src/format.ts`).
  If the server refuses a quote, the pipe editor says the fee appears for a sample rate and shows none.
- **Restricted-key scopes** the create dialog offers: `flows:read/write`, `payees:read/write`,
  `payers:read/write`, `charges:read`, `events:read`, `webhooks:write` (`ApiKeys.tsx`).
- **The dashboard is a Vite SPA** served by the Rust binary: pages are code-split and there is no
  server-side rendering. The shell has two zones (navigation, canvas); the embedded assistant is not
  built yet (`apps/dashboard/src/Shell.tsx`).
- **Theme**: dark by default, light by explicit choice; a stored `system` choice follows the OS.
  Widgets follow the host's `prefers-color-scheme` unless `theme="dark|light"`.
