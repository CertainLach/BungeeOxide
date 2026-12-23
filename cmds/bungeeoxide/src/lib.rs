use bungeeoxide_converter::Version;
use std::io::ErrorKind;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use bungeeoxide_authlib::Endpoints;
use bungeeoxide_converter::generated::convert::v26_3::{
	configuration_to_client_packet as config_c, configuration_to_server_packet as config_s,
	handshaking_to_server_packet as handshake, handshaking_to_server_packet_set_protocol,
	login_to_client_packet as login_c, login_to_server_packet as login_s,
	login_to_server_packet_login_acknowledged, login_to_server_packet_login_plugin_response,
	packet_common_cookie_response, packet_common_store_cookie, packet_common_transfer,
	play_to_client_packet as play_c, play_to_client_packet_login, play_to_client_packet_respawn,
	play_to_client_packet_start_configuration, play_to_client_packet_system_chat,
	play_to_client_spawn_info, play_to_server_packet as play_s,
	status_to_client_packet as status_c, status_to_server_packet as status_s,
};
use bungeeoxide_converter::generated::convert::{packet_name, v1_20_2};
use bungeeoxide_converter::pds::{self, Input, Output};
use bungeeoxide_converter::{
	CONFIGURATION, PROTOCOLS, Root, STACK_BUDGET, Session, convert, reachable, version_of,
};
use futures::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::codec::Framed;
use tracing::{debug, info, warn};

pub mod codec;
pub mod cookies;
pub mod exchange;
pub mod legacy;
pub mod online;
pub mod pending;
pub mod signing;
pub mod status;
pub mod users;

use codec::{Codec, read_varint};
use pending::{Pending, Slot};

pub type Conn = Framed<TcpStream, Codec>;

pub const PIVOT: Version = Version::V26_3;

pub const TRANSFERS: Version = Version::V1_20_5;

pub const KEY_EXCHANGE: Version = Version::V26_4;

const MAX_HOPS: usize = 4;

pub(crate) const LOGIN_LIMIT: usize = 1 << 16;

const READ_TIMEOUT: Duration = Duration::from_secs(30);

const ACCEPT_RETRY: Duration = Duration::from_secs(1);

const MAX_EARLY: usize = codec::MAX_PACKET;

const MAX_CONFIGURATION: usize = 8 * codec::MAX_PACKET;

const TRANSFERS_DISABLED: &str = "multiplayer.disconnect.transfers_disabled";

pub struct Config {
	pub target: String,
	pub motd: String,
	pub threshold: usize,
	pub server_version: Version,
	pub endpoints: Endpoints,
	pub users: Vec<users::User>,
	pub status_cache: Duration,
	pub status: status::Cache,
	pub login_timeout: Duration,
	pub max_pending: usize,
	pub max_pending_per_address: usize,
}

impl Default for Config {
	fn default() -> Self {
		Self {
			target: "127.0.0.1:25565".to_owned(),
			motd: "pds2 bridge".to_owned(),
			threshold: 256,
			server_version: Version::V1_8,
			endpoints: Endpoints::default(),
			users: Vec::new(),
			status_cache: Duration::from_secs(5),
			status: status::Cache::default(),
			login_timeout: Duration::from_secs(30),
			max_pending: 1024,
			max_pending_per_address: 32,
		}
	}
}

impl Config {
	pub fn user(&self, username: &str) -> users::User {
		users::find(&self.users, username)
	}
}

pub fn decode<T, E: std::fmt::Debug>(
	data: &[u8],
	de: fn(&mut Input<'_>) -> pds::Result<T, E>,
) -> Result<T> {
	pds::stack::budget(STACK_BUDGET, || de(&mut Input::new(data)))
		.map_err(|e| anyhow!("malformed packet: {e:?}"))
}

pub fn encode<T, E: std::fmt::Debug>(
	value: &T,
	ser: fn(&T, &mut Output) -> pds::Result<(), E>,
) -> Result<Vec<u8>> {
	let mut out = Output::new();
	pds::stack::budget(STACK_BUDGET, || ser(value, &mut out))
		.map_err(|e| anyhow!("can't encode packet: {e:?}"))?;
	Ok(out.into_inner())
}

pub fn packet_id(data: &[u8]) -> Option<i32> {
	read_varint(data).map(|(id, _)| id)
}

pub async fn next(conn: &mut Conn) -> Result<Vec<u8>> {
	tokio::time::timeout(READ_TIMEOUT, conn.next())
		.await
		.map_err(|_| anyhow!("nothing received within {READ_TIMEOUT:?}"))?
		.ok_or_else(|| anyhow!("connection closed"))?
		.context("reading a packet")
}

pub fn protocol_of(version: Version) -> Option<i32> {
	PROTOCOLS
		.iter()
		.filter(|(_, v)| *v == version)
		.map(|(p, _)| *p)
		.max()
}

pub fn client_version(protocol: i32, server: Version) -> Option<Version> {
	version_of(protocol).filter(|v| reachable(server, *v))
}

pub fn reach(server: Version) -> (Version, Version) {
	let reach = |v: &&Version| reachable(server, **v);
	let low = Version::ALL.iter().find(reach).copied().unwrap_or(server);
	let high = Version::ALL
		.iter()
		.rev()
		.find(reach)
		.copied()
		.unwrap_or(server);
	(low, high)
}

pub fn text_tag(text: &str) -> bungeeoxide_nbt::Tag {
	bungeeoxide_nbt::Tag::new(bungeeoxide_nbt::json::text_to_nbt(
		&serde_json::json!({ "text": text }),
	))
}

pub fn chat_text(text: &str) -> Result<Vec<u8>> {
	encode(
		&play_c::Ty::SystemChat(play_to_client_packet_system_chat::Ty {
			content: text_tag(text),
			is_action_bar: false,
		}),
		play_c::serialize,
	)
}

pub fn login_kick(reason: &str) -> Result<Vec<u8>> {
	let reason = serde_json::json!({ "text": reason }).to_string();
	encode(&login_c::Ty::Disconnect(reason), login_c::serialize)
}

pub(crate) fn split_target(target: &str) -> Result<(String, u16)> {
	let (host, port) = target
		.rsplit_once(':')
		.ok_or_else(|| anyhow!("{target:?} should be host:port"))?;
	let host = host
		.strip_prefix('[')
		.and_then(|h| h.strip_suffix(']'))
		.unwrap_or(host);
	Ok((host.to_owned(), port.parse().context("bad port")?))
}

fn join_target(host: &str, port: i32) -> String {
	match host.contains(':') {
		true => format!("[{host}]:{port}"),
		false => format!("{host}:{port}"),
	}
}

fn dimension_types() -> &'static [String] {
	static TYPES: OnceLock<Vec<String>> = OnceLock::new();
	TYPES.get_or_init(|| {
		bungeeoxide_converter::registry::synced::vanilla(PIVOT)
			.iter()
			.find(|r| r.id == "minecraft:dimension_type")
			.map(|r| {
				r.entries
					.iter()
					.map(|(key, _)| key.clone())
					.collect::<Vec<_>>()
			})
			.unwrap_or_else(|| {
				[
					"minecraft:overworld",
					"minecraft:overworld_caves",
					"minecraft:the_end",
					"minecraft:the_nether",
				]
				.map(str::to_owned)
				.to_vec()
			})
	})
}

