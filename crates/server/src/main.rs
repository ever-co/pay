// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-server` — the server binary and the composition root (doc 03 §2: the composition root
//! lives here and nowhere else).
//!
//! `ever-pay` is the command line (`crates/cli`); only inside the server image is it also a link to
//! this binary, for deployments that still start it by its old name.
//!
//! ```text
//! ever-pay-server serve [--roles api,worker,webhooks,live] [--migrate] [--bind 0.0.0.0:8790] [--admin-bind 0.0.0.0:8791]
//! ever-pay-server migrate | verify-ledger | openapi [--out FILE] | dev-key --name NAME | pipes list | pipes notes | plugins | vectors --out FILE
//! ```

use std::io::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};

use ever_pay_action::{App, Config};
use ever_pay_core::SystemProvider;
use ever_pay_plugin_api::Plugin;
use ever_pay_plugin_host::Registry;

#[derive(Parser)]
#[command(
    name = "ever-pay-server",
    version,
    about = "Ever Pay — streaming money for time"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server.
    Serve {
        /// Comma-separated roles: api, worker, webhooks, live.
        #[arg(
            long,
            default_value = "api,worker,webhooks,live",
            env = "EVER_PAY_ROLES"
        )]
        roles: String,
        /// Run migrations first.
        #[arg(long, env = "EVER_PAY_MIGRATE", action = clap::ArgAction::SetTrue, value_parser = clap::builder::BoolishValueParser::new())]
        migrate: bool,
        /// Public listener.
        #[arg(long, default_value = "0.0.0.0:8790", env = "EVER_PAY_BIND")]
        bind: SocketAddr,
        /// Admin listener (separate origin).
        #[arg(long, default_value = "0.0.0.0:8791", env = "EVER_PAY_ADMIN_BIND")]
        admin_bind: SocketAddr,
        /// The dashboard's built files.
        #[arg(long, env = "EVER_PAY_DASHBOARD_DIR")]
        dashboard_dir: Option<PathBuf>,
        /// The docs site's built files (served at /docs).
        #[arg(long, env = "EVER_PAY_DOCS_DIR")]
        docs_dir: Option<PathBuf>,
        /// The admin app's built files.
        #[arg(long, env = "EVER_PAY_ADMIN_DIR")]
        admin_dir: Option<PathBuf>,
    },
    /// Run the migrations.
    Migrate,
    /// Walk every ledger shard; exit 1 on any finding.
    VerifyLedger,
    /// Print (or write) the OpenAPI document.
    Openapi {
        /// Output file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Create a development account and print a secret test key once.
    DevKey {
        /// The account name.
        #[arg(long, default_value = "dev")]
        name: String,
    },
    /// Pipes: `list` the registered shapes, `notes` the catalogue.
    Pipes {
        /// `list` or `notes`.
        what: String,
    },
    /// The plugins this build activates.
    Plugins,
    /// Write the shared ticker vectors (engine ↔ TypeScript, spec 002 US7).
    Vectors {
        /// Output file.
        #[arg(long, default_value = "contracts/vectors/ticker.json")]
        out: PathBuf,
    },
}

fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{s}");
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

/// The composition root: which plugins this deployment activates.
fn plugins(cfg: &Config) -> anyhow::Result<Vec<Box<dyn Plugin>>> {
    let mut p: Vec<Box<dyn Plugin>> = vec![
        Box::new(ever_pay_plugin_hello::Hello),
        Box::new(ever_pay_plugin_rail_fake::FakeRailPlugin::with_inbound(
            &cfg.public_url,
            env("EVER_PAY_FAKE_INBOUND").is_some_and(|v| v == "1" || v == "true"),
        )),
        Box::new(ever_pay_plugin_funding_reserve::ReservePlugin),
        Box::new(ever_pay_plugin_funding_charge::ChargePlugin),
        Box::new(ever_pay_plugin_risk_basic::RiskBasicPlugin),
        Box::new(ever_pay_plugin_rate_models::RateModelsPlugin),
        Box::new(ever_pay_plugin_time_heartbeat::TimeHeartbeatPlugin),
        Box::new(ever_pay_plugin_notify_log::NotifyLogPlugin),
    ];
    if let Some(stripe) = stripe_plugin(cfg)? {
        p.push(stripe);
    }
    if env("EVER_PAY_POLAR_ACCESS_TOKEN").is_some() {
        p.push(Box::new(
            ever_pay_plugin_rail_polar::RailPolarPlugin::from_env(),
        ));
    }
    Ok(p)
}

