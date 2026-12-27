// SPDX-License-Identifier: Apache-2.0
//! `pay` — the developer commands of spec 007 US4 over the REST API (doc 09 §5):
//! `login`, `listen`, `trigger`, `fixtures`, `clock`, `pipes`, `docs`. The operator commands
//! (`migrate`, `verify-ledger`, `openapi`, `dev-key`, `pipes notes` from the catalogue) stay in the
//! server binary `ever-pay-server`.
//!
//! The program is installed as `pay`, `ever-pay` and `ever-pay-cli` (`src/bin/`); all three call
//! [`run`].

mod fixtures;

use std::collections::BTreeMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use base64::Engine;
use clap::parser::ValueSource;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use ever_pay_client::{
    Client, CreatePayee, CreatePayer, Error, OpenFlow, RateInput, RequestOptions, webhooks,
};
use futures::StreamExt;
use reqwest::Method;
use serde_json::{Value, json};

/// The default API origin (a local `ever-pay-server serve` or `docker compose up`).
const DEFAULT_API: &str = "http://localhost:8790";
/// Where the docs live.
const DEFAULT_DOCS: &str = "https://pay-app.ever.co/docs";

#[derive(Parser)]
#[command(
    name = "pay",
    version,
    about = "Ever Pay developer commands: login, listen, trigger, fixtures, clock, pipes, docs"
)]
struct Cli {
    /// API origin (else EVER_PAY_URL, else the saved login, else http://localhost:8790). Plain
    /// http:// is refused except for localhost, 127.0.0.1 and [::1].
    #[arg(long, global = true, env = "EVER_PAY_URL")]
    api: Option<String>,
    /// API key (else EVER_PAY_KEY, else the saved login). Use test keys here. A key typed on the
    /// command line stays in the shell's history: prefer EVER_PAY_KEY or `login` without it.
    #[arg(long, global = true, env = "EVER_PAY_KEY", hide_env_values = true)]
    key: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check a key against the API and save it, with the origin it is for, for later commands:
    /// `pay login [--api http://localhost:8790]`, then paste the key (or pipe it in).
    /// A saved key is only ever sent to the origin it was saved for.
    Login,
    /// Forget the saved key.
    Logout,
    /// Tail the live stream; optionally forward each event, signed, to a local endpoint.
    Listen {
        /// POST each event here, signed like a webhook delivery.
        #[arg(long)]
        forward_to: Option<String>,
        /// The signing secret for forwarded events (`whsec_…`); one is made up and printed when absent.
        #[arg(long)]
        secret: Option<String>,
        /// Topics: `account` (default), `flow:flow_…`, `payee:pye_…`, `payer:pyr_…`, comma-separated.
        #[arg(long, default_value = "account")]
        topics: String,
        /// Also print every `sync` frame.
        #[arg(long)]
        syncs: bool,
        /// Print raw JSON lines.
        #[arg(long)]
        json: bool,
    },
    /// Fire a scenario in test mode: `flow.happy`, `charge.declined`, `flow.cap`.
    Trigger {
        /// The scenario.
        scenario: String,
        /// How long `flow.happy` runs before it closes (seconds).
        #[arg(long, default_value_t = 2)]
        seconds: u64,
    },
    /// Create objects from a fixture file (`${name:path}` references). Paths must be under /v1/;
    /// `${.env:VAR}` reads only EVER_PAY_FIXTURE_… variables and those named with --allow-env.
    Fixtures {
        /// The fixture file.
        file: PathBuf,
        /// An environment variable the file may read with `${.env:VAR}` (repeat for more).
        #[arg(long = "allow-env", value_name = "VAR")]
        allow_env: Vec<String>,
    },
    /// Test clocks.
    Clock {
        #[command(subcommand)]
        cmd: ClockCmd,
    },
    /// Pipes and their compliance notes.
    Pipes {
        #[command(subcommand)]
        cmd: PipesCmd,
    },
    /// Where the docs are (optionally for one topic).
    Docs {
        /// A topic: quickstart, concepts, pipes, compliance, webhooks, live, test-clocks, mandates, mcp, sdks, cli, self-hosting, plugins, ever-now, api.
        topic: Option<String>,
        /// The docs origin.
        #[arg(long, env = "EVER_PAY_DOCS_URL", default_value = DEFAULT_DOCS)]
        base: String,
    },
}

