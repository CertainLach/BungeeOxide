import { Display } from "./display.ts";
import { Process } from "./process.ts";
import { Scenario, type Stage } from "./scenario.ts";
import { since } from "./versions.ts";

export type Plan = {
	run: string;
	tools: Record<string, string>;
	libraries: string;
	server: { version: string; java: string; jar: string; template: string; released: string };
	proxy?: { binary: string; version: string };
	client: { version: string; name: string; java: string; arguments: string[] };
	stages: Stage[];
	seconds: number;
};

const READY = /Done \([\d.,]+ ?m?n?s\)!/;
const TROUBLE = /ERROR|FATAL|WARN|SEVERE|Exception|\tat net\.minecraft/;
const NOISE = [
	/realms|authenticat|session ?server|mojangapi|yggdrasil|UnknownHost|services\.|telemetry|profile key|user properties|key ?pair|friends|block ?list|privileges/i,
	/sound|openal|narrator|flite|AL lib|audio/i,
	/shader|sampler|GL_|OpenGL|glfw|vulkan|texture|atlas|mipmap|font|glyph|gamepad/i,
	/log4j|jansi|oshi|jemalloc|sun\.misc|terminally deprecated|restricted method|enable-native-access|Unable to locate|WARNING: /i,
	/Ambiguity between arguments|Missing data pack|Can't keep up|\[CHAT\]|advancement|options|server\.properties/i,
	/^\s*(at |\.\.\.)|Caused by: (java\.net|javax\.net|java\.nio)/,
];

const BROKEN = /Error executing task|Failed to handle packet|Could not deserialize|Failed to decode| packet 0x[0-9a-f]+ \S+ -> /;

const plan: Plan = JSON.parse(await Deno.readTextFile(Deno.args[0]));
const { run, tools, server, proxy, client } = plan;

async function startServer(dir: string, log: string) {
	const process = new Process("server", server.java, ["-Xmx2G", "-Xms512M", `-DbundlerRepoDir=${server.template}/bundler`, "-jar", server.jar, "nogui"], { cwd: dir, log });
	await process.wait(READY, 300);
	return process;
}

async function stopServer(process: Process) {
	await process.write("stop");
	await process.exited;
}

async function copy(from: string, to: string) {
	await new Deno.Command("cp", { args: ["-r", "--reflink=auto", from, to] }).output();
}

async function prepareServer() {
	const template = `${server.template}/world`;
	const lock = await Deno.open(`${server.template}.lock`, { create: true, write: true }).catch(async () => {
		await Deno.mkdir(server.template, { recursive: true });
		return await Deno.open(`${server.template}.lock`, { create: true, write: true });
	});
	await lock.lock(true);
	const made = await Deno.stat(`${server.template}/complete`).then(() => true, () => false);
	if (!made) {
		const flattened = server.released >= "2018-07-18";
		await Deno.mkdir(template, { recursive: true });
		await Deno.writeTextFile(`${template}/eula.txt`, "eula=true\n");
		await Deno.writeTextFile(
			`${template}/server.properties`,
			Object.entries({
				"online-mode": false,
				"server-ip": "127.0.0.1",
				"server-port": 25565,
				"level-type": flattened ? "minecraft\\:normal" : "DEFAULT",
				"level-seed": "4242",
				"spawn-protection": 0,
				"view-distance": 8,
				"simulation-distance": 6,
				"enforce-secure-profile": false,
				"enable-command-block": true,
				"snooper-enabled": false,
				"allow-flight": true,
				"max-tick-time": -1,
				"white-list": false,
				"gamemode": since(server.version, "1.14") ? "creative" : 1,
			}).map(([key, value]) => `${key}=${value}\n`).join(""),
		);
		await stopServer(await startServer(template, `${server.template}/generate.log`));
		await Deno.writeTextFile(`${server.template}/complete`, "");
	}
	await lock.unlock();
	lock.close();
	const dir = await Deno.makeTempDir({ prefix: "server-" });
	await copy(`${template}/.`, dir);
	return dir;
}

const OPTIONS = {
	pauseOnLostFocus: false,
	renderDistance: 8,
	simulationDistance: 6,
	maxFps: 30,
	guiScale: 2,
	fancyGraphics: false,
	graphicsMode: 0,
	graphicsPreset: "\"fast\"",
	soundCategory_master: "0.0",
	sound: "0.0",
	music: "0.0",
	narrator: 0,
	snooperEnabled: false,
	tutorialStep: "none",
	skipMultiplayerWarning: true,
	joinedFirstServer: true,
	onboardAccessibility: false,
	realmsNotifications: false,
	telemetryOptInExtra: false,
	enableVsync: false,
	fullscreen: false,
	biomeBlendRadius: 0,
};

async function prepareClient() {
	const game = `${run}/client`;
	await Deno.mkdir(game, { recursive: true });
	await Deno.writeTextFile(`${game}/options.txt`, Object.entries(OPTIONS).map(([key, value]) => `${key}:${value}\n`).join(""));
	return game;
}