#[allow(clippy::unnecessary_wraps)]
fn stripe_plugin(cfg: &Config) -> anyhow::Result<Option<Box<dyn Plugin>>> {
    if env("EVER_PAY_STRIPE_SECRET_KEY").is_none() {
        return Ok(None);
    }
    if cfg.operator_entity.is_none() {
        anyhow::bail!(
            "a real rail is configured but EVER_PAY_OPERATOR_ENTITY is not: the operator of a deployment is the platform of record and must be named (constitution X)"
        );
    }
    stripe::plugin()
}

mod stripe {
    pub(super) fn plugin() -> anyhow::Result<Option<Box<dyn ever_pay_plugin_api::Plugin>>> {
        Ok(Some(Box::new(
            ever_pay_plugin_rail_stripe::RailStripePlugin::from_env(),
        )))
    }
}

async fn app(cfg: Config) -> anyhow::Result<App> {
    let url = env("DATABASE_URL").ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required"))?;
    let pool = ever_pay_db::connect(
        &url,
        env("EVER_PAY_DB_POOL")
            .and_then(|v| v.parse().ok())
            .unwrap_or(20),
    )
    .await?;
    let secret = env("EVER_PAY_SECRET_KEY").ok_or_else(|| {
        anyhow::anyhow!(
            "EVER_PAY_SECRET_KEY (≥ 32 characters) is required: it seals webhook secrets"
        )
    })?;
    let reg = Registry::build(plugins(&cfg)?).map_err(|e| anyhow::anyhow!(e))?;
    Ok(App {
        pool,
        cfg: Arc::new(cfg),
        reg: Arc::new(reg),
        ids: Arc::new(SystemProvider),
        hub: ever_pay_realtime::Hub::new(),
        secrets: ever_pay_auth::SecretBox::new(&secret)?,
        http: reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()?,
    })
}