#[derive(Subcommand)]
enum ClockCmd {
    /// Create a test clock frozen at a time (default: now).
    Create {
        /// RFC 3339.
        #[arg(long)]
        frozen_time: Option<String>,
        /// A name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Advance a clock: runs every job due and fires every event that would have fired.
    Advance {
        /// `tc_…`.
        clock: String,
        /// RFC 3339.
        #[arg(long)]
        to: String,
    },
    /// Read a clock.
    Get {
        /// `tc_…`.
        clock: String,
    },
}

#[derive(Subcommand)]
enum PipesCmd {
    /// The account's pipes.
    List,
    /// One note per setting of a pipe.
    Notes {
        /// `pipe_…`.
        pipe: String,
    },
}

fn out(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{s}");
}

fn err(s: &str) {
    let mut o = std::io::stderr().lock();
    let _ = writeln!(o, "{s}");
}

// ── saved login ───────────────────────────────────────────────────────────────────────────────

fn config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("EVER_PAY_CONFIG") {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("ever-pay")
            .join("config.json"),
    )
}

fn load_config() -> Value {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}))
}

fn save_config(v: &Value) -> Result<PathBuf, String> {
    let p = config_path().ok_or("no home directory: set EVER_PAY_CONFIG")?;
    if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
        create_private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    write_private(
        &p,
        serde_json::to_string_pretty(v)
            .unwrap_or_default()
            .as_bytes(),
    )
    .map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(p)
}

/// The config holds the key: on unix it is created `0600` (never readable by others, not even for
/// a moment), an existing file is set to `0600` before the key is written, and a mode that cannot
/// be set fails the save.
#[cfg(unix)]
fn write_private(p: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(p)?;
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    f.set_len(0)?;
    f.write_all(data)?;
    f.sync_all()
}

/// Elsewhere the file lives in the user's own profile and takes its access list.
#[cfg(not(unix))]
fn write_private(p: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(p, data)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

fn api_of(cli: &Cli, cfg: &Value) -> String {
    cli.api
        .clone()
        .or_else(|| cfg["api"].as_str().map(str::to_string))
        .unwrap_or_else(|| DEFAULT_API.to_string())
}

/// The origin of an API URL (`https://pay-api.ever.co`). Plain `http://` is refused except for
/// this machine (`localhost`, `127.0.0.1`, `[::1]`): a key sent over it can be read on the way.
fn origin_of(api: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(api)
        .map_err(|_| format!("`{api}` is not a URL like https://pay-api.ever.co"))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        "http" => {
            return Err(format!(
                "refusing to send an API key over plain http:// to {}: use https://, or http:// only for localhost, 127.0.0.1 or [::1]",
                url.host_str().unwrap_or("?")
            ));
        }
        other => return Err(format!("the API URL must be https://, not {other}://")),
    }
    if url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(format!(
            "`{}` is not an API origin like https://pay-api.ever.co",
            url.host_str().unwrap_or("?")
        ));
    }
    Ok(url.origin().ascii_serialization())
}

/// The origin the saved key was saved for: `key_origin`, or for a file saved before that was
/// recorded, the origin of its `api` (else the default).
fn saved_key_origin(cfg: &Value) -> Option<String> {
    cfg["key_origin"]
        .as_str()
        .map(str::to_string)
        .or_else(|| origin_of(cfg["api"].as_str().unwrap_or(DEFAULT_API)).ok())
}

/// The key for a command: `--key`/`EVER_PAY_KEY`, else the saved one, which goes only to the
/// origin it was saved for.
fn key_for(cli: &Cli, cfg: &Value, origin: &str) -> Result<String, String> {
    if let Some(k) = &cli.key {
        return Ok(k.clone());
    }
    let k = cfg["key"]
        .as_str()
        .ok_or("no API key: run `pay login` or set EVER_PAY_KEY")?;
    let saved_for = saved_key_origin(cfg).unwrap_or_default();
    if saved_for != origin {
        return Err(format!(
            "the saved key is for {saved_for}, and this command would send it to {origin}. Run `pay login --api {origin}` to save a key for that origin, or give one with EVER_PAY_KEY"
        ));
    }
    Ok(k.to_string())
}