async function gate(open: () => Promise<void>, port: number) {
	for await (const client of Deno.listen({ hostname: "127.0.0.1", port: 25570 })) {
		await open();
		const target = await Deno.connect({ hostname: "127.0.0.1", port });
		client.readable.pipeTo(target.writable).catch(() => {});
		target.readable.pipeTo(client.writable).catch(() => {});
	}
}

const report: Record<string, unknown> = { server: server.version, client: client.version, proxy: proxy?.version ?? "none" };
const failures: string[] = [];
const usage: Record<string, unknown> = {};
const troubles = (process: Process) => {
	const seen = new Map<string, number>();
	for (const line of process.lines) {
		if (!TROUBLE.test(line) || NOISE.some((n) => n.test(line))) continue;
		const text = line.replace(/^\[?\d\d:\d\d:\d\d\]? ?/, "").replace(/-?\d+(\.\d+)?/g, "N").slice(0, 400);
		seen.set(text, (seen.get(text) ?? 0) + 1);
	}
	return [...seen].map(([text, n]) => `${n}x ${text}`);
};

for (const { name } of Deno.readDirSync(run)) {
	if (name.endsWith(".png")) await Deno.remove(`${run}/${name}`);
}
const [serverDir, game, display] = [await prepareServer(), await prepareClient(), await Display.start(tools, run)];
const backend = await startServer(serverDir, `${run}/server.log`);
const bridge = proxy && new Process("proxy", proxy.binary, ["--listen", "127.0.0.1:25577", "--server", "127.0.0.1:25565", "--server-version", proxy.version], { log: `${run}/proxy.log` });
await bridge?.wait(/listening on/, 20);
const idle = await bridge?.usage();

const player = new Process("client", client.java, ["-Xmx2G", "-Xss2M", ...client.arguments], {
	cwd: game,
	log: `${run}/client.log`,
	env: {
		DISPLAY: display.name,
		PATH: `${tools.xrandr}/bin:${Deno.env.get("PATH")}`,
		LD_LIBRARY_PATH: plan.libraries,
		LIBGL_ALWAYS_SOFTWARE: "1",
		__GLX_VENDOR_LIBRARY_NAME: "mesa",
		LP_NUM_THREADS: "6",
		SDL_VIDEO_FORCE_EGL: "1",
		__EGL_VENDOR_LIBRARY_FILENAMES: "/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json",
		VK_DRIVER_FILES: "/run/opengl-driver/share/vulkan/icd.d/lvp_icd.x86_64.json",
		ALSOFT_DRIVERS: "null",
		HOME: game,
		XDG_RUNTIME_DIR: "/tmp",
	},
});

gate(() => player.quiet(2500), proxy ? 25577 : 25565);

let stage = "join";
const lost = () => backend.find(new RegExp(`${client.name}.*lost connection.*|${client.name} left the game`))?.[0];
try {
	if (!since(client.version, "1.6")) await display.directConnect("127.0.0.1:25570");
	await Promise.race([
		backend.wait(new RegExp(`${client.name}.* (logged in with entity id|joined the game)`), 180),
		player.exited.then((code) => {
			throw new Error(`the client exited with ${code}`);
		}),
	]);
	const scenario = new Scenario(server.version, client.version, client.name, backend, player, display);
	const measure = async () => (usage[stage] = await bridge?.usage());
	try {
		await measure();
		stage = "setup";
		await scenario.setup();
		await measure();
		for (stage of plan.stages) {
			const started = Date.now();
			await scenario[stage as Stage]();
			await measure();
			console.error(`${server.version} <- ${client.version}: ${stage} ${((Date.now() - started) / 1000).toFixed(1)} s`);
		}
		stage = "stay";
		if (plan.seconds) {
			const gone = await player.wait(/(?!)/, plan.seconds).catch((e) => player.over ? e : undefined);
			if (gone) throw gone;
			await scenario.sync();
		}
		await measure();
	} finally {
		failures.push(...scenario.problems);
	}
} catch (e) {
	failures.push(`${stage}: ${(e as Error).message}`);
}
if (lost()) {
	failures.push(`${stage}: ${lost()}`);
}
await display.shot("end");
await player.stop("SIGKILL");
await bridge?.stop();
await stopServer(backend);
await display.server.stop();

for (const process of [player, bridge]) {
	const lines = process?.lines.filter((line) => BROKEN.test(line)) ?? [];
	if (lines.length) failures.push(`${process!.name}: ${lines.length}x ${lines[0].slice(0, 300)}`);
}

report.verdict = failures.length ? "FAILED" : "passed";
report.failures = failures;
report.proxyLog = bridge && troubles(bridge);
report.clientLog = troubles(player);
report.serverLog = troubles(backend);
report.rejected = [...new Set(backend.lines.filter((l) => !/^\s/.test(l) && /Unknown|Incorrect|Invalid|Expected|not a valid|<--\[HERE\]|There is no such|Usage:|cannot be found/.test(l)).map((l) => l.replace(/^.*?\]: /, "").slice(0, 200)))].slice(0, 40);
report.usage = { idle, ...usage };
await Deno.writeTextFile(`${run}/report.json`, JSON.stringify(report, null, "\t"));
console.log(JSON.stringify(report, null, "\t"));
Deno.exit(failures.length ? 1 : 0);
