---
title: Self-hosting
description: Run Ever Pay yourself on the fake rail — Postgres in Docker, the one binary, the settings that matter, and what running it makes you.
---

# Self-hosting

Ever Pay is one Rust binary, `ever-pay-server`, and Postgres. On the fake rail it needs no provider
account and moves no real money.

## Run it

`docker-compose.yml` at the repository root has `postgres` and, under the `app` profile, `server`,
built from `deploy/docker/Dockerfile`:

```bash
docker compose --profile app up                   # Postgres and the server on the fake rail
```

Or run Postgres in Docker and the server with Cargo:

```bash
docker compose up -d postgres                     # Postgres 17 on 127.0.0.1:55490

export DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55490/ever_pay
export EVER_PAY_SECRET_KEY=change-me-to-40-random-characters-0000000    # seals stored secrets
export EVER_PAY_PUBLIC_URL=http://localhost:8790
export EVER_PAY_DEV_LOGIN=1                       # dashboard sign-in by email only (local only)

cargo run -p ever-pay-server -- serve --migrate          # API and live stream on :8790, admin on :8791
cargo run -p ever-pay-server -- dev-key --name me        # a sk_test_ key, printed once
```

Add the MCP server with `cargo run -p ever-pay-mcp -- --api http://localhost:8790 --bind 127.0.0.1:8792`.

## The binary

| Command | Does |
|---|---|
| `ever-pay-server serve [--roles api,worker,webhooks,live] [--bind] [--admin-bind] [--migrate]` | the server; roles can be split across processes |
| `ever-pay-server migrate` | the database migrations |
| `ever-pay-server verify-ledger` | walks every ledger shard (sequence, hash links, zero-sum, running totals); exits 1 on any finding |
| `ever-pay-server openapi [--out file]` | the OpenAPI document |
| `ever-pay-server dev-key [--name]` | a development account and a test secret key |
| `ever-pay-server pipes list` · `ever-pay-server pipes notes` | the registered funding shapes and their notes |
| `ever-pay-server plugins` | the plugins this build activates |

The server binary was called `ever-pay` before; that name now belongs to the [CLI](./cli.md). Inside the
server image `ever-pay` still starts the server.

## Settings

| Variable | Default | What it does |
|---|---|---|
| `DATABASE_URL` | — | Postgres |
| `EVER_PAY_SECRET_KEY` | — | seals webhook secrets and provider credentials at rest |
| `EVER_PAY_PUBLIC_URL` | — | the public origin (links in hosted pages and approvals) |
| `EVER_PAY_RAIL_DEFAULT` | `fake` | the rail of test mode |
| `EVER_PAY_STRIPE_SECRET_KEY` | unset | turns the Stripe rail on |
| `EVER_PAY_OPERATOR_ENTITY` | unset | your legal name; required as soon as a real rail is on |
| `EVER_PAY_HOLDING` | `party` | who holds money; anything else is licence-shaped and prints the holder at boot |
| `EVER_PAY_DEV_LOGIN` | off | dashboard sign-in by email, for local use only |
| `EVER_PAY_EVER_ID_ISSUER`, `…_CLIENT_ID`, `…_CLIENT_SECRET` | unset | Ever ID (OpenID Connect, ZITADEL) sign-in; register `<public URL>/auth/callback/ever-id` on the client |
| `EVER_PAY_RAUTHY_ISSUER`, `…_CLIENT_ID`, `…_CLIENT_SECRET` | unset | Rauthy (OpenID Connect) sign-in; register `<public URL>/auth/callback/rauthy` on the client |
| `EVER_PAY_SIGN_IN_PROVIDERS` | every configured provider, Ever ID first | which sign-in buttons to offer, in order: `ever_id`, `rauthy` or both, comma-separated. An unknown name or a listed provider without its three settings stops the server at start-up |
| `EVER_PAY_TERMS_URL`, `EVER_PAY_PRIVACY_URL` | unset | the URLs of your own Terms and Privacy Policy; the sign-in page then tells people they agree to them, with a link to each. Without a URL the page does not mention that document |
| `EVER_PAY_ADMIN_TOKEN` | unset | a bearer of 32+ characters for the admin listener |
| `EVER_PAY_ROLES` | `api,worker,webhooks,live` | the roles this process runs |

Every licence-shaped behaviour is a flag, off by default; see [Pipes](./pipes.md#deployment-flags).

## What running it makes you

**You are the platform of record** with your provider: their terms, their approvals and every
obligation of the pipes you turn on are yours. The software ships with the lightest configuration as
its default (`stripe_direct`, holding level `party`, every flag off). Read
[Compliance for integrators](./compliance.md) before you turn on a real rail.
