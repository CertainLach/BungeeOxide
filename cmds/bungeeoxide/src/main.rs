use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bungeeoxide::{Config, serve, users};
use bungeeoxide_converter::{THREAD_STACK, Version};
use clap::Parser;
use tokio::net::TcpListener;

#[derive(Parser)]
struct Opts {
	/// Address to accept players on
	#[arg(long, default_value = "127.0.0.1:25577")]
	listen: String,
	/// Backend server (host:port), running with online-mode=false unless users have upstream accounts in --users
	#[arg(long)]
	server: String,
	/// Server list description, shown when the backend server does not answer the server list ping
	#[arg(long, default_value = "pds2 bridge")]
	motd: String,
	/// Seconds to reuse the backend's server list reply
	#[arg(long, default_value_t = 5.0)]
	status_cache: f64,
	/// Packets at or over this size are compressed towards the client
	#[arg(long, default_value_t = 256)]
	compression_threshold: usize,
	/// Minecraft version of the backend server
	#[arg(long, default_value = "1.8")]
	server_version: Version,
	/// Language files from `just languages`, to show translated text to old clients [default: target/minecraft-languages of the workspace, if present]
	#[arg(long)]
	languages: Option<PathBuf>,
	/// Connections accepted at the same time which have not finished logging in, 0 for no limit
	#[arg(long, default_value_t = 1024)]
	max_pending: usize,
	/// The same per address (per /64 for IPv6), raise it or set it to 0 behind a load balancer
	#[arg(long, default_value_t = 32)]
	max_pending_per_address: usize,
	/// TOML file listing users: the account each logs in upstream with, whether the session server has to verify them, whether they may /proxy-goto; unlisted players join offline without /proxy-goto
	#[arg(long)]
	users: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
	tokio::runtime::Builder::new_multi_thread()
		.enable_all()
		.thread_stack_size(THREAD_STACK)
		.build()?
		.block_on(run())
}

async fn run() -> anyhow::Result<()> {
	tracing_subscriber::fmt().without_time().init();
	let opts = Opts::parse();
	let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/minecraft-languages");
	match opts
		.languages
		.or_else(|| workspace.join("index.tsv").exists().then_some(workspace))
	{
		Some(dir) => {
			tracing::info!("translating text for old clients with {}", dir.display());
			bungeeoxide_converter::languages::load(dir);
		}
		None => tracing::info!(
			"no language files, old clients see translation keys (run just languages)"
		),
	}
	let users = match &opts.users {
		Some(path) => users::load(path)?,
		None => users::Users {
			endpoints: Default::default(),
			users: Vec::new(),
		},
	};
	let listener = TcpListener::bind(&opts.listen).await?;
	tracing::info!(
		"listening on {}, forwarding to {}",
		opts.listen,
		opts.server
	);
	serve(
		listener,
		Arc::new(Config {
			target: opts.server,
			motd: opts.motd,
			threshold: opts.compression_threshold,
			server_version: opts.server_version,
			endpoints: users.endpoints,
			users: users.users,
			status_cache: Duration::try_from_secs_f64(opts.status_cache)?,
			max_pending: opts.max_pending,
			max_pending_per_address: opts.max_pending_per_address,
			..Config::default()
		}),
	)
	.await
}