fn client(cli: &Cli) -> Result<Client, String> {
    let cfg = load_config();
    let api = api_of(cli, &cfg);
    let origin = origin_of(&api)?;
    let key = key_for(cli, &cfg, &origin)?;
    Client::new(key, api).map_err(|e| e.to_string())
}

/// Read the key from standard input: a prompt on a terminal, else the first line piped in.
fn read_key() -> Result<String, String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        let mut e = std::io::stderr().lock();
        let _ = write!(
            e,
            "Paste your Ever Pay API key (a test key: sk_test_… or rk_test_…) and press Enter: "
        );
        let _ = e.flush();
    }
    let mut line = String::new();
    stdin
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("could not read the key: {e}"))?;
    let key = line.trim().to_string();
    if key.is_empty() {
        return Err(
            "no key given: paste it when asked, or pipe it in (`pay login < key.txt`)".into(),
        );
    }
    Ok(key)
}

fn show_err(e: &Error) -> String {
    match e.problem() {
        Some(p) => {
            let mut s = format!("{} ({}): {}", p.slug, p.status, p.detail);
            for (k, v) in &p.extra {
                s.push_str(&format!(
                    "\n  {k}: {}",
                    v.as_str().map_or_else(|| v.to_string(), str::to_string)
                ));
            }
            s
        }
        None => e.to_string(),
    }
}

// ── commands ──────────────────────────────────────────────────────────────────────────────────

async fn login(cli: &Cli, key_on_command_line: bool) -> Result<(), String> {
    let key = match &cli.key {
        Some(k) => {
            if key_on_command_line {
                err(
                    "warning: a key typed after --key stays in your shell's history and shows in the process list. Next time run `pay login` without --key and paste it.",
                );
            }
            k.clone()
        }
        None => read_key()?,
    };
    let key = key.as_str();
    let mut cfg = load_config();
    let api = api_of(cli, &cfg);
    let origin = origin_of(&api)?;
    let c = Client::new(key, &api).map_err(|e| e.to_string())?;
    let me = c.me().await.map_err(|e| show_err(&e))?;
    cfg["api"] = json!(api);
    cfg["key"] = json!(key);
    cfg["key_origin"] = json!(origin);
    let p = save_config(&cfg)?;
    let account = &me["account"];
    out(&format!(
        "Signed in to {} as {} ({}; {} mode). Saved to {}.",
        api,
        account["name"].as_str().unwrap_or("?"),
        account["id"].as_str().unwrap_or("?"),
        if account["livemode"].as_bool().unwrap_or(false) {
            "live"
        } else {
            "test"
        },
        p.display()
    ));
    if key.contains("_live_") {
        out(
            "This is a live key. The developer commands are meant for test mode; prefer a test key.",
        );
    }
    Ok(())
}

fn logout() -> Result<(), String> {
    let mut cfg = load_config();
    if let Value::Object(m) = &mut cfg {
        m.remove("key");
        m.remove("key_origin");
    }
    let p = save_config(&cfg)?;
    out(&format!("Forgot the saved key ({}).", p.display()));
    Ok(())
}

fn new_secret() -> String {
    let mut b = Vec::with_capacity(32);
    b.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    b.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode(b)
    )
}

async fn forward(
    http: &reqwest::Client,
    url: &str,
    secret: &str,
    event: &Value,
) -> Result<u16, String> {
    let body = serde_json::to_vec(event).map_err(|e| e.to_string())?;
    let id = event["id"].as_str().map_or_else(
        || format!("msg_{}", uuid::Uuid::new_v4().simple()),
        str::to_string,
    );
    let signed =
        webhooks::sign(&body, secret, &id, webhooks::unix_now()).map_err(|e| e.to_string())?;
    let mut rb = http
        .post(url)
        .header("content-type", "application/json")
        .body(body);
    for (k, v) in signed.headers() {
        rb = rb.header(k, v);
    }
    rb.send()
        .await
        .map(|r| r.status().as_u16())
        .map_err(|e| e.to_string())
}

