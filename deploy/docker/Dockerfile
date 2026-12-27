# syntax=docker/dockerfile:1
# SPDX-License-Identifier: Apache-2.0
# =============================================================================
#  Ever Pay — ONE image: the `ever-pay-server` binary plus the built dashboard, admin and docs.
#
#    docker build -f deploy/docker/Dockerfile -t ever-pay-server .
#    docker run -e DATABASE_URL=… -e EVER_PAY_SECRET_KEY=… -p 8790:8790 -p 8791:8791 ever-pay-server serve --migrate
#
#  `serve --roles api,worker,webhooks,live` runs every role in one process; a deployment may split
#  them across processes of the same image. Build from the repository ROOT.
# =============================================================================

# ── web: the SolidJS apps and the docs site ──────────────────────────────────
FROM node:26-bookworm-slim AS web
ARG VERDACCIO_REGISTRY=""
WORKDIR /src
RUN npm install -g corepack@0.36.0 && corepack enable
COPY package.json pnpm-workspace.yaml* pnpm-lock.yaml* tsconfig.base.json* biome.json ./
COPY packages packages
COPY apps apps
COPY examples examples
COPY contracts contracts
# the docs build checks its pipes page against the notes catalogue it is generated from
COPY crates/contracts/pipe/src crates/contracts/pipe/src
RUN if [ -n "$VERDACCIO_REGISTRY" ]; then pnpm config set registry "$VERDACCIO_REGISTRY"; fi \
    && if [ -f pnpm-lock.yaml ]; then pnpm install --frozen-lockfile; else pnpm install; fi \
    && mkdir -p /out/dashboard /out/admin /out/docs \
    && if [ -d apps/dashboard ]; then pnpm --filter "./apps/dashboard..." build && cp -r apps/dashboard/dist/. /out/dashboard/; fi \
    && if [ -d apps/admin ]; then pnpm --filter "./apps/admin..." build && cp -r apps/admin/dist/. /out/admin/; fi \
    && if [ -d apps/docs ]; then pnpm --filter "./apps/docs..." build && cp -r apps/docs/build/. /out/docs/; fi

# ── rust: the binary ─────────────────────────────────────────────────────────
FROM lukemathwalker/cargo-chef:0.1.78-rust-1.98-bookworm AS chef
WORKDIR /app

FROM chef AS planner
COPY Cargo.toml Cargo.lock rust-toolchain.toml clippy.toml ./
COPY crates crates
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json -p ever-pay-server
COPY Cargo.toml Cargo.lock rust-toolchain.toml clippy.toml ./
COPY crates crates
RUN cargo build --release --locked -p ever-pay-server && ls -l target/release/ever-pay-server

# ── runtime ──────────────────────────────────────────────────────────────────
# bookworm-slim (not distroless) so operators have a shell for `ever-pay-server migrate | verify-ledger`.
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 pay \
    && useradd --system --uid 10001 --gid pay --home-dir /app --shell /usr/sbin/nologin pay
WORKDIR /app
COPY --from=builder /app/target/release/ever-pay-server /usr/local/bin/ever-pay-server
# `ever-pay` was the server's name before it became the command line's. It stays here as a link for
# deployments and operators that start it by that name, so the CLI (crates/cli) never goes in this image.
RUN ln -s ever-pay-server /usr/local/bin/ever-pay
COPY --from=web /out/dashboard /app/dashboard
COPY --from=web /out/admin /app/admin
COPY --from=web /out/docs /app/docs
ENV EVER_PAY_BIND=0.0.0.0:8790 \
    EVER_PAY_ADMIN_BIND=0.0.0.0:8791 \
    EVER_PAY_DASHBOARD_DIR=/app/dashboard \
    EVER_PAY_ADMIN_DIR=/app/admin \
    EVER_PAY_DOCS_DIR=/app/docs \
    RUST_LOG=info,sqlx=warn
USER 10001
EXPOSE 8790 8791
STOPSIGNAL SIGINT
ENTRYPOINT ["ever-pay-server"]
CMD ["serve"]