fn elsewhere(world: &play_to_client_spawn_info::Ty) -> (i32, String) {
	let types = dimension_types();
	let current = usize::try_from(world.dimension)
		.ok()
		.and_then(|i| types.get(i));
	[
		"minecraft:the_nether",
		"minecraft:overworld",
		"minecraft:the_end",
	]
	.iter()
	.filter(|name| current.map(String::as_str) != Some(**name) && world.name != **name)
	.find_map(|name| {
		Some((
			types.iter().position(|t| t == name)? as i32,
			(*name).to_owned(),
		))
	})
	.unwrap_or_else(|| (world.dimension, "pds2:elsewhere".to_owned()))
}

pub fn trick(login: &play_to_client_packet_login::Ty, cv: Version) -> Result<Vec<Vec<u8>>> {
	let mut cx = Session::new();
	cx.set_versions(PIVOT, cv);
	let mut down = |data: Vec<u8>| -> Result<Vec<Vec<u8>>> {
		match cv == PIVOT {
			true => Ok(vec![data]),
			false => convert(Root::PlayToClient, PIVOT, cv, &data, &mut cx)
				.map_err(|e| anyhow!("{PIVOT} -> {}: {e}", cv)),
		}
	};
	down(encode(
		&play_c::Ty::Login(login.clone()),
		play_c::serialize,
	)?)?;
	let mut out = Vec::new();
	for respawn in respawns(&login.world_state) {
		out.extend(down(encode(
			&play_c::Ty::Respawn(respawn),
			play_c::serialize,
		)?)?);
	}
	Ok(out)
}

pub fn respawns(world: &play_to_client_spawn_info::Ty) -> [play_to_client_packet_respawn::Ty; 2] {
	let (dimension, name) = elsewhere(world);
	let bounce = play_to_client_spawn_info::Ty {
		dimension,
		name,
		death: None,
		..world.clone()
	};
	[bounce, world.clone()].map(|w| play_to_client_packet_respawn::Ty {
		world_state: w,
		copy_metadata: 0,
	})
}

enum Caught {
	Pass(Vec<u8>),
	Done,
	Transfer(String),
}

enum Common {
	Store(packet_common_store_cookie::Ty),
	Request(String),
	Transfer(packet_common_transfer::Ty),
}

fn common(root: Root, packet: &[u8]) -> Result<Option<Common>> {
	Ok(match root {
		Root::ConfigurationToClient => match decode(packet, config_c::deserialize)? {
			config_c::Ty::StoreCookie(c) => Some(Common::Store(c)),
			config_c::Ty::CookieRequest(key) => Some(Common::Request(key)),
			config_c::Ty::Transfer(t) => Some(Common::Transfer(t)),
			_ => None,
		},
		Root::PlayToClient => match decode(packet, |input| play_c::deserialize(input))? {
			play_c::Ty::StoreCookie(c) => Some(Common::Store(c)),
			play_c::Ty::CookieRequest(key) => Some(Common::Request(key)),
			play_c::Ty::Transfer(t) => Some(Common::Transfer(t)),
			_ => None,
		},
		_ => None,
	})
}

pub struct Proxy {
	pub client: Conn,
	pub server: Option<Conn>,
	pub cv: Version,
	pub sv: Version,
	pub target: String,
	pub cookies: cookies::Jar,
	cx: Session,
	online: online::Online,
	trail: Vec<String>,
	configuration_limit: usize,
}

impl Proxy {
	pub(crate) fn new(
		client: Conn,
		cv: Version,
		sv: Version,
		target: &str,
		online: online::Online,
	) -> Self {
		let mut cx = Session::new();
		cx.set_versions(sv, cv);
		Self {
			client,
			server: None,
			cv,
			sv,
			target: target.to_owned(),
			cookies: cookies::Jar::default(),
			cx,
			online,
			trail: Vec::new(),
			configuration_limit: MAX_CONFIGURATION,
		}
	}

	fn count_configuration(&self, received: &mut usize, data: &[u8]) -> Result<()> {
		*received += data.len();
		if *received > self.configuration_limit {
			bail!(
				"{} sent more than {} bytes of configuration",
				self.target,
				self.configuration_limit
			);
		}
		Ok(())
	}

	async fn read_server(&mut self, root: Root) -> Result<Vec<u8>> {
		let sv = self.sv;
		let read = next(self.server()?).await;
		let data = read.map_err(|e| {
			anyhow!(
				"{e:#} after {}",
				if self.trail.is_empty() {
					"nothing".to_owned()
				} else {
					self.trail.join(", ")
				}
			)
		})?;
		let name = packet_name(root, sv, &data).map_or_else(
			|| format!("{root:?} {:#04x}", packet_id(&data).unwrap_or(-1)),
			|n| format!("{root:?} {n}"),
		);
		if self.trail.len() >= 16 {
			self.trail.remove(0);
		}
		self.trail.push(name);
		Ok(data)
	}

	fn convert(&mut self, root: Root, from: Version, to: Version, data: Vec<u8>) -> Vec<Vec<u8>> {
		if from == to {
			return vec![data];
		}
		match convert(root, from, to, &data, &mut self.cx) {
			Ok(packets) => packets,
			Err(e) => {
				warn!(
					"{root:?} packet {:#04x} {} -> {}: {e}",
					packet_id(&data).unwrap_or(-1),
					from,
					to
				);
				vec![]
			}
		}
	}

