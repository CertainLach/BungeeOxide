pds2 := justfile_directory() / "target/release/bungeeoxide-pds2"

build-pds2:
	cargo build --release -p bungeeoxide-pds2

minecraft: nbt
	rm -rf ts/minecraft-protocol/gen
	{{pds2}} upgrade protocol.json
	{{pds2}} compile ts/minecraft-protocol/protocol.pds typescript --to ts/minecraft-protocol/gen

nbt: build-pds2
	rm -rf crates/bungeeoxide-nbt/src/generated ts/nbt/gen
	{{pds2}} compile crates/bungeeoxide-nbt/nbt.pds rust --to crates/bungeeoxide-nbt/src/generated
	{{pds2}} compile crates/bungeeoxide-nbt/nbt.pds typescript --to ts/nbt/gen

mcdata := "target/minecraft-data"

minecraft-data-fetch *protocols:
	deno run --allow-net=raw.githubusercontent.com --allow-read={{mcdata}},crates/bungeeoxide-converter/patches,crates/bungeeoxide-converter/minecraft-data.pins,scripts --allow-write={{mcdata}} scripts/minecraft-data.ts {{mcdata}} --commit "$(< crates/bungeeoxide-converter/minecraft-data.commit)" --patches crates/bungeeoxide-converter/patches --pins crates/bungeeoxide-converter/minecraft-data.pins {{protocols}}

converter: nbt
	just -f crates/bungeeoxide-converter/Justfile gen

test: minecraft converter
	cargo test --workspace
	cd ts && deno test --allow-net --allow-read

# End-to-end test with a real server and a real client: starts the vanilla server, the proxy and the
# vanilla client of the given versions, plays through every stage and prints a verdict as JSON.
# Downloads come from Mojang (sha1 checked) into target/e2e, java and the tools from nixpkgs. The run
# has no network but loopback and draws on a virtual display. It accepts the Minecraft EULA for the
# servers it starts. Logs, screenshots and report.json are in target/e2e/runs/<server>-<client>.
# Flags: --stages a,b (basic, blocks, items, components, entities, mobs, effects, play, worlds, death),
# --seconds n to stay connected afterwards, --direct to leave the proxy out, --proxy <binary>.
#   just e2e 26.4.1 1.8.9
#   just e2e 1.12.2 1.18.2 --stages play,worlds
e2e server client=server *flags:
	cargo build --release -p bungeeoxide
	deno run --no-lock -A scripts/e2e.ts {{server}} {{client}} {{flags}}