async fn listen(
    cli: &Cli,
    forward_to: Option<&str>,
    secret: Option<&str>,
    topics: &str,
    syncs: bool,
    raw: bool,
) -> Result<(), String> {
    let c = client(cli)?;
    let secret = secret.map_or_else(new_secret, str::to_string);
    let http = reqwest::Client::new();
    let topics: Vec<&str> = topics
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    if let Some(url) = forward_to {
        out(&format!("Forwarding events to {url}, signed with {secret}"));
        out(
            "Verify them with that secret, exactly as a real delivery (Standard Webhooks and Ever-Pay-Signature).",
        );
    }
    let mut last: Option<String> = None;
    let mut backoff = 1_u64;
    loop {
        let mut stream = match c.live(&topics, last.as_deref()).await {
            Ok(s) => s,
            Err(e) if e.status() == Some(401) || e.status() == Some(403) => {
                return Err(show_err(&e));
            }
            Err(e) => {
                err(&format!(
                    "live stream unavailable ({}); retrying in {backoff}s",
                    show_err(&e)
                ));
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(30);
                continue;
            }
        };
        backoff = 1;
        while let Some(m) = stream.next().await {
            let m = match m {
                Ok(m) => m,
                Err(e) => {
                    err(&format!("stream dropped: {e}"));
                    break;
                }
            };
            if m.id.is_some() {
                last.clone_from(&m.id);
            }
            if raw {
                out(&json!({ "event": m.event, "id": m.id, "data": m.data }).to_string());
            }
            match m.event.as_str() {
                "ready" if !raw => out(&format!(
                    "Ready. Listening to {} (Ctrl-C to stop).",
                    m.data["topics"]
                        .as_array()
                        .map(|a| a
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "))
                        .unwrap_or_default()
                )),
                "sync" if syncs && !raw => out(&format!(
                    "{}  sync      {}  settled {} {}  {}",
                    m.data["server_now"].as_str().unwrap_or(""),
                    m.data["flow"].as_str().unwrap_or("?"),
                    m.data["settled"].as_str().unwrap_or("?"),
                    m.data["currency"].as_str().unwrap_or(""),
                    m.data["state"].as_str().unwrap_or("")
                )),
                "resync" if !raw => out(
                    "(the server asked to re-sync: some events were skipped; read them with GET /v1/events)",
                ),
                "event" => {
                    if !raw {
                        out(&format!(
                            "{}  {:<28} {}  {}",
                            m.data["created"].as_str().unwrap_or(""),
                            m.data["type"].as_str().unwrap_or("?"),
                            m.data["related_object"]["id"].as_str().unwrap_or(""),
                            m.data["id"].as_str().unwrap_or("")
                        ));
                    }
                    if let Some(url) = forward_to {
                        // forward the full event, as a webhook delivery would carry it
                        // (the SDK refuses an id that is not an Ever Pay id)
                        let full = match m.data["id"].as_str() {
                            Some(id) => match c.events().retrieve(id).await {
                                Ok(ev) => {
                                    serde_json::to_value(ev).unwrap_or_else(|_| m.data.clone())
                                }
                                Err(_) => m.data.clone(),
                            },
                            None => m.data.clone(),
                        };
                        match forward(&http, url, &secret, &full).await {
                            Ok(status) => out(&format!("  -> {status} POST {url}")),
                            Err(e) => err(&format!("  -> failed: {e}")),
                        }
                    }
                }
                _ => {}
            }
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
    }
}

const GOOD_CARD: &str = "4242424242424242";
const DECLINED_CARD: &str = "4000000000000002";

async fn parties(c: &Client, card: &str, clock: Option<&str>) -> Result<(String, String), Error> {
    let none = RequestOptions::default();
    let payee = c
        .payees()
        .create(
            &CreatePayee {
                name: "Trigger payee".into(),
                email: Some("payee@example.com".into()),
                country: Some("US".into()),
                ..CreatePayee::default()
            },
            &none,
        )
        .await?;
    out(&format!("payee   {}  created", payee.id));
    let cs = c.payees().connect_session(&payee.id, None, &none).await?;
    if cs.rail != "fake" {
        return Err(Error::Config(format!(
            "trigger completes hosted pages on the fake rail only; this account's rail is `{}`",
            cs.rail
        )));
    }
    c.sessions().complete(&cs.id, &json!({}), &none).await?;
    out(&format!("payee   {}  connected ({})", payee.id, cs.id));
    let payer = c
        .payers()
        .create(
            &CreatePayer {
                name: "Trigger payer".into(),
                email: Some("payer@example.com".into()),
                test_clock: clock.map(str::to_string),
                ..CreatePayer::default()
            },
            &none,
        )
        .await?;
    let ss = c
        .payers()
        .setup_session(&payer.id, Some("card"), None, &none)
        .await?;
    c.sessions()
        .complete(
            &ss.id,
            &json!({ "card": { "number": card, "exp_month": 12, "exp_year": 2030, "cvc": "123" } }),
            &none,
        )
        .await?;
    out(&format!(
        "payer   {}  saved card ending {}",
        payer.id,
        &card[card.len().saturating_sub(4)..]
    ));
    Ok((payer.id, payee.id))
}

async fn show_events(c: &Client, related: &str) -> Result<(), Error> {
    let evs = c.events().list(None, Some(related), Some(50), None).await?;
    let mut rows: Vec<_> = evs
        .data
        .iter()
        .map(|e| {
            (
                e.created.clone().unwrap_or_default(),
                e.event_type.clone(),
                e.id.clone(),
            )
        })
        .collect();
    rows.sort();
    out(&format!("events of {related}:"));
    for (created, t, id) in rows {
        out(&format!("  {created}  {t:<28} {id}"));
    }
    Ok(())
}

fn flow_line(f: &ever_pay_client::Flow) -> String {
    format!(
        "flow    {}  {}{}  accrued {} {}  charged {} {}",
        f.id,
        f.status,
        f.paused_reason
            .as_deref()
            .map(|r| format!(" ({r})"))
            .unwrap_or_default(),
        f.accrued.amount,
        f.accrued.currency,
        f.charged.amount,
        f.charged.currency
    )
}

async fn trigger(cli: &Cli, scenario: &str, seconds: u64) -> Result<(), String> {
    let c = client(cli)?;
    let none = RequestOptions::default();
    let run = async {
        match scenario {
            "flow.happy" => {
                let (payer, payee) = parties(&c, GOOD_CARD, None).await?;
                let f = c
                    .flows()
                    .open(
                        &OpenFlow::new(&payer, &payee, RateInput::per_hour("60.00", "USD")),
                        &none,
                    )
                    .await?;
                out(&flow_line(&f));
                tokio::time::sleep(Duration::from_secs(seconds)).await;
                let f = c.flows().close(&f.id, &none).await?;
                out(&flow_line(&f));
                show_events(&c, &f.id).await
            }
            "charge.declined" => {
                let (payer, payee) = parties(&c, DECLINED_CARD, None).await?;
                let f = c
                    .flows()
                    .open(
                        &OpenFlow::new(&payer, &payee, RateInput::per_hour("60.00", "USD")),
                        &none,
                    )
                    .await?;
                let f = c.flows().retrieve(&f.id).await?;
                out(&flow_line(&f));
                for ch in c.flows().charges(&f.id).await?.data {
                    out(&format!(
                        "charge  {}  {} {}{}",
                        ch.id,
                        ch.kind,
                        ch.status,
                        ch.failure
                            .map(|x| format!(" ({})", x.code))
                            .unwrap_or_default()
                    ));
                }
                show_events(&c, &f.id).await
            }
            "flow.cap" => {
                let start = time::OffsetDateTime::now_utc()
                    .replace_nanosecond(0)
                    .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
                let fmt = |t: time::OffsetDateTime| {
                    t.format(&time::format_description::well_known::Rfc3339)
                        .unwrap_or_default()
                };
                let tc = c
                    .test_clocks()
                    .create(&fmt(start), Some("trigger flow.cap"), &none)
                    .await?;
                out(&format!("clock   {}  frozen at {}", tc.id, tc.frozen_time));
                let (payer, payee) = parties(&c, GOOD_CARD, Some(&tc.id)).await?;
                let mut body = OpenFlow::new(&payer, &payee, RateInput::per_hour("60.00", "USD"));
                body.cap = Some(ever_pay_client::Money::new("5.00", "USD"));
                let f = c.flows().open(&body, &none).await?;
                out(&format!(
                    "{}  cap 5.00 USD at 60.00 USD per hour",
                    flow_line(&f)
                ));
                let to = fmt(start + time::Duration::minutes(10));
                let tc = c.test_clocks().advance(&tc.id, &to).await?;
                out(&format!(
                    "clock   {}  advanced to {}",
                    tc.id, tc.frozen_time
                ));
                let f = c.flows().retrieve(&f.id).await?;
                out(&flow_line(&f));
                show_events(&c, &f.id).await
            }
            other => Err(Error::Config(format!(
                "unknown scenario `{other}`: use flow.happy, charge.declined or flow.cap"
            ))),
        }
    };
    run.await.map_err(|e| show_err(&e))
}

async fn run_fixtures(cli: &Cli, file: &PathBuf, allow_env: &[String]) -> Result<(), String> {
    let c = client(cli)?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let f: fixtures::FixtureFile =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut done: BTreeMap<String, Value> = BTreeMap::new();
    let read = |k: &str| std::env::var(k).ok();
    let env = fixtures::Env {
        allowed: allow_env,
        read: &read,
    };
    for fx in &f.fixtures {
        let path = match fixtures::substitute_str(&fx.path, &done, &env)? {
            Value::String(s) => s,
            other => other.to_string(),
        };
        fixtures::check_path(&path).map_err(|e| format!("fixture `{}`: {e}", fx.name))?;
        let params = fixtures::substitute(&fx.params, &done, &env)?;
        let method = match fx.method.to_ascii_lowercase().as_str() {
            "get" => Method::GET,
            "patch" => Method::PATCH,
            "delete" => Method::DELETE,
            _ => Method::POST,
        };
        let (query, body): (Vec<(&str, String)>, Option<&Value>) = if method == Method::GET {
            let q = params
                .as_object()
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| {
                            (
                                k.as_str(),
                                v.as_str().map_or_else(|| v.to_string(), str::to_string),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            (q, None)
        } else {
            (vec![], Some(&params).filter(|p| !p.is_null()))
        };
        let opts = RequestOptions::key(format!(
            "fixture-{}-{}",
            fx.name,
            uuid::Uuid::new_v4().simple()
        ));
        let v = c
            .request_value(method.clone(), &path, &query, body, &opts)
            .await
            .map_err(|e| {
                format!(
                    "fixture `{}` ({method} {path}) failed: {}",
                    fx.name,
                    show_err(&e)
                )
            })?;
        out(&format!(
            "{:<16} {:<6} {:<56} {}",
            fx.name,
            method.as_str(),
            path,
            v["id"].as_str().unwrap_or("ok")
        ));
        done.insert(fx.name.clone(), v);
    }
    out(&format!("{} fixture(s) ran.", f.fixtures.len()));
    Ok(())
}

async fn clock(cli: &Cli, cmd: &ClockCmd) -> Result<(), String> {
    let c = client(cli)?;
    let tc = match cmd {
        ClockCmd::Create { frozen_time, name } => {
            let now = time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default();
            c.test_clocks()
                .create(
                    frozen_time.as_deref().unwrap_or(&now),
                    name.as_deref(),
                    &RequestOptions::default(),
                )
                .await
        }
        ClockCmd::Advance { clock, to } => c.test_clocks().advance(clock, to).await,
        ClockCmd::Get { clock } => c.test_clocks().retrieve(clock).await,
    }
    .map_err(|e| show_err(&e))?;
    out(&format!(
        "{}  {}  frozen at {}{}",
        tc.id,
        tc.status,
        tc.frozen_time,
        tc.extra
            .get("jobs_run")
            .map(|n| format!("  ({n} job(s) ran)"))
            .unwrap_or_default()
    ));
    Ok(())
}

async fn pipes(cli: &Cli, cmd: &PipesCmd) -> Result<(), String> {
    let c = client(cli)?;
    match cmd {
        PipesCmd::List => {
            let l = c.pipes().list().await.map_err(|e| show_err(&e))?;
            for p in l.data {
                out(&format!(
                    "{}  {:<20} {:<16} {}{}",
                    p.id,
                    p.name,
                    p.funding_shape,
                    if p.usable { "usable" } else { "not usable" },
                    if p.default { "  (default)" } else { "" }
                ));
            }
        }
        PipesCmd::Notes { pipe } => {
            let v = c
                .pipes()
                .compliance_notes(pipe)
                .await
                .map_err(|e| show_err(&e))?;
            let notes = v["data"]
                .as_array()
                .or_else(|| v["compliance_notes"].as_array())
                .or_else(|| v["notes"].as_array())
                .cloned()
                .unwrap_or_default();
            if notes.is_empty() {
                out(&serde_json::to_string_pretty(&v).unwrap_or_default());
            }
            for n in notes {
                let flags = n["flags_required"]
                    .as_array()
                    .filter(|a| !a.is_empty())
                    .map(|a| {
                        format!(
                            "  [needs {}]",
                            a.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })
                    .unwrap_or_default();
                out(&format!(
                    "{} = {}{flags}\n  {}\n",
                    n["setting"].as_str().unwrap_or("?"),
                    n["value"].as_str().unwrap_or("?"),
                    n["text"].as_str().unwrap_or("")
                ));
            }
        }
    }
    Ok(())
}

const TOPICS: &[(&str, &str, &str)] = &[
    (
        "quickstart",
        "quickstart",
        "A payee connects, a payer saves a card, a flow runs and closes — on the fake rail.",
    ),
    (
        "concepts",
        "concepts",
        "Flow and pipe, the five clocks, and what is guaranteed.",
    ),
    (
        "pipes",
        "pipes",
        "Every pipe setting with its compliance note.",
    ),
    (
        "compliance",
        "compliance",
        "Compliance for integrators: who holds what, per pipe.",
    ),
    (
        "webhooks",
        "webhooks",
        "Events, deliveries and verifying both signatures.",
    ),
    ("live", "live", "The live stream and the ticker."),
    (
        "test-clocks",
        "test-clocks",
        "Watch a month of streaming in ten seconds.",
    ),
    (
        "mandates",
        "mandates-and-agents",
        "Mandates, agent keys and the approval round trip.",
    ),
    ("mcp", "mcp", "The MCP server and its tools."),
    (
        "sdks",
        "sdks",
        "@ever-pay/sdk (TypeScript) and ever-pay-client (Rust).",
    ),
    ("cli", "cli", "This command line."),
    ("self-hosting", "self-hosting", "docker compose up."),
    ("plugins", "plugins", "Writing a plugin."),
    ("ever-now", "ever-now", "How Ever Now runs on Ever Pay."),
    ("api", "api/", "The API reference."),
];

fn docs(topic: Option<&str>, base: &str) -> Result<(), String> {
    let base = base.trim_end_matches('/');
    match topic {
        None => {
            out(&format!("{base}/"));
            for (name, _, what) in TOPICS {
                out(&format!("  {name:<13} {what}"));
            }
            out(&format!(
                "Every page is also Markdown (add .md); {base}/llms.txt lists them for agents."
            ));
        }
        Some(t) => {
            let (_, path, what) = TOPICS
                .iter()
                .find(|(n, p, _)| *n == t || *p == t)
                .ok_or_else(|| format!("no docs topic `{t}`; run `pay docs` for the list"))?;
            out(&format!("{base}/{path}"));
            out(&format!("  {what}"));
        }
    }
    Ok(())
}

/// Whether `--key` was typed on the command line (not taken from EVER_PAY_KEY).
fn key_typed(matches: &clap::ArgMatches) -> bool {
    let typed = |m: &clap::ArgMatches| m.value_source("key") == Some(ValueSource::CommandLine);
    typed(matches) || matches.subcommand().is_some_and(|(_, m)| typed(m))
}

/// Run the command line on this process's arguments; what every installed name calls.
#[tokio::main]
pub async fn run() -> ExitCode {
    let matches = Cli::command().get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(c) => c,
        Err(e) => e.exit(),
    };
    let r = match &cli.cmd {
        Cmd::Login => login(&cli, key_typed(&matches)).await,
        Cmd::Logout => logout(),
        Cmd::Listen {
            forward_to,
            secret,
            topics,
            syncs,
            json,
        } => {
            listen(
                &cli,
                forward_to.as_deref(),
                secret.as_deref(),
                topics,
                *syncs,
                *json,
            )
            .await
        }
        Cmd::Trigger { scenario, seconds } => trigger(&cli, scenario, *seconds).await,
        Cmd::Fixtures { file, allow_env } => run_fixtures(&cli, file, allow_env).await,
        Cmd::Clock { cmd } => clock(&cli, cmd).await,
        Cmd::Pipes { cmd } => pipes(&cli, cmd).await,
        Cmd::Docs { topic, base } => docs(topic.as_deref(), base),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            err(&format!("error: {e}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(args: &[&str]) -> Result<(Cli, bool), String> {
        let m = Cli::command()
            .try_get_matches_from(args)
            .map_err(|e| e.to_string())?;
        let typed = key_typed(&m);
        Ok((Cli::from_arg_matches(&m).map_err(|e| e.to_string())?, typed))
    }

    #[test]
    fn plain_http_is_refused_except_on_this_machine() {
        for ok in [
            "https://pay-api.ever.co",
            "http://localhost:8790",
            "http://127.0.0.1:8790",
            "http://[::1]:8790",
        ] {
            assert!(origin_of(ok).is_ok(), "{ok}");
        }
        for bad in [
            "http://pay-api.ever.co",
            "http://10.0.0.5:8790",
            "http://localhost.evil.example",
            "ftp://localhost",
            "https://user:pw@pay-api.ever.co",
            "localhost:8790",
        ] {
            assert!(origin_of(bad).is_err(), "{bad}");
        }
        assert_eq!(
            origin_of("https://pay-api.ever.co/").ok().as_deref(),
            Some("https://pay-api.ever.co")
        );
    }

    #[test]
    fn a_saved_key_goes_only_to_the_origin_it_was_saved_for() -> Result<(), String> {
        let cfg = json!({ "api": "https://a.example", "key": "sk_test_saved", "key_origin": "https://a.example" });
        let (c, _) = cli(&["pay", "pipes", "list"])?;
        assert_eq!(key_for(&c, &cfg, "https://a.example")?, "sk_test_saved");
        let e = key_for(&c, &cfg, "https://b.example")
            .err()
            .unwrap_or_default();
        assert!(e.contains("https://b.example"), "{e}");
        assert!(!e.contains("sk_test_saved"), "the key is never shown");
        // a file from before the origin was recorded: the saved api decides
        let old = json!({ "api": "http://localhost:8790", "key": "sk_test_saved" });
        assert!(key_for(&c, &old, "http://localhost:8790").is_ok());
        assert!(key_for(&c, &old, "https://elsewhere.example").is_err());
        // a key given for this command is the caller's choice
        let (c, typed) = cli(&["pay", "--key", "sk_test_given", "pipes", "list"])?;
        assert!(typed);
        assert_eq!(key_for(&c, &cfg, "https://b.example")?, "sk_test_given");
        let (_, typed) = cli(&["pay", "login"])?;
        assert!(!typed);
        let (_, typed) = cli(&["pay", "login", "--key", "sk_test_x"])?;
        assert!(typed, "--key after the subcommand counts too");
        Ok(())
    }

    #[test]
    fn the_config_is_written_for_its_owner_only() -> Result<(), String> {
        let dir =
            std::env::temp_dir().join(format!("ever-pay-cli-{}", uuid::Uuid::new_v4().simple()));
        let p = dir.join("nested").join("config.json");
        create_private_dir(p.parent().unwrap_or(&dir)).map_err(|e| e.to_string())?;
        write_private(&p, b"{\"key\":\"sk_test_a_longer_value\"}").map_err(|e| e.to_string())?;
        write_private(&p, b"{}").map_err(|e| e.to_string())?;
        assert_eq!(
            std::fs::read_to_string(&p).map_err(|e| e.to_string())?,
            "{}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // an existing file with a loose mode is tightened before the key is written
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644))
                .map_err(|e| e.to_string())?;
            write_private(&p, b"{\"key\":\"sk_test_b\"}").map_err(|e| e.to_string())?;
            let mode = std::fs::metadata(&p)
                .map_err(|e| e.to_string())?
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
            let dmode = std::fs::metadata(p.parent().unwrap_or(&dir))
                .map_err(|e| e.to_string())?
                .permissions()
                .mode();
            assert_eq!(dmode & 0o077, 0, "the directory is the owner's only");
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