	async fn deliver(&mut self, root: Root, from: Version, data: Vec<u8>) -> Result<()> {
		if from == self.sv {
			self.online.observe(root, &data);
		}
		let to = if root.to_client() { self.cv } else { self.sv };
		if !root.to_client() && self.server.is_none() {
			return Ok(());
		}
		let packets = self.convert(root, from, to, data);
		let packets = self.online.sign(root, packets);
		let conn = if root.to_client() {
			&mut self.client
		} else {
			self.server.as_mut().expect("checked above")
		};
		for p in packets {
			conn.feed(p).await?;
		}
		conn.flush().await?;
		Ok(())
	}

	pub async fn send(&mut self, root: Root, from: Version, data: Vec<u8>) -> Result<()> {
		self.deliver(root, from, data).await?;
		self.drain().await
	}

	async fn drain(&mut self) -> Result<()> {
		loop {
			let outgoing = self.cx.take_outgoing();
			if outgoing.is_empty() {
				return Ok(());
			}
			for o in outgoing {
				self.deliver(o.root, o.version, o.data).await?;
			}
		}
	}

	pub async fn to_client(&mut self, from: Version, data: Vec<u8>) -> Result<()> {
		self.send(Root::PlayToClient, from, data).await
	}

	fn server(&mut self) -> Result<&mut Conn> {
		self.server
			.as_mut()
			.ok_or_else(|| anyhow!("no server connection"))
	}

	fn at_pivot(&self, root: Root, from: Version, data: &[u8]) -> Vec<Vec<u8>> {
		if from == PIVOT {
			return vec![data.to_vec()];
		}
		convert(root, from, PIVOT, data, &mut Session::new()).unwrap_or_default()
	}

	async fn expect_client(&mut self, root: Root, name: &str) -> Result<()> {
		loop {
			let data = next(&mut self.client).await?;
			if packet_name(root, self.cv, &data) == Some(name) {
				return Ok(());
			}
		}
	}

	async fn answer_cookie(&mut self, root: Root, key: String) -> Result<()> {
		let value = self.cookies.get(&key);
		info!(
			"{} asks for cookie {key}, {}",
			self.target,
			if value.is_some() {
				"sending it"
			} else {
				"none stored"
			}
		);
		let response = packet_common_cookie_response::Ty { key, value };
		let data = match root {
			Root::LoginToServer => {
				encode(&login_s::Ty::CookieResponse(response), login_s::serialize)?
			}
			Root::ConfigurationToServer => {
				encode(&config_s::Ty::CookieResponse(response), config_s::serialize)?
			}
			_ => encode(&play_s::Ty::CookieResponse(response), play_s::serialize)?,
		};
		self.send(root, PIVOT, data).await
	}

	async fn catch(&mut self, root: Root, data: Vec<u8>) -> Result<Caught> {
		if self.sv < TRANSFERS {
			return Ok(Caught::Pass(data));
		}
		let Some("store_cookie" | "cookie_request" | "transfer") =
			packet_name(root, self.sv, &data)
		else {
			return Ok(Caught::Pass(data));
		};
		let reply = match root {
			Root::ConfigurationToClient => Root::ConfigurationToServer,
			_ => Root::PlayToServer,
		};
		for packet in self.at_pivot(root, self.sv, &data) {
			match common(root, &packet)? {
				Some(Common::Store(cookie)) => {
					match self.cookies.store(&cookie.key, cookie.value) {
						Ok(()) => info!("{} stores cookie {}", self.target, cookie.key),
						Err(e) => warn!("ignored a cookie from {}: {e}", self.target),
					}
				}
				Some(Common::Request(key)) => self.answer_cookie(reply, key).await?,
				Some(Common::Transfer(t)) => {
					return Ok(Caught::Transfer(join_target(&t.host, t.port)));
				}
				None => {}
			}
		}
		Ok(Caught::Done)
	}

	async fn connect(&mut self, username: &str, transfer: bool) -> Result<()> {
		let target = self.target.clone();
		let (host, port) = split_target(&target)?;
		self.online.prepare(self.sv).await?;
		if legacy::is_legacy(self.sv) {
			self.server = Some(legacy::connect(&target, &host, port, self.sv, username).await?);
			return Ok(());
		}
		let stream = TcpStream::connect(&target)
			.await
			.with_context(|| format!("connecting to {target}"))?;
		stream.set_nodelay(true)?;
		self.server = Some(Framed::new(stream, Codec::default()));
		let protocol =
			protocol_of(self.sv).ok_or_else(|| anyhow!("no protocol number for {}", self.sv))?;
		let hs = handshake::Ty::SetProtocol(handshaking_to_server_packet_set_protocol::Ty {
			protocol_version: protocol,
			server_host: host,
			server_port: port,
			next_state: if transfer && self.sv >= TRANSFERS {
				3
			} else {
				2
			},
		});
		self.server()?
			.send(encode(&hs, handshake::serialize)?)
			.await?;
		let (from, start) = self.online.login_start(self.sv, username)?;
		self.send(Root::LoginToServer, from, start).await?;
		loop {
			let data = self.read_server(Root::LoginToClient).await?;
			if self.sv >= KEY_EXCHANGE
				&& online::key_exchange(self, &data, protocol, username).await?
			{
				continue;
			}
			let packets = self.convert(Root::LoginToClient, self.sv, PIVOT, data);
			self.drain().await?;
			let mut joined = false;
			for p in packets {
				match decode(&p, login_c::deserialize)? {
					login_c::Ty::Compress(t) => {
						self.server()?.codec_mut().threshold = usize::try_from(t).ok()
					}
					login_c::Ty::Success(profile) => {
						self.online.joined(self.sv, &profile);
						if self.sv >= CONFIGURATION {
							let ack = login_s::Ty::LoginAcknowledged(
								login_to_server_packet_login_acknowledged::Ty {},
							);
							self.send(
								Root::LoginToServer,
								PIVOT,
								encode(&ack, login_s::serialize)?,
							)
							.await?;
						}
						joined = true;
					}
					login_c::Ty::Disconnect(reason) if reason.contains(TRANSFERS_DISABLED) => {
						bail!("{target} does not accept transfers (accepts-transfers=false)")
					}
					login_c::Ty::Disconnect(reason) => {
						bail!(
							"server refused the login: {}",
							bungeeoxide_converter::custom::localize::legacy(&reason)
						)
					}
					login_c::Ty::EncryptionBegin(request) => {
						online::encrypt(self, request, username).await?
					}
					login_c::Ty::LoginPluginRequest(request) => {
						let response = login_s::Ty::LoginPluginResponse(
							login_to_server_packet_login_plugin_response::Ty {
								message_id: request.message_id,
								data: None,
							},
						);
						self.send(
							Root::LoginToServer,
							PIVOT,
							encode(&response, login_s::serialize)?,
						)
						.await?;
					}
					login_c::Ty::CookieRequest(key) => {
						self.answer_cookie(Root::LoginToServer, key).await?
					}
					login_c::Ty::Default(id) => bail!("unexpected login packet {id}"),
				}
			}
			if joined {
				return Ok(());
			}
		}
	}

