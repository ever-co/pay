# deploy/

| Path | What |
|---|---|
| `docker/Dockerfile` | The one image: the `ever-pay-server` binary plus the built dashboard, admin and docs (`ghcr.io/ever-co/ever-pay-server:{dev,stage,prod}` + `:sha-*`, built by `.github/workflows/k8s-build.yml`) |
| `ever-one/app.json` | **Ever Pay as an Ever One App**: the app manifest, in Ever One's container-app format |
| `../docker-compose.yml` | `docker compose up` = Postgres 17 + the server on the sandbox rail (`--profile app`) |

## Deploying through Ever One

Ever One renders the manifest into the GitOps repository's layout; ArgoCD deploys it:

```bash
ever-one apps validate deploy/ever-one/app.json
ever-one apps render deploy/ever-one/app.json --env all --out <GitOps repository checkout>
```

The render writes `apps/ever-pay-{dev,stage,prod}/`, `argocd/applications/ever-pay-*.json` and
`apps/databases/database-ever-pay-*.json`; each environment's `README.md` lists the steps left to do by hand
(the `ghcr-pull` secret, the Postgres role, the OpenBao keys the manifest names, the Rauthy client redirect
URIs, DNS). The manifest's `identity` block describes the Rauthy client only; an Ever ID client
is registered by hand (see [Sign-in providers](#sign-in-providers)). Every host is public: there is no Basic-Auth gate. ArgoCD syncs the
GitOps repository automatically, so pushing the rendered files is the live change.

The dashboard answers on two hosts per environment, and a route has one host, so each is a route of its own:

| Routes | Host | Use |
|---|---|---|
| `web`, `live` | `pay[-dev\|-stage].ever.co` | The address in `EVER_PAY_PUBLIC_URL`: links and sign-in callbacks use it |
| `web-app`, `live-app` | `pay-app[-dev\|-stage].ever.co` | The app's next address; `EVER_PAY_PUBLIC_URL` moves here later |

Where one Ingress still carries both hosts, push the first render in two commits. `ingress-nginx` refuses a host that
another Ingress holds, so first push the changed `ing-web.json` and `ing-live.json`, wait for the sync, then push the
rest. `pay-app` does not answer in between; `pay.ever.co` is not affected.

## Environment variables (`ever-pay-server serve`)

| Variable | Default | Meaning |
|---|---|---|
| `DATABASE_URL` | — (required) | Postgres |
| `EVER_PAY_SECRET_KEY` | — (required, ≥ 32 chars) | seals webhook signing secrets and sign-in state |
| `EVER_PAY_PUBLIC_URL` | `http://localhost:8790` | where the dashboard, hosted pages and `/v1` are served |
| `EVER_PAY_BIND` / `EVER_PAY_ADMIN_BIND` | `0.0.0.0:8790` / `0.0.0.0:8791` | public and admin listeners |
| `EVER_PAY_ROLES` | `api,worker,webhooks,live` | which roles this process runs |
| `EVER_PAY_MIGRATE` | off | run migrations at boot |
| `EVER_PAY_RAIL_DEFAULT` | `fake` | the rail test-mode accounts use (`fake` or `stripe`) |
| `EVER_PAY_RAIL_LIVE` | `stripe` | the rail live-mode accounts use |
| `EVER_PAY_OPERATOR_ENTITY` | — | the platform of record; a real rail refuses to boot without it |
| `EVER_PAY_HOLDING` | `party` | holding level (`platform`/`own` are licence-shaped) |
| `EVER_PAY_<FLAG>` | off | `BALANCE_PIPES`, `EVER_TRIGGERED_PAYOUTS`, `PREPAY_TO_EVER`, … (doc 11 §1.1) — each prints its holder at boot |
| `EVER_PAY_STRIPE_SECRET_KEY`, `_PUBLISHABLE_KEY`, `_CONNECT_CLIENT_ID`, `_WEBHOOK_SECRET`, `_CONNECT_WEBHOOK_SECRET` | — | the Stripe rail (live keys also need `EVER_PAY_STRIPE_LIVE_MODE_ACK=1`) |
| `EVER_PAY_POLAR_ACCESS_TOKEN`, `EVER_PAY_POLAR_SANDBOX`, `EVER_PAY_POLAR_WEBHOOK_SECRET` | — | the Polar rail (the `polar_usage` pipe) |
| `EVER_PAY_EVER_ID_ISSUER`, `_CLIENT_ID`, `_CLIENT_SECRET` | — | Ever ID sign-in (ZITADEL at `auth.ever.co`); the secret goes in OpenBao, the other two are plain settings |
| `EVER_PAY_RAUTHY_ISSUER`, `_CLIENT_ID`, `_CLIENT_SECRET` | — | Rauthy sign-in, the second OSS provider (off on Ever's hosted service; its default issuer is Ever ID's) |
| `EVER_PAY_SIGN_IN_PROVIDERS` | every configured provider, Ever ID first | the sign-in switch: `ever_id`, `rauthy` or both, comma-separated, in button order |
| `EVER_PAY_TERMS_URL`, `EVER_PAY_PRIVACY_URL` | — | the operator's own Terms and Privacy Policy, linked on the dashboard's sign-in page; what is not set is not mentioned there |
| `EVER_PAY_DEV_LOGIN` | off | sign in with an e-mail only (local and dev) |
| `EVER_PAY_ADMIN_EMAILS`, `EVER_PAY_ADMIN_TOKEN` | — | who may use the admin listener |
| `EVER_PAY_ZERO_FEE_ACCOUNTS` | — | account names whose flows carry no Ever fee (Ever's own products) |
| `EVER_PAY_DASHBOARD_DIR`, `EVER_PAY_ADMIN_DIR`, `EVER_PAY_DOCS_DIR` | — | built web apps to serve |
| `EVER_PAY_FAKE_INBOUND` | off | accept unsigned sandbox-rail notifications on `/hooks/fake` (local test harnesses only; simulations use `/v1/test_helpers`) |
| `EVER_PAY_WEBHOOK_ALLOW_PRIVATE` | off | deliver webhooks to private, loopback and link-local addresses (local development only) |
| `EVER_PAY_WEBHOOK_ALLOW_HOSTS` | — | exact internal host names a webhook may reach although they are private (a sibling app's in-cluster service, e.g. Ever Now's) |
| `EVER_PAY_MCP_API_BASE` | `http://127.0.0.1:<public port>` | where the MCP server at `/mcp` calls the REST API with the caller's key |

## Sign-in providers

The dashboard signs people in through OpenID Connect (authorization code + PKCE S256, scopes
`openid email profile`, `client_secret_basic`, a verified e-mail required). Two providers exist; each is
configured by its three settings and offered when the switch allows it:

| Provider | `id` | Settings | Starts at | Callback to register on the client |
|---|---|---|---|---|
| Ever ID (ZITADEL) | `ever_id` | `EVER_PAY_EVER_ID_ISSUER` (`https://auth-stage.ever.co` for dev and stage, `https://auth.ever.co` for prod), `_CLIENT_ID`, `_CLIENT_SECRET` | `/auth/login/ever-id` | `<EVER_PAY_PUBLIC_URL>/auth/callback/ever-id` |
| Rauthy | `rauthy` | `EVER_PAY_RAUTHY_ISSUER` (default in the manifest: Ever ID's, `https://auth-stage.ever.co` for dev and stage, `https://auth.ever.co` for prod; any Rauthy instance's `https://<host>/auth/v1`), `_CLIENT_ID` (`ever-pay[-dev\|-stage]`), `_CLIENT_SECRET` | `/auth/login/rauthy` | `<EVER_PAY_PUBLIC_URL>/auth/callback/rauthy` |

A provider counts as configured only with all three settings non-empty. `EVER_PAY_SIGN_IN_PROVIDERS` picks the
providers and their button order:

| `EVER_PAY_SIGN_IN_PROVIDERS` | Buttons |
|---|---|
| unset (or empty) | every configured provider, Ever ID first (with only Rauthy configured, Rauthy alone) |
| `ever_id` | Ever ID only (Rauthy's settings may stay; its login and callback answer "not configured") |
| `rauthy` | Rauthy only |
| `ever_id,rauthy` / `rauthy,ever_id` | both, in that order |

An unknown id, an id listed twice, or a listed provider without its three settings stops the server at start-up with
the variable named. `/auth/login` starts the first offered provider (Ever ID by default). The sealed sign-in state records its provider, and a callback for the other provider refuses
it. Sign-out is local (`POST /auth/logout`): no post-logout redirect URI is needed at either issuer.

Identities: a user is found by the verified e-mail the issuer returns. The first sign-in through a provider binds that
provider's subject (`ever_pay_user.oidc_subject` for Rauthy, `ever_id_subject` for Ever ID), so one person reached
through both providers is one user; another subject of the same provider for that e-mail, or a subject already bound
to another user, is refused. `GET /v1/meta` lists the offered buttons in `sign_in_providers` (`id`, `label`,
`login_url`) and keeps `sign_in` (the first offered provider, else `dev` or `none`) for older clients.

## Terms and Privacy Policy

People agree to the terms of whoever runs the deployment, so there is no default address. With `EVER_PAY_TERMS_URL` and
`EVER_PAY_PRIVACY_URL` set, `GET /v1/meta` carries them as `terms_url` and `privacy_url`, and the sign-in page says "By
continuing you agree to the Terms and acknowledge the Privacy Policy." with a link to each. With one set it names only
that one; with neither it says nothing (both are `null`). A value that is not an `http(s)` address stops the server at
start-up with the variable named.
