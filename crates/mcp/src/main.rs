// SPDX-License-Identifier: Apache-2.0
//! `ever-pay-mcp --api http://localhost:8790 --bind 0.0.0.0:8792` — the MCP server on its own
//! listener, calling the Ever Pay REST API at `--api` with each caller's own key.

use std::net::SocketAddr;

use clap::Parser;

#[derive(Parser)]
#[command(
    name = "ever-pay-mcp",
    version,
    about = "Ever Pay's MCP server (stateless Streamable HTTP at /mcp)"
)]
struct Args {
    /// The Ever Pay API origin the tools call.
    #[arg(
        long,
        env = "EVER_PAY_API_URL",
        default_value = "http://localhost:8790"
    )]
    api: String,
    /// The listener.
    #[arg(long, env = "EVER_PAY_MCP_BIND", default_value = "0.0.0.0:8792")]
    bind: SocketAddr,
    /// The public origin callers reach this server at, named in the OAuth protected-resource
    /// metadata and the `WWW-Authenticate` challenge (default `http://localhost:<bind port>`).
    #[arg(long, env = "EVER_PAY_MCP_PUBLIC_URL")]
    public_url: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let public = args
        .public_url
        .clone()
        .unwrap_or_else(|| format!("http://localhost:{}", args.bind.port()));
    let app = ever_pay_mcp::router(args.api.clone(), public);
    let listener = tokio::net::TcpListener::bind(args.bind).await?;
    tracing::info!(bind = %args.bind, api = %args.api, protocol = ever_pay_mcp::PROTOCOL_VERSION, "ever-pay-mcp listening: POST /mcp");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