	async fn reconnect(
		&mut self,
		target: &str,
		version: Option<Version>,
		username: &str,
		transfer: bool,
	) -> Result<()> {
		let sv = match version {
			Some(v) => v,
			None => match status::probe(target, self.sv).await {
				Ok(v) => v,
				Err(e) => {
					warn!(
						"can't tell which version {target} runs, trying {}: {e:#}",
						self.sv
					);
					self.sv
				}
			},
		};
		if !reachable(sv, self.cv) {
			bail!(
				"{target} runs {}, which {} clients can't reach",
				sv,
				self.cv
			);
		}
		self.server = None;
		self.sv = sv;
		self.target = target.to_owned();
		self.cx = Session::new();
		self.cx.set_versions(sv, self.cv);
		self.trail.clear();
		self.connect(username, transfer).await
	}

	async fn answer_configuration(&mut self) -> Result<Option<String>> {
		let base = CONFIGURATION;
		use v1_20_2::configuration_to_server_packet::Ty as S;
		let settings = S::Settings(v1_20_2::configuration_to_server_packet_settings::Ty {
			locale: "en_us".to_owned(),
			view_distance: 8,
			chat_flags: 0,
			chat_colors: true,
			skin_parts: 0x7f,
			main_hand: 1,
			enable_text_filtering: false,
			enable_server_listing: true,
		});
		let mut brand = vec![7];
		brand.extend_from_slice(b"vanilla");
		let brand = S::CustomPayload(v1_20_2::configuration_to_server_packet_custom_payload::Ty {
			channel: "minecraft:brand".to_owned(),
			data: brand,
		});
		for p in [brand, settings] {
			self.send(
				Root::ConfigurationToServer,
				base,
				encode(&p, v1_20_2::configuration_to_server_packet::serialize)?,
			)
			.await?;
		}
		let mut received = 0;
		loop {
			let data = self.read_server(Root::ConfigurationToClient).await?;
			self.count_configuration(&mut received, &data)?;
			let data = match self.catch(Root::ConfigurationToClient, data).await? {
				Caught::Pass(data) => data,
				Caught::Done => continue,
				Caught::Transfer(target) => return Ok(Some(target)),
			};
			let name = packet_name(Root::ConfigurationToClient, self.sv, &data);
			if name == Some("disconnect") {
				for p in self.at_pivot(Root::ConfigurationToClient, self.sv, &data) {
					if let config_c::Ty::Disconnect(reason) = decode(&p, config_c::deserialize)? {
						let reason =
							bungeeoxide_nbt::json::text_from_nbt(&reason.value).to_string();
						bail!(
							"the server disconnected: {}",
							bungeeoxide_converter::custom::localize::legacy(&reason)
						);
					}
				}
			}
			for p in self.convert(Root::ConfigurationToClient, self.sv, base, data) {
				let replies =
					bungeeoxide_converter::custom::configuration_capture_1_20_2(&mut self.cx, &p)
						.map_err(|e| anyhow!("configuration from the server: {e}"))?;
				for reply in replies {
					self.send(Root::ConfigurationToServer, base, reply).await?;
				}
			}
			self.drain().await?;
			if name == Some("finish_configuration") {
				return Ok(None);
			}
		}
	}

	async fn relay_configuration(&mut self) -> Result<Option<String>> {
		let (mut server_done, mut client_done) = (false, false);
		let mut received = 0;
		while !(server_done && client_done) {
			tokio::select! {
				data = next(self.server.as_mut().expect("connected")), if !server_done => {
					let data = data?;
					self.count_configuration(&mut received, &data)?;
					let data = match self.catch(Root::ConfigurationToClient, data).await? {
						Caught::Pass(data) => data,
						Caught::Done => continue,
						Caught::Transfer(target) => return Ok(Some(target)),
					};
					let name = packet_name(Root::ConfigurationToClient, self.sv, &data);
					server_done = name == Some("finish_configuration");
					self.send(Root::ConfigurationToClient, self.sv, data).await?;
				}
				data = next(&mut self.client), if !client_done => {
					let data = data?;
					client_done = packet_name(Root::ConfigurationToServer, self.cv, &data) == Some("finish_configuration");
					self.send(Root::ConfigurationToServer, self.cv, data).await?;
				}
			}
		}
		Ok(None)
	}

	async fn configure(&mut self, modern_client: bool, username: &str) -> Result<()> {
		let mut hops = 0;
		loop {
			let next = match (modern_client, self.sv >= CONFIGURATION) {
				(true, true) => self.relay_configuration().await?,
				(false, true) => self.answer_configuration().await?,
				_ => None,
			};
			let Some(target) = next else { return Ok(()) };
			hops += 1;
			if hops > MAX_HOPS {
				bail!("{target} is transfer number {hops} in a row");
			}
			info!("{username} is transferred to {target} while configuring");
			self.reconnect(&target, None, username, true).await?;
		}
	}

	async fn configure_client(&mut self) -> Result<()> {
		let base = CONFIGURATION;
		let packets = bungeeoxide_converter::configuration_packets(&mut self.cx)
			.map_err(|e| anyhow!("configuring {}: {e}", self.cv))?;
		for p in packets {
			self.send(Root::ConfigurationToClient, base, p).await?;
		}
		self.expect_client(Root::ConfigurationToServer, "finish_configuration")
			.await
	}

