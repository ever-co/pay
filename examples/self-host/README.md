# self-host

Run Ever Pay on your own machine on the fake rail: no provider account, no real money.

## Run it

`docker-compose.yml` at the repository root has two services: `postgres` (always) and `server`
(profile `app`, built from `deploy/docker/Dockerfile`). To run the server from source, start
Postgres in Docker and the server with Cargo:

```sh
docker compose up -d postgres                  # Postgres 17 on 127.0.0.1:55490

export DATABASE_URL=postgres://postgres:postgres@127.0.0.1:55490/ever_pay
export EVER_PAY_SECRET_KEY=change-me-to-40-random-characters-0000000   # seals stored secrets
export EVER_PAY_PUBLIC_URL=http://localhost:8790
export EVER_PAY_DEV_LOGIN=1                    # sign in to the dashboard by email only (local only)

cargo run -p ever-pay-server -- serve --migrate       # API on :8790, admin on :8791
cargo run -p ever-pay-server -- dev-key --name me     # prints a sk_test_ key once
```

`docker compose --profile app up` runs the same server from the image instead, with the settings
in `docker-compose.yml`.

## Then

- The MCP server: `cargo run -p ever-pay-mcp -- --api http://localhost:8790 --bind 127.0.0.1:8792`.
- The developer commands: `cargo run -p ever-pay-cli -- login --key sk_test_… --api http://localhost:8790`,
  then `cargo run -p ever-pay-cli -- trigger flow.happy`.
- Every example in `examples/` runs against this server with
  `EVER_PAY_URL=http://localhost:8790 EVER_PAY_KEY=sk_test_…`.

## Settings worth knowing

| Variable | Default | What it does |
|---|---|---|
| `EVER_PAY_RAIL_DEFAULT` | `fake` | The rail of test mode |
| `EVER_PAY_STRIPE_SECRET_KEY` | unset | Turns the Stripe rail on; then `EVER_PAY_OPERATOR_ENTITY` must name you |
| `EVER_PAY_OPERATOR_ENTITY` | unset | The legal name of whoever runs this deployment: you are the platform of record |
| `EVER_PAY_HOLDING` | `party` | Who holds money; anything but `party` is a flag that prints the holder at boot |
| `EVER_PAY_ROLES` | `api,worker,webhooks,live` | Which roles this process runs |
| `EVER_PAY_ADMIN_TOKEN` | unset | A 32+ character bearer for the admin listener |

Every licence-shaped behaviour is a deployment flag that is off by default and prints who holds the
money when it is on. Running Ever Pay makes **you** the platform of record with your provider.
