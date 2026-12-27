---
title: CLI
description: pay — login, listen with signed local forwarding, trigger scenarios, fixtures with references, test clocks, pipes and docs.
---

# CLI

`pay` is the developer command line over the REST API (`cargo run -p ever-pay-cli -- …`). It is
installed as `pay` and `ever-pay`; the first name, `ever-pay-cli`, still works.
The operator commands — `migrate`, `verify-ledger`, `openapi`, `dev-key`, `pipes list|notes` from
the built-in catalogue — are in the server binary, `ever-pay-server`.

Every command takes `--api` (else `EVER_PAY_URL`, else the saved login, else
`http://localhost:8790`) and `--key` (else `EVER_PAY_KEY`, else the saved login). Use test keys.
Plain `http://` is refused except for `localhost`, `127.0.0.1` and `[::1]`. A saved key is sent
only to the origin it was saved for; for another one, log in again with that `--api`.

| Command | Does |
|---|---|
| `login [--api URL]` | asks for the key (or reads it from stdin: `pay login < key.txt`), checks it (`GET /auth/me`) and saves it with its origin to `~/.config/ever-pay/config.json` (or `EVER_PAY_CONFIG`), readable by you only. `--key` still works but warns: it stays in your shell's history |
| `logout` | forgets the saved key |
| `listen [--topics account] [--forward-to URL] [--secret whsec_…] [--syncs] [--json]` | tails the [live stream](./live.md); with `--forward-to`, POSTs each event to your local endpoint signed exactly like a [webhook](./webhooks.md) delivery (a secret is made up and printed when you pass none) |
| `trigger flow.happy [--seconds 2]` | a connected payee, a payer with a good card, a flow that runs and closes; prints its events |
| `trigger charge.declined` | the same with a declined card: the flow pauses `charge_failed` |
| `trigger flow.cap` | a capped flow on a fresh test clock, advanced past its cap |
| `fixtures file.json [--allow-env VAR]…` | runs requests in order with `${name:path}` references (below) |
| `clock create [--frozen-time T] [--name N]` · `clock advance tc_… --to T` · `clock get tc_…` | [test clocks](./test-clocks.md) |
| `pipes list` · `pipes notes pipe_…` | the account's pipes; one note per setting |
| `docs [topic]` | where the docs are (this site), per topic |

`trigger` completes the hosted pages itself and therefore runs on the fake rail only.

## Fixtures

```json
{ "_meta": { "template_version": 0 },
  "fixtures": [
    { "name": "payee", "path": "/v1/payees", "params": { "name": "Alice" } },
    { "name": "connect", "path": "/v1/payees/${payee:id}/connect/sessions", "params": {} },
    { "name": "connected", "path": "/v1/sessions/${connect:id}/complete", "params": {} },
    { "name": "read", "method": "get", "path": "/v1/payees/${payee:id}" } ] }
```

`method` defaults to `post`; `params` is the body (or the query of a `get`). `${name:path}` reads a
dot path from an earlier response (`${flow:fees.ever.per_hour}`, `${list:data.0.id}`); a string that
is exactly one reference becomes the value itself. Each request gets an idempotency key of its own.

A fixture file is not trusted. `${.env:VAR}` reads only variables named `EVER_PAY_FIXTURE_…` and
the ones you name with `--allow-env VAR`, never your key or the rest of the environment. Every
`path`, once its references are filled in, must be an API path under `/v1/` (no `..`), and the
request never leaves the API's origin.

## Listening locally

```text
$ pay listen --forward-to http://127.0.0.1:4242/webhooks
Forwarding events to http://127.0.0.1:4242/webhooks, signed with whsec_…
Ready. Listening to account (Ctrl-C to stop).
2026-11-06T07:03:58.716101000Z  flow.opened                  flow_01M6QTQQ…  evt_01M6QTQQ…
  -> 200 POST http://127.0.0.1:4242/webhooks
2026-11-06T07:03:59.392082000Z  charge.authorized            chg_01M6QTQR…  evt_01M6QTQR…
  -> 200 POST http://127.0.0.1:4242/webhooks
```

The forwarded body is the event as `GET /v1/events/{id}` returns it. The stream reconnects with
`Last-Event-ID` after a drop.