	async fn await_join(&mut self) -> Result<(Vec<u8>, Vec<Vec<u8>>)> {
		let mut early = Vec::new();
		let mut bytes = 0;
		loop {
			let data = self.read_server(Root::PlayToClient).await?;
			if packet_name(Root::PlayToClient, self.sv, &data) == Some("login") {
				return Ok((data, early));
			}
			bytes += data.len();
			if bytes > MAX_EARLY {
				bail!(
					"{} sent {bytes} bytes before the join game packet",
					self.target
				);
			}
			early.push(data);
		}
	}

	async fn say(&mut self, text: &str) -> Result<()> {
		self.to_client(PIVOT, chat_text(text)?).await
	}

	fn join_at_pivot(&self, join: &[u8]) -> Result<play_to_client_packet_login::Ty> {
		for p in self.at_pivot(Root::PlayToClient, self.sv, join) {
			if let play_c::Ty::Login(login) = decode(&p, |input| play_c::deserialize(input))? {
				return Ok(login);
			}
		}
		bail!("the new server's join game does not convert to {PIVOT}")
	}

	async fn enter(&mut self, join: Vec<u8>, early: Vec<Vec<u8>>, bounce: bool) -> Result<()> {
		let respawns = match bounce {
			true => trick(&self.join_at_pivot(&join)?, self.cv)?,
			false => Vec::new(),
		};
		if self.cv >= CONFIGURATION && self.sv < CONFIGURATION {
			let held = self.convert(Root::PlayToClient, self.sv, self.cv, join);
			self.configure_client().await?;
			for packet in held {
				self.client.feed(packet).await?;
			}
			self.client.flush().await?;
		} else {
			self.to_client(self.sv, join).await?;
		}
		for packet in respawns {
			self.client.feed(packet).await?;
		}
		self.client.flush().await?;
		for data in early {
			self.to_client(self.sv, data).await?;
		}
		Ok(())
	}

	async fn reconfigure_client(&mut self) -> Result<()> {
		let start =
			play_c::Ty::StartConfiguration(play_to_client_packet_start_configuration::Ty {});
		self.to_client(PIVOT, encode(&start, play_c::serialize)?)
			.await?;
		self.expect_client(Root::PlayToServer, "configuration_acknowledged")
			.await
	}

	async fn switch_server(
		&mut self,
		target: &str,
		version: Option<Version>,
		username: &str,
		transfer: bool,
	) -> Result<(), Switch> {
		let server = self.server.take();
		let chat = self.online.chat.take();
		let (sv, previous) = (self.sv, self.target.clone());
		let cx = std::mem::take(&mut self.cx);
		let modern_client = self.cv >= CONFIGURATION;
		let ready = async {
			self.reconnect(target, version, username, transfer).await?;
			if modern_client {
				return Ok(None);
			}
			self.configure(false, username).await?;
			self.await_join().await.map(Some)
		}
		.await;
		let joined = match ready {
			Ok(joined) => joined,
			Err(e) => {
				self.server = server;
				self.online.chat = chat;
				self.sv = sv;
				self.target = previous;
				self.cx = cx;
				self.trail.clear();
				return Err(Switch::Stayed(e));
			}
		};
		drop(server);
		let entered = async {
			let (join, early) = match joined {
				Some(joined) => joined,
				None => {
					self.reconfigure_client().await?;
					self.configure(true, username).await?;
					self.await_join().await?
				}
			};
			self.enter(join, early, true).await
		}
		.await;
		if let Err(e) = entered {
			if modern_client {
				let reason = format!("can't move to {target}: {e:#}");
				let kick = encode(
					&config_c::Ty::Disconnect(text_tag(&reason)),
					config_c::serialize,
				)
				.map_err(Switch::Lost)?;
				let _ = self.send(Root::ConfigurationToClient, PIVOT, kick).await;
			}
			return Err(Switch::Lost(e));
		}
		Ok(())
	}
}

enum Switch {
	Stayed(anyhow::Error),
	Lost(anyhow::Error),
}

#[derive(Debug, PartialEq)]
enum Command {
	Ping,
	Goto(String, Option<Version>),
	Unknown(String),
}

fn command_of(cv: Version, data: &[u8]) -> Result<Option<Command>> {
	let Some("chat" | "chat_message" | "chat_command" | "chat_command_signed") =
		packet_name(Root::PlayToServer, cv, data)
	else {
		return Ok(None);
	};
	let packets = match cv == PIVOT {
		true => vec![data.to_vec()],
		false => {
			convert(Root::PlayToServer, cv, PIVOT, data, &mut Session::new()).unwrap_or_default()
		}
	};
	for p in packets {
		let line = match decode(&p, play_s::deserialize)? {
			play_s::Ty::ChatCommand(command) => command,
			play_s::Ty::ChatCommandSigned(signed) => signed.command,
			play_s::Ty::ChatMessage(message) => match message.message.strip_prefix('/') {
				Some(command) => command.to_owned(),
				None => continue,
			},
			_ => continue,
		};
		let Some(rest) = line.strip_prefix("proxy-") else {
			continue;
		};
		let words: Vec<&str> = rest.split_whitespace().collect();
		return Ok(Some(match words.as_slice() {
			["ping", ..] => Command::Ping,
			["goto", target] => Command::Goto((*target).to_owned(), None),
			["goto", target, version] => match Version::of(version) {
				Some(v) => Command::Goto((*target).to_owned(), Some(v)),
				None => Command::Unknown(format!("/{line} (unknown version {version})")),
			},
			_ => Command::Unknown(format!("/{line}")),
		}));
	}
	Ok(None)
}

pub async fn serve(listener: TcpListener, config: Arc<Config>) -> Result<()> {
	legacy::warm_up().await;
	let pending = Pending::new(config.max_pending, config.max_pending_per_address);
	loop {
		let (stream, peer) = match listener.accept().await {
			Ok(accepted) => accepted,
			Err(e) => {
				warn!("can't accept a connection: {e}");
				if !matches!(
					e.kind(),
					ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset
				) {
					tokio::time::sleep(ACCEPT_RETRY).await;
				}
				continue;
			}
		};
		let Some(slot) = pending.admit(peer.ip()) else {
			debug!("{peer}: too many unfinished logins");
			continue;
		};
		let config = config.clone();
		tokio::spawn(async move {
			if let Err(e) = handle(stream, &config, slot).await {
				warn!("{peer}: {e:#}");
			}
		});
	}
}