fn print_boot_posture(app: &App) {
    for f in app.cfg.flags.enabled() {
        tracing::warn!(
            flag = f.name(),
            holder = f.obligation(),
            "licence-shaped flag is ON"
        );
    }
    tracing::info!(
        holding = app.cfg.holding.as_str(),
        test_rail = %app.cfg.test_rail,
        live_rail = %app.cfg.live_rail,
        operator = app.cfg.operator_entity.as_deref().unwrap_or("(none — sandbox only)"),
        plugins = ?app.reg.manifests.iter().map(|m| m.id).collect::<Vec<_>>(),
        "ever-pay posture: the default pipe is stripe_direct — the payee is the merchant on their own account; Ever holds no money"
    );
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .init();
    let cli = Cli::parse();
    let cfg = Config::from_lookup(env)?;
    if cfg.dev_login && env("EVER_PAY_STRIPE_LIVE_MODE_ACK").is_some() {
        // e-mail-only sign-in next to real money is never a valid deployment
        anyhow::bail!("EVER_PAY_DEV_LOGIN cannot be on where a live Stripe key is acknowledged");
    }
    match cli.cmd {
        Cmd::Serve {
            roles,
            migrate,
            bind,
            admin_bind,
            dashboard_dir,
            docs_dir,
            admin_dir,
        } => {
            let app = app(cfg).await?;
            if migrate {
                ever_pay_db::migrate(&app.pool).await?;
            }
            print_boot_posture(&app);
            let r: Vec<&str> = roles.split(',').map(str::trim).collect();
            ever_pay_worker::spawn(
                &app,
                ever_pay_worker::Roles {
                    worker: r.contains(&"worker"),
                    webhooks: r.contains(&"webhooks"),
                    live: r.contains(&"live") || r.contains(&"api"),
                },
            );
            if r.contains(&"api") {
                // the MCP server calls this same process's REST API with the caller's own key:
                // over loopback, never back out through the edge
                let mcp_api = env("EVER_PAY_MCP_API_BASE")
                    .unwrap_or_else(|| format!("http://127.0.0.1:{}", bind.port()));
                let public = ever_pay_api::router(
                    app.clone(),
                    dashboard_dir.filter(|d| d.exists()),
                    docs_dir.filter(|d| d.exists()),
                )
                .merge(
                    ever_pay_mcp::router(mcp_api, app.cfg.public_url.clone())
                        .layer(axum::middleware::from_fn(ever_pay_api::limit::middleware)),
                );
                let admin =
                    ever_pay_api::admin_router(app.clone(), admin_dir.filter(|d| d.exists()));
                let pl = tokio::net::TcpListener::bind(bind).await?;
                let al = tokio::net::TcpListener::bind(admin_bind).await?;
                tracing::info!(%bind, %admin_bind, "listening");
                let a = tokio::spawn(async move {
                    axum::serve(
                        al,
                        admin.into_make_service_with_connect_info::<SocketAddr>(),
                    )
                    .await
                });
                axum::serve(
                    pl,
                    public.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
                a.abort();
            } else {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
        Cmd::Migrate => {
            let url =
                env("DATABASE_URL").ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required"))?;
            let pool = ever_pay_db::connect(&url, 2).await?;
            ever_pay_db::migrate(&pool).await?;
            out("migrations applied");
        }
        Cmd::VerifyLedger => {
            let url =
                env("DATABASE_URL").ok_or_else(|| anyhow::anyhow!("DATABASE_URL is required"))?;
            let pool = ever_pay_db::connect(&url, 2).await?;
            let r = ever_pay_ledger::verify(&pool).await?;
            out(&serde_json::to_string_pretty(&r)?);
            if !r.findings.is_empty() {
                std::process::exit(1);
            }
        }
        Cmd::Openapi { out: file } => {
            let doc = serde_json::to_string_pretty(&ever_pay_api::openapi())? + "\n";
            match file {
                Some(f) => {
                    if let Some(p) = f.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    std::fs::write(f, doc)?;
                }
                None => out(&doc),
            }
        }
        Cmd::DevKey { name } => {
            let app = app(cfg).await?;
            ever_pay_db::migrate(&app.pool).await?;
            let (account, key) = ever_pay_action::accounts::dev_key(&app, &name).await?;
            out(&format!(
                "account {}\nkey     {key}",
                ever_pay_core::Id(account).display(ever_pay_core::IdKind::Account)
            ));
        }
        Cmd::Pipes { what } => {
            let reg = Registry::build(plugins(&cfg)?).map_err(|e| anyhow::anyhow!(e))?;
            match what.as_str() {
                "list" => {
                    for s in reg.shape_list() {
                        out(&format!(
                            "{:<30} {:<8} rail={:<7} implemented={} flags={:?}",
                            s.id,
                            format!("{:?}", s.class).to_lowercase(),
                            s.rail,
                            s.implemented,
                            s.flags_required
                                .iter()
                                .map(|f| f.name())
                                .collect::<Vec<_>>()
                        ));
                    }
                }
                _ => {
                    for s in reg.shape_list() {
                        out(&format!("## {}\n{}\n", s.id, s.note));
                    }
                }
            }
        }
        Cmd::Plugins => {
            let reg = Registry::build(plugins(&cfg)?).map_err(|e| anyhow::anyhow!(e))?;
            out(&serde_json::to_string_pretty(&reg.manifests)?);
        }
        Cmd::Vectors { out: file } => {
            let v = vectors::generate(1_000)?;
            if let Some(p) = file.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(file, serde_json::to_string_pretty(&v)? + "\n")?;
        }
    }
    Ok(())
}

mod vectors {
    //! Shared ticker vectors: the engine's own formula over deterministic pseudo-random syncs,
    //! including mid-flow syncs and stop instants inside the horizon (spec 002 US7).
    use ever_pay_core::{Currency, Instant, Money, NANO_PER_MINOR, Rate, RateSpec};
    use ever_pay_engine::math::{SyncState, earned_at};
    use serde_json::{Value, json};

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 11
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
    }

    pub(super) fn generate(n: usize) -> anyhow::Result<Value> {
        let mut g = Lcg(0x00C1_0C9A_7000_0001);
        let base: i64 = 1_793_455_200_000_000_000;
        let mut out = vec![];
        // the worked example of doc 04 §9 first
        let r = Rate::parse(&RateSpec {
            amount: "120.00".into(),
            currency: Currency::Usd,
            per: "hour".into(),
        })?;
        for (later, label) in [
            (0_i64, "at settled_through"),
            (60, "sixty seconds later"),
            (100_000, "clamped at stops_at"),
        ] {
            let s = SyncState {
                settled_minor: 2_906,
                residue_nano: 666_666_666,
                rate: r,
                accruing: true,
                settled_through_ns: base,
                stops_at_ns: Some(base + 6_489 * 1_000_000_000),
            };
            out.push(vector(&s, base + later * 1_000_000_000, label)?);
        }
        let pers = ["second", "minute", "hour", "day", "week"];
        while out.len() < n {
            let cents = 1 + g.below(1_000_000);
            let per = pers[usize::try_from(g.below(5)).unwrap_or(2)];
            let rate = Rate::parse(&RateSpec {
                amount: Money::from_minor(i64::try_from(cents).unwrap_or(1), Currency::Usd)
                    .to_decimal_string(),
                currency: Currency::Usd,
                per: per.into(),
            })?;
            let settled = i64::try_from(g.below(10_000_000)).unwrap_or(0);
            let residue = i64::try_from(g.below(1_000_000_000)).unwrap_or(0);
            let st = base + i64::try_from(g.below(86_400)).unwrap_or(0) * 1_000_000_000;
            let accruing = g.below(10) != 0;
            let stops = if g.below(3) == 0 {
                None
            } else {
                Some(
                    st + i64::try_from(g.below(7_200)).unwrap_or(0) * 1_000_000_000
                        + i64::try_from(g.below(1_000_000_000)).unwrap_or(0),
                )
            };
            let t = st
                + i64::try_from(g.below(10_800)).unwrap_or(0) * 1_000_000_000
                + i64::try_from(g.below(1_000_000_000)).unwrap_or(0);
            let s = SyncState {
                settled_minor: settled,
                residue_nano: residue,
                rate,
                accruing,
                settled_through_ns: st,
                stops_at_ns: stops,
            };
            out.push(vector(&s, t, "generated")?);
        }
        Ok(json!(out))
    }

    fn vector(s: &SyncState, t: i64, label: &str) -> anyhow::Result<Value> {
        let earned = earned_at(s, t)?;
        Ok(json!({
            "label": label,
            "sync": {
                "flow": "flow_01JVECTOR0000000000000000",
                "settled": Money::from_minor(s.settled_minor, Currency::Usd).to_decimal_string(),
                "residue_nano": s.residue_nano.to_string(),
                "rate": if s.accruing { s.rate.exact_json() } else { json!({ "num": "0", "den": "1" }) },
                "currency": "USD",
                "state": if s.accruing { "accruing" } else { "paused" },
                "settled_through": Instant(s.settled_through_ns).to_rfc3339(),
                "stops_at": s.stops_at_ns.map(|x| Instant(x).to_rfc3339()),
                "server_now": Instant(s.settled_through_ns).to_rfc3339(),
            },
            "client_now": Instant(t).to_rfc3339(),
            "skew_ns": "0",
            "expected_earned_nano": earned.to_string(),
            "expected_display_minor": (earned / NANO_PER_MINOR).to_string(),
        }))
    }
}
