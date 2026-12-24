//! Serve the problem-report endpoint.
//!
//!     aim-report-endpoint --dir /var/lib/wtfault-reports --port 8790
//!
//! Put it behind a TLS-terminating proxy; pass `--trust-forwarded-for` only
//! then, or `--client-ip-header CF-Connecting-IP` behind Cloudflare Tunnel.
//! See `docs/REPORTS.md`.
//!
//!     aim-report-endpoint read FILE [--words] [--from LINE] [--count LINES]
//!
//! shows something that arrived, without its words unless they are asked for.
//! Read reports this way, above all when it is a language model that reads.

use aim_report_endpoint::{router, Config};
use clap::Parser;
use std::net::SocketAddr;
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(
    name = "aim-report-endpoint",
    about = "Receives what WTFault Scanner sends: problem reports and session transcripts",
    version,
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// Folder reports are written to, one file each.
    #[arg(long, required = true)]
    dir: Option<std::path::PathBuf>,
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1")]
    bind: std::net::IpAddr,
    /// TCP port to listen on.
    #[arg(long, default_value_t = 8790)]
    port: u16,
    /// Reports accepted from one address per hour.
    #[arg(long, default_value_t = 5)]
    per_address: u32,
    /// Reports accepted from everybody per day.
    #[arg(long, default_value_t = 1000)]
    per_day: u32,
    /// Megabytes kept from everybody per day.
    #[arg(long, default_value_t = 1024)]
    per_day_megabytes: u64,
    /// Megabytes kept altogether. Clear some files out to make room again.
    #[arg(long, default_value_t = 5120)]
    total_megabytes: u64,
    /// Uploads read at once. Each can take about 32 MB of memory.
    #[arg(long, default_value_t = 4)]
    max_uploads: usize,
    /// Seconds one upload may take.
    #[arg(long, default_value_t = 120)]
    upload_seconds: u64,
    /// Refuse what the proxy in front says arrived over plain HTTP.
    #[arg(long)]
    https_only: bool,
    /// Take the client address from X-Forwarded-For (only behind a proxy).
    #[arg(long)]
    trust_forwarded_for: bool,
    /// Take the client address from this header (only behind a tunnel that
    /// sets it, such as CF-Connecting-IP for Cloudflare Tunnel).
    #[arg(long, value_name = "HEADER")]
    client_ip_header: Option<String>,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Show something that arrived, as the words of a stranger.
    Read {
        /// The file.
        file: std::path::PathBuf,
        /// Show what it says, not only what kind of thing it is.
        #[arg(long)]
        words: bool,
        /// The first line to show.
        #[arg(long, default_value_t = 1)]
        from: usize,
        /// How many lines to show.
        #[arg(long, default_value_t = 200)]
        count: usize,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    if let Some(Command::Read { file, words, from, count }) = &args.command {
        let contents = String::from_utf8_lossy(&std::fs::read(file)?).into_owned();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        print!(
            "{}",
            match words {
                true => aim_report_endpoint::reader::words(&contents, *from, *count),
                false => aim_report_endpoint::reader::summary(&name, &contents),
            }
        );
        return Ok(());
    }
    let dir = args.dir.ok_or("--dir is needed to receive anything")?;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    std::fs::create_dir_all(&dir)?;
    let config = Config {
        dir,
        per_address: args.per_address,
        window: Duration::from_secs(3600),
        per_day: args.per_day,
        per_day_bytes: args.per_day_megabytes.saturating_mul(1024 * 1024),
        total_bytes: args.total_megabytes.saturating_mul(1024 * 1024),
        max_uploads: args.max_uploads,
        upload_time: Duration::from_secs(args.upload_seconds),
        https_only: args.https_only,
        trust_forwarded_for: args.trust_forwarded_for,
        client_ip_header: args.client_ip_header,
    };
    let addr = SocketAddr::new(args.bind, args.port);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "listening for reports and transcripts");
    axum::serve(listener, router(config).into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    Ok(())
}