async fn handle(stream: TcpStream, config: &Config, slot: Slot) -> Result<()> {
	stream.set_nodelay(true)?;
	let player = tokio::time::timeout(config.login_timeout, greet(stream, config))
		.await
		.map_err(|_| anyhow!("not logged in within {:?}", config.login_timeout))??;
	drop(slot);
	match player {
		Some(player) => player.play(config).await,
		None => Ok(()),
	}
}

async fn greet(stream: TcpStream, config: &Config) -> Result<Option<Player>> {
	let mut first = [0u8; 1];
	if stream.peek(&mut first).await? == 1 && matches!(first[0], 0xfe | 0x02) {
		return legacy::handle(stream, config, first[0]).await;
	}
	let codec = Codec {
		limit: Some(LOGIN_LIMIT),
		..Codec::default()
	};
	let mut client = Framed::new(stream, codec);
	let handshake::Ty::SetProtocol(hs) = decode(&next(&mut client).await?, handshake::deserialize)?
	else {
		bail!("expected a handshake");
	};
	match hs.next_state {
		1 => status(client, config, hs.protocol_version)
			.await
			.map(|()| None),
		2 | 3 => login(client, config, hs).await.map(Some),
		n => bail!("unknown next state {n}"),
	}
}

pub(crate) struct Player {
	pub proxy: Proxy,
	pub username: String,
	pub allow_goto: bool,
}

impl Player {
	async fn play(self, config: &Config) -> Result<()> {
		let Player {
			proxy: mut p,
			username,
			allow_goto,
		} = self;
		p.client.codec_mut().limit = None;
		let (join, early) = join_upstream(&mut p, config, &username).await?;
		p.enter(join, early, false).await?;
		relay(p, &username, allow_goto).await
	}
}

async fn status(mut client: Conn, config: &Config, protocol: i32) -> Result<()> {
	let mut answered = false;
	loop {
		match decode(&next(&mut client).await?, status_s::deserialize)? {
			status_s::Ty::PingStart(_) if answered => bail!("asked for the status twice"),
			status_s::Ty::PingStart(_) => {
				answered = true;
				let upstream = status::upstream(config).await;
				let info = status::netty_reply(config, upstream.as_deref(), protocol)?;
				client
					.send(encode(
						&status_c::Ty::ServerInfo(info),
						status_c::serialize,
					)?)
					.await?;
			}
			status_s::Ty::Ping(time) => {
				client
					.send(encode(&status_c::Ty::Ping(time), status_c::serialize)?)
					.await?;
				return Ok(());
			}
			status_s::Ty::Default(id) => bail!("unexpected status packet {id}"),
		}
	}
}

async fn join_upstream(
	p: &mut Proxy,
	config: &Config,
	username: &str,
) -> Result<(Vec<u8>, Vec<Vec<u8>>)> {
	p.configure(p.cv >= CONFIGURATION, username).await?;
	let (join, early) = p.await_join().await?;
	info!("{username} joined {} ({}) with {}", p.target, p.sv, p.cv);
	if p.target != config.target {
		info!(
			"{username} was transferred from {} on the way",
			config.target
		);
	}
	Ok((join, early))
}

async fn login(
	mut client: Conn,
	config: &Config,
	hs: handshaking_to_server_packet_set_protocol::Ty,
) -> Result<Player> {
	let sv = config.server_version;
	let start = next(&mut client).await?;
	let Some(cv) = client_version(hs.protocol_version, sv) else {
		let (low, high) = reach(sv);
		let reason = format!(
			"this proxy speaks {low} to {high}, not protocol {}",
			hs.protocol_version
		);
		client.send(login_kick(&reason)?).await?;
		bail!("{reason}");
	};
	let mut p = Proxy::new(client, cv, sv, &config.target, online::Online::default());
	let mut player = None;
	for data in p.convert(Root::LoginToServer, cv, PIVOT, start) {
		if let login_s::Ty::LoginStart(start) = decode(&data, login_s::deserialize)? {
			player = Some(start);
		}
	}
	let player = player.ok_or_else(|| anyhow!("expected login start"))?;
	let username = player.username;
	let claimed = Some(player.player_uuid).filter(|uuid| *uuid != 0);
	let user = config.user(&username);
	let admitted = match user.downstream {
		true => online::authenticate(&mut p, &config.endpoints, &username, hs.protocol_version)
			.await
			.and_then(|profile| user.admit(Some(profile.id))),
		false => user.admit(claimed),
	};
	if let Err(e) = admitted {
		p.send(Root::LoginToClient, PIVOT, login_kick(&format!("{e:#}"))?)
			.await?;
		return Err(e.context(format!("{username} was not let in")));
	}
	p.online = online::Online::new(user.upstream.clone(), &username);
	if let Err(e) = p.connect(&username, false).await {
		p.send(
			Root::LoginToClient,
			PIVOT,
			login_kick(&format!("can't join the server: {e:#}"))?,
		)
		.await?;
		return Err(e);
	}
	let threshold = config.threshold;
	if cv >= Version::V1_8 {
		let compress = encode(&login_c::Ty::Compress(threshold as i32), login_c::serialize)?;
		p.send(Root::LoginToClient, PIVOT, compress).await?;
		if cv < KEY_EXCHANGE {
			p.client.codec_mut().threshold = Some(threshold);
		}
	}
	let success = p.online.success(&username);
	p.send(
		Root::LoginToClient,
		PIVOT,
		encode(&login_c::Ty::Success(success), login_c::serialize)?,
	)
	.await?;
	if cv >= CONFIGURATION {
		p.expect_client(Root::LoginToServer, "login_acknowledged")
			.await?;
	}
	if cv >= KEY_EXCHANGE {
		p.client.codec_mut().threshold = Some(threshold);
	}
	Ok(Player {
		proxy: p,
		username,
		allow_goto: user.allow_goto,
	})
}

async fn moved(
	p: &mut Proxy,
	outcome: Result<(), Switch>,
	username: &str,
	target: &str,
	transfer: bool,
) -> Result<()> {
	let how = if transfer { "transfer" } else { "move" };
	match outcome {
		Ok(()) => {
			info!("{username} made the {how} to {target} ({})", p.sv);
			Ok(())
		}
		Err(Switch::Stayed(e)) => {
			warn!(
				"{username} stays on {}, the {how} to {target} failed: {e:#}",
				p.target
			);
			p.say(&format!("can't {how} to {target}: {e:#}")).await
		}
		Err(Switch::Lost(e)) => {
			Err(e.context(format!("{username} was lost on the {how} to {target}")))
		}
	}
}

