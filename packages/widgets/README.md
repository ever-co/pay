# @ever-pay/widgets

Ever Pay web components, built once in Solid and registered as custom elements (Shadow DOM), so
any page embeds them with a tag:

| Tag | What it shows |
|---|---|
| `<ever-pay-ticker flow="flow_…">` / `payee="pye_…"` | Earned, ticking and rounded down, with its state in words |
| `<ever-pay-connect payee="pye_…">` | Connecting a payee's own Stripe account |
| `<ever-pay-save-method payer="pyr_…">` | Saving a card or a US bank account |
| `<ever-pay-charges party="pye_…">` (or `pyr_…`) | A party's charges |
| `<ever-pay-statement party="pye_…" window="2026-10">` | Hours by flow and rate, with a CSV |

`import "@ever-pay/widgets"` registers all five; `dist/ticker.js` and the other files register one
each.

## How a widget signs in

Every widget takes the same attributes (`base-url`, `portal-link`, `publishable-key`,
`client-secret`) and uses one of three modes:

1. **The page's own Ever Pay session.** No attribute: requests carry the page's cookies. The
   dashboard and the portal embed the widgets this way. Works today.
2. **`portal-link`.** The URL `POST /v1/payees/{id}/portal_sessions` (or the payer's) returned,
   issued by your server. The widget opens it once to set the party's read-only session, then
   requests carry that session's cookie. Works today, read-only (portal sessions read; they do not
   act). On a page of another site it needs the browser to allow third-party cookies.
3. **`publishable-key` (+ `client-secret`).** Sent as `Authorization: Bearer pk_…` and
   `Ever-Pay-Client-Secret`, without cookies. **Not usable yet**: the server
   lets a publishable key read only hosted sessions and the live stream of named flows, so the
   widgets' REST reads (a flow, a payee's balance, charges) are refused, and the server does not
   read `Ever-Pay-Client-Secret` at all. The mode is kept for when the server supports it; until
   then use `portal-link` (docs/runbooks/frontend.md).

`publishable-key` must be a publishable key (`pk_…`). A page is public: anyone who opens it can
read its source, so a widget refuses a secret or restricted key (`sk_…`, `rk_…`), shows an error
and never sends it. If one was ever put in a page, revoke it.

Links the server hands back (a connect page, a Stripe dashboard) are opened only when they are
relative or `http(s)`.
