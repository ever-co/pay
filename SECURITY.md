# Security Policy

Thank you for helping keep Ever® Pay™ and its users safe. This page explains how to report a security vulnerability
and what happens after you do.

## Supported versions

Security fixes are made on the `develop` branch and ship with the next release. We support:

| Version                                               | Supported                        |
| ----------------------------------------------------- | -------------------------------- |
| The `develop` branch and the images built from it     | Yes                              |
| The latest release, once [releases][releases] are cut | Yes                              |
| Older releases                                        | No: please upgrade to the latest |

This covers everything in this repository: the server, `ever-pay-server` (API, worker, webhooks and live
roles), the `pay` command-line tool (`ever-pay-cli`), the MCP server, the dashboard, the admin and the hosted pages, the
SDKs and packages, and the Docker images we publish from it (`ghcr.io/ever-co/ever-pay-server`).

## Reporting a vulnerability

**Please do not report security vulnerabilities in public GitHub issues, discussions or pull requests.**

Report them privately, in one of these two ways:

1. **GitHub private vulnerability reporting (preferred):** open
   <https://github.com/ever-co/pay/security/advisories/new>. Only you and the maintainers can see the report, and we
   can discuss it, prepare the fix in a private fork and publish the advisory from the same place.
2. **Email:** <mailto:security@ever.co>.

Anything that touches the money path is treated as critical by default: accrual, checkpoints, the ledger, fundings,
reservations, settlements, payouts, refunds and disputes. So are authentication, API keys and their scopes, mandates,
capability escalation across the plugin boundary, webhook signing, and anything that could expose a payment
credential or a person's data.

Please include as much of the following as you can:

- the affected component (API route, server role, page, CLI command, SDK, Docker image) and version or commit;
- the type of issue (for example money created, lost or paid twice, a ledger entry that breaks the zero-sum or the hash
  chain, authentication bypass, missing authorization between accounts, a forged webhook, injection, XSS, SSRF, secret
  exposure);
- step-by-step instructions to reproduce it, with a proof of concept if you have one;
- the impact: what an attacker can do, and what access they need first (payer, payee, an API key with which scopes,
  staff);
- any configuration the issue depends on (the rail, the holding level, the flags, `EVER_PAY_*` environment
  variables).

Please test only against your own installation, on the sandbox rail or a payment provider's test mode (for example the
self-host setup in [`examples/self-host`](examples/self-host/README.md)). Do not test against Ever's hosted service
(`pay-app.ever.co`, `pay-admin.ever.co`), real money or other people's data, and do not run denial-of-service or spam
tests against our services.

## What happens next

- We aim to acknowledge your report promptly, and we keep you updated while we investigate and fix it.
- We fix confirmed issues on `develop`, release the fix, and publish a GitHub Security Advisory (with a CVE when one
  applies) once a fixed release is available.
- We credit reporters in the advisory, unless you ask us not to.
- Please keep the details private until the advisory is published.

## Security notes for self-hosting

- Set `EVER_PAY_SECRET_KEY` (at least 32 characters) and the database password yourself; never reuse the example
  values in `docker-compose.yml` or the examples.
- Keep secrets in your secret store or environment, never in the repository, a fixture or a log line. A leaked key is
  rotated first and investigated second.
- `EVER_PAY_DEV_LOGIN` signs anyone in by e-mail alone: use it only on your own machine.
- Live payment-provider keys need an explicit acknowledgement (`EVER_PAY_STRIPE_LIVE_MODE_ACK=1`), and the flags that
  change who holds money are off by default; read [`docs/11-compliance-and-risk.md`](docs/11-compliance-and-risk.md)
  before you turn one on.
- Serve the dashboard, the API and the admin over HTTPS only, and keep the admin listener off the public internet.

The design-level security model is in [`docs/12-security.md`](docs/12-security.md).

[releases]: https://github.com/ever-co/pay/releases