async fn relay(mut p: Proxy, username: &str, allow_goto: bool) -> Result<()> {
	loop {
		tokio::select! {
			from_client = p.client.next() => {
				let Some(data) = from_client else {
					info!("{username} left");
					return Ok(());
				};
				let data = data?;
				match command_of(p.cv, &data)? {
					None => {
						let cv = p.cv;
						p.send(Root::PlayToServer, cv, data).await?
					}
					Some(Command::Ping) => p.say("Pong").await?,
					Some(Command::Unknown(message)) => p.say(&format!("unknown proxy command: {message}")).await?,
					Some(Command::Goto(..)) if !allow_goto => p.say("you may not use /proxy-goto").await?,
					Some(Command::Goto(target, version)) => {
						let outcome = p.switch_server(&target, version, username, false).await;
						moved(&mut p, outcome, username, &target, false).await?
					}
				}
			}
			from_server = p.server.as_mut().expect("connected").next() => {
				let Some(data) = from_server else {
					let kick = play_c::Ty::KickDisconnect(text_tag("the server closed the connection"));
					p.to_client(PIVOT, encode(&kick, play_c::serialize)?).await?;
					return Ok(());
				};
				match p.catch(Root::PlayToClient, data?).await? {
					Caught::Pass(data) => {
						let sv = p.sv;
						p.to_client(sv, data).await?
					}
					Caught::Done => {}
					Caught::Transfer(target) => {
						let outcome = p.switch_server(&target, None, username, true).await;
						moved(&mut p, outcome, username, &target, true).await?
					}
				}
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	async fn pair() -> Result<(Conn, Conn)> {
		let listener = TcpListener::bind("127.0.0.1:0").await?;
		let ours = TcpStream::connect(listener.local_addr()?).await?;
		let (theirs, _) = listener.accept().await?;
		let framed = |stream| Framed::new(stream, Codec::default());
		Ok((framed(ours), framed(theirs)))
	}

	async fn phase(p: &mut Proxy, client: &mut Conn, server: &mut Conn, size: usize) -> Result<()> {
		let payload = v1_20_2::configuration_to_client_packet::Ty::CustomPayload(
			v1_20_2::configuration_to_client_packet_custom_payload::Ty {
				channel: "a:b".to_owned(),
				data: vec![0; size],
			},
		);
		let to_client = v1_20_2::configuration_to_client_packet::serialize;
		server.send(encode(&payload, to_client)?).await?;
		let finish = v1_20_2::configuration_to_client_packet::Ty::FinishConfiguration(
			v1_20_2::configuration_to_client_packet_finish_configuration::Ty {},
		);
		server.send(encode(&finish, to_client)?).await?;
		let finish = v1_20_2::configuration_to_server_packet::Ty::FinishConfiguration(
			v1_20_2::configuration_to_server_packet_finish_configuration::Ty {},
		);
		client
			.send(encode(
				&finish,
				v1_20_2::configuration_to_server_packet::serialize,
			)?)
			.await?;
		p.configure(true, "tester").await
	}

	#[tokio::test]
	async fn each_configuration_phase_has_its_own_limit() -> Result<()> {
		let version = Version::V1_20_2;
		let (ours, mut client) = pair().await?;
		let online = online::Online::default();
		let mut p = Proxy::new(ours, version, version, "backend", online);
		let (ours, mut server) = pair().await?;
		p.server = Some(ours);
		p.configuration_limit = 1000;
		phase(&mut p, &mut client, &mut server, 900).await?;
		phase(&mut p, &mut client, &mut server, 900).await?;
		let e = phase(&mut p, &mut client, &mut server, 1000)
			.await
			.unwrap_err();
		assert!(e.to_string().contains("more than 1000 bytes"), "{e}");
		Ok(())
	}

	fn world(dimension: i32, name: &str) -> play_to_client_spawn_info::Ty {
		play_to_client_spawn_info::Ty {
			dimension,
			name: name.to_owned(),
			hashed_seed: 5,
			gamemode: bungeeoxide_converter::generated::convert::v26_3::play_to_client_spawn_info_gamemode::Ty::Creative,
			previous_gamemode: 255,
			is_debug: false,
			is_flat: true,
			death: None,
			portal_cooldown: 0,
			sea_level: 63,
		}
	}

	#[test]
	fn the_bounce_goes_to_another_dimension_type_and_world() {
		assert_eq!(
			&dimension_types()[..4],
			[
				"minecraft:overworld",
				"minecraft:overworld_caves",
				"minecraft:the_end",
				"minecraft:the_nether"
			]
		);
		let [bounce, back] = respawns(&world(0, "minecraft:overworld"));
		assert_eq!(
			(
				bounce.world_state.dimension,
				bounce.world_state.name.as_str()
			),
			(3, "minecraft:the_nether")
		);
		assert_eq!(back.world_state, world(0, "minecraft:overworld"));
		let [bounce, _] = respawns(&world(3, "minecraft:the_nether"));
		assert_eq!(
			(
				bounce.world_state.dimension,
				bounce.world_state.name.as_str()
			),
			(0, "minecraft:overworld")
		);
		let [bounce, _] = respawns(&world(0, "minecraft:the_nether"));
		assert_eq!(
			(
				bounce.world_state.dimension,
				bounce.world_state.name.as_str()
			),
			(2, "minecraft:the_end")
		);
		let [bounce, _] = respawns(&world(2, "custom:end"));
		assert_eq!(
			(
				bounce.world_state.dimension,
				bounce.world_state.name.as_str()
			),
			(3, "minecraft:the_nether")
		);
	}

	fn login(world: play_to_client_spawn_info::Ty) -> play_to_client_packet_login::Ty {
		play_to_client_packet_login::Ty {
			entity_id: 7,
			is_hardcore: false,
			world_names: [
				"minecraft:overworld",
				"minecraft:the_nether",
				"minecraft:the_end",
			]
			.map(str::to_owned)
			.to_vec(),
			max_players: 20,
			view_distance: 8,
			simulation_distance: 8,
			reduced_debug_info: false,
			enable_respawn_screen: true,
			do_limited_crafting: false,
			world_state: world,
			online_mode: false,
			enforces_secure_chat: false,
		}
	}

	fn clients() -> impl Iterator<Item = Version> {
		Version::ALL
			.iter()
			.copied()
			.filter(|v| reachable(PIVOT, *v))
	}

	fn names(root: Root, version: Version, packets: &[Vec<u8>]) -> Vec<&'static str> {
		packets
			.iter()
			.map(|p| packet_name(root, version, p).unwrap_or("?"))
			.collect()
	}

	#[test]
	fn the_trick_reaches_every_client_as_two_respawns() {
		assert!(clients().count() > 50);
		for cv in clients() {
			for w in [
				world(0, "minecraft:overworld"),
				world(3, "minecraft:the_nether"),
			] {
				let out = trick(&login(w), cv).unwrap_or_else(|e| panic!("{}: {e:#}", cv));
				assert_eq!(
					names(Root::PlayToClient, cv, &out),
					["respawn", "respawn"],
					"{}",
					cv
				);
			}
		}
	}

	#[test]
	fn old_clients_see_the_dimension_change_twice() {
		use bungeeoxide_converter::generated::convert::{v1_0_1, v1_8, v1_12_2, v1_16, v1_20_3};
		let overworld = login(world(0, "minecraft:overworld"));
		let nether = login(world(3, "minecraft:the_nether"));
		let dims = |l: &play_to_client_packet_login::Ty, v: Version| -> Vec<String> {
			trick(l, v)
				.unwrap()
				.iter()
				.map(|p| match v {
					Version::V1_0_1 => {
						match decode(p, v1_0_1::play_to_client_packet::deserialize).unwrap() {
							v1_0_1::play_to_client_packet::Ty::Respawn(r) => {
								r.dimension.to_string()
							}
							other => panic!("{other:?}"),
						}
					}
					Version::V1_8 => {
						match decode(p, v1_8::play_to_client_packet::deserialize).unwrap() {
							v1_8::play_to_client_packet::Ty::Respawn(r) => r.dimension.to_string(),
							other => panic!("{other:?}"),
						}
					}
					Version::V1_12_2 => {
						match decode(p, |input| {
							v1_12_2::play_to_client_packet::deserialize(input)
						})
						.unwrap()
						{
							v1_12_2::play_to_client_packet::Ty::Respawn(r) => {
								r.dimension.to_string()
							}
							other => panic!("{other:?}"),
						}
					}
					Version::V1_16 => {
						match decode(p, |input| v1_16::play_to_client_packet::deserialize(input))
							.unwrap()
						{
							v1_16::play_to_client_packet::Ty::Respawn(r) => r.world_name,
							other => panic!("{other:?}"),
						}
					}
					_ => match decode(p, |input| {
						v1_20_3::play_to_client_packet::deserialize(input)
					})
					.unwrap()
					{
						v1_20_3::play_to_client_packet::Ty::Respawn(r) => {
							format!("{} {}", r.dimension, r.world_name)
						}
						other => panic!("{other:?}"),
					},
				})
				.collect()
		};
		for v in [Version::V1_0_1, Version::V1_8, Version::V1_12_2] {
			assert_eq!(dims(&overworld, v), ["-1", "0"], "{v}");
			assert_eq!(dims(&nether, v), ["0", "-1"], "{v}");
		}
		assert_eq!(
			dims(&overworld, Version::V1_16),
			["minecraft:the_nether", "minecraft:overworld"]
		);
		assert_eq!(
			dims(&nether, Version::V1_20_3),
			[
				"minecraft:overworld minecraft:overworld",
				"minecraft:the_nether minecraft:the_nether"
			]
		);
	}

	#[test]
	fn proxy_commands_are_read_from_every_client() {
		let line = encode(
			&play_s::Ty::ChatCommand("proxy-goto example.org:25565 1.8".to_owned()),
			play_s::serialize,
		)
		.unwrap();
		let plain = encode(
			&play_s::Ty::ChatMessage(
				bungeeoxide_converter::generated::convert::v26_3::play_to_server_packet_chat_message::Ty {
					message: "/proxy-goto".to_owned(),
					timestamp: 0,
					salt: 0,
					signature: None,
					offset: 0,
					acknowledged: vec![0; 3],
					checksum: 0,
				},
			),
			play_s::serialize,
		)
		.unwrap();
		for cv in clients() {
			let sent = convert(Root::PlayToServer, PIVOT, cv, &line, &mut Session::new()).unwrap();
			let [sent] = sent.as_slice() else {
				panic!("{}: {sent:?}", cv)
			};
			let command = command_of(cv, sent).unwrap();
			assert_eq!(
				command,
				Some(Command::Goto(
					"example.org:25565".to_owned(),
					Some(Version::V1_8)
				)),
				"{}",
				cv
			);
		}
		assert_eq!(
			command_of(PIVOT, &plain).unwrap(),
			Some(Command::Unknown("/proxy-goto".to_owned()))
		);
	}

	#[test]
	fn replies_and_kicks_reach_every_client() {
		let chat = chat_text("Pong").unwrap();
		let kick = encode(
			&play_c::Ty::KickDisconnect(text_tag("closed")),
			play_c::serialize,
		)
		.unwrap();
		for cv in clients() {
			let out = convert(Root::PlayToClient, PIVOT, cv, &chat, &mut Session::new()).unwrap();
			assert!(
				matches!(
					names(Root::PlayToClient, cv, &out)[..],
					["chat" | "system_chat"]
				),
				"{}",
				cv
			);
			let out = convert(Root::PlayToClient, PIVOT, cv, &kick, &mut Session::new()).unwrap();
			assert_eq!(
				names(Root::PlayToClient, cv, &out),
				["kick_disconnect"],
				"{}",
				cv
			);
		}
		let refusal = login_kick("no").unwrap();
		for cv in clients().filter(|v| !legacy::is_legacy(*v)) {
			let out = convert(
				Root::LoginToClient,
				PIVOT,
				cv,
				&refusal,
				&mut Session::new(),
			)
			.unwrap();
			assert_eq!(
				names(Root::LoginToClient, cv, &out),
				["disconnect"],
				"{}",
				cv
			);
		}
	}

	#[test]
	fn targets_round_trip() {
		assert_eq!(
			split_target("[::1]:25565").unwrap(),
			("::1".to_owned(), 25565)
		);
		assert_eq!(join_target("::1", 25565), "[::1]:25565");
		assert_eq!(join_target("example.org", 1), "example.org:1");
	}
}
