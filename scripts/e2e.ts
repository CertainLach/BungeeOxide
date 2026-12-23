import { parseArgs } from "jsr:@std/cli@1/parse-args";
import { resolve } from "jsr:@std/path@1";
import { clientArguments, installClient, meta, serverJar } from "./e2e/mojang.ts";
import { known, since } from "./e2e/versions.ts";
import { OLD_STAGES, STAGES } from "./e2e/scenario.ts";
import type { Plan } from "./e2e/run.ts";

const options = parseArgs(Deno.args, {
	string: ["_", "cache", "proxy", "stages", "seconds", "run"],
	boolean: ["direct"],
	default: { cache: "target/e2e", proxy: "target/release/bungeeoxide", seconds: "0" },
});
const [server, client = server] = options._.map(String);
if (!server) throw new Error("usage: e2e.ts <server version> [client version] [--stages a,b] [--seconds n] [--direct] [--cache dir] [--proxy binary] [--run dir]");

const cache = resolve(options.cache);
const TOOLS = {
	java8: "temurin-jre-bin-8",
	java17: "temurin-jre-bin-17",
	java21: "temurin-jre-bin-21",
	java25: "temurin-jre-bin-25",
	xvfb: "xvfb",
	xdotool: "xdotool",
	xrandr: "xrandr",
	imagemagick: "imagemagick",
	unzip: "unzip",
	bubblewrap: "bubblewrap",
};
const LIBRARIES = [
	"libGL.out", "libx11.out", "libxext.out", "libxcursor.out", "libxrandr.out", "libxxf86vm.out", "libxi.out", "libxinerama.out", "libxrender.out",
	"libxfixes.out", "libxkbcommon.out", "libxtst.out", "openal.out", "alsa-lib.out", "systemd.out", "vulkan-loader.out", "stdenv.cc.cc.lib",
];

async function nix(attributes: string[]) {
	const { success, stdout } = await new Deno.Command("nix", {
		args: ["build", "--no-link", "--json", ...attributes.map((a) => `nixpkgs#${a}`)],
		stderr: "inherit",
	}).output();
	if (!success) throw new Error("nix build failed");
	const built: { outputs: Record<string, string> }[] = JSON.parse(new TextDecoder().decode(stdout));
	return built.map(({ outputs }) => outputs.bin ?? outputs.lib ?? outputs.out);
}

const paths = await nix(Object.values(TOOLS));
const tools = Object.fromEntries(Object.keys(TOOLS).map((name, i) => [name, paths[i]]));
Deno.env.set("PATH", `${tools.unzip}/bin:${Deno.env.get("PATH")}`);
const libraries = (await nix(LIBRARIES)).map((path) => `${path}/lib`).join(":");

const [serverMeta, clientMeta] = [await meta(cache, server), await meta(cache, client)];
const java = (m: typeof serverMeta) => {
	const wanted = m.javaVersion?.majorVersion ?? 8;
	return `${tools[wanted <= 8 ? "java8" : wanted <= 17 ? "java17" : wanted <= 21 ? "java21" : "java25"]}/bin/java`;
};
const run = resolve(options.run ?? `${cache}/runs/${server}-${client}${options.direct ? "-direct" : ""}`);
await Deno.mkdir(run, { recursive: true });
const jar = await serverJar(cache, serverMeta);
const files = await installClient(cache, clientMeta);
const name = `e2e_${client.replaceAll(".", "_")}`;
const plan: Plan = {
	run,
	tools,
	libraries,
	server: { version: server, java: java(serverMeta), jar, template: `${cache}/servers/${server}`, released: serverMeta.releaseTime },
	proxy: options.direct ? undefined : { binary: resolve(options.proxy), version: known(server) },
	client: {
		version: client,
		name,
		java: java(clientMeta),
		arguments: await clientArguments(cache, clientMeta, files, `${run}/client`, name, "127.0.0.1:25570"),
	},
	stages: (options.stages?.split(",").filter((s) => s) ?? (since(server, "1.8") ? STAGES : OLD_STAGES)) as Plan["stages"],
	seconds: Number(options.seconds),
};
await Deno.writeTextFile(`${run}/plan.json`, JSON.stringify(plan, null, "\t"));

const { code } = await new Deno.Command(`${tools.bubblewrap}/bin/bwrap`, {
	args: [
		"--dev-bind", "/", "/", "--tmpfs", "/tmp", "--proc", "/proc", "--unshare-net", "--unshare-pid", "--die-with-parent",
		Deno.execPath(), "run", "--cached-only", "-A", new URL("e2e/run.ts", import.meta.url).pathname, `${run}/plan.json`,
	],
	env: { WAYLAND_DISPLAY: "", DISPLAY: "", HOME: run, DENO_DIR: Deno.env.get("DENO_DIR") ?? `${Deno.env.get("HOME")}/.cache/deno` },
	stdout: "inherit",
	stderr: "inherit",
}).output();
Deno.exit(code);
