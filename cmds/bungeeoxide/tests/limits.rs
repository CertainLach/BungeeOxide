use std::io::{BufRead, BufReader, Lines};
use std::net::SocketAddr;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;

use anyhow::{Context, Result};
use bungeeoxide::{Config, serve};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

async fn start(config: Config) -> SocketAddr {
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let addr = listener.local_addr().unwrap();
	tokio::spawn(serve(listener, Arc::new(config)));
	addr
}

async fn closed(stream: &mut TcpStream) -> bool {
	matches!(stream.read(&mut [0; 16]).await, Ok(0) | Err(_))
}

async fn answers_ping(stream: &mut TcpStream) -> bool {
	let mut reply = [0];
	stream.write_all(&[0xfe]).await.is_ok()
		&& matches!(stream.read(&mut reply).await, Ok(1))
		&& reply == [0xff]
}

#[tokio::test(start_paused = true)]
async fn logins_have_a_deadline() -> Result<()> {
	let config = Config::default();
	let deadline = config.login_timeout;
	let addr = start(config).await;
	let unfinished: [&[u8]; 3] = [&[], &[100, 0, 47], &[2, 0, 30, 0]];
	for data in unfinished {
		let start = Instant::now();
		let mut stream = TcpStream::connect(addr).await?;
		stream.write_all(data).await?;
		assert!(closed(&mut stream).await);
		assert!(start.elapsed() >= deadline, "{data:?}");
		assert!(start.elapsed() < deadline * 2, "{data:?}");
	}
	Ok(())
}

#[tokio::test(start_paused = true)]
async fn large_packets_are_refused_before_login() -> Result<()> {
	let config = Config::default();
	let deadline = config.login_timeout;
	let addr = start(config).await;
	let start = Instant::now();
	let mut stream = TcpStream::connect(addr).await?;
	stream.write_all(&[0xff, 0xff, 0x7f]).await?;
	assert!(closed(&mut stream).await);
	assert!(start.elapsed() < deadline);
	Ok(())
}

#[tokio::test]
async fn unfinished_logins_are_limited_per_address() -> Result<()> {
	let addr = start(Config {
		max_pending_per_address: 2,
		..Config::default()
	})
	.await;
	let first = TcpStream::connect(addr).await?;
	let mut second = TcpStream::connect(addr).await?;
	assert!(closed(&mut TcpStream::connect(addr).await?).await);
	assert!(answers_ping(&mut second).await);
	drop((first, second));
	while !answers_ping(&mut TcpStream::connect(addr).await?).await {}
	Ok(())
}

struct Proxy {
	child: Child,
	log: Lines<BufReader<ChildStdout>>,
}

impl Proxy {
	fn logs(&mut self, text: &str) -> Result<String> {
		for line in &mut self.log {
			let line = line?;
			if line.contains(text) {
				return Ok(line);
			}
		}
		anyhow::bail!("the proxy stopped before logging {text:?}")
	}
}

impl Drop for Proxy {
	fn drop(&mut self) {
		let _ = self.child.kill();
		let _ = self.child.wait();
	}
}

#[tokio::test]
async fn running_out_of_files_does_not_stop_the_proxy() -> Result<()> {
	let addr = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
	let mut child = Command::new("sh")
		.args([
			"-c",
			"ulimit -n 24; exec \"$0\" --listen \"$1\" --server 127.0.0.1:1",
		])
		.args([env!("CARGO_BIN_EXE_bungeeoxide"), &addr.to_string()])
		.stdout(Stdio::piped())
		.spawn()?;
	let log = BufReader::new(child.stdout.take().context("piped")?).lines();
	let mut proxy = Proxy { child, log };
	proxy.logs("listening on")?;
	let mut idle = Vec::new();
	for _ in 0..40 {
		idle.push(TcpStream::connect(addr).await?);
	}
	proxy.logs("can't accept a connection")?;
	drop(idle);
	assert!(answers_ping(&mut TcpStream::connect(addr).await?).await);
	Ok(())
}
