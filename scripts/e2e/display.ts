import { Process } from "./process.ts";

export class Display {
	#shots = 0;

	private constructor(readonly name: string, readonly server: Process, readonly tools: Record<string, string>, readonly dir: string) {}

	static async start(tools: Record<string, string>, dir: string) {
		const name = ":99";
		await Deno.mkdir("/tmp/.X11-unix", { recursive: true, mode: 0o1777 });
		const server = new Process("Xvfb", `${tools.xvfb}/bin/Xvfb`, [name, "-screen", "0", "854x480x24", "-fbdir", dir, "-nolisten", "tcp", "-displayfd", "1"], {
			log: `${dir}/xvfb.log`,
		});
		await server.wait(/^99$/, 20);
		return new Display(name, server, tools, dir);
	}

	async input(...args: string[]) {
		const { stderr } = await new Deno.Command(`${this.tools.xdotool}/bin/xdotool`, { args, env: { DISPLAY: this.name } }).output();
		const error = new TextDecoder().decode(stderr);
		if (error) throw new Error(`xdotool ${args.join(" ")}: ${error}`);
	}

	async focus() {
		await this.input("search", "--onlyvisible", "--name", ".", "windowmove", "0", "0", "windowfocus");
	}

	async directConnect(address: string) {
		await this.settle(60);
		await this.click(1, [427, 264]);
		await this.settle();
		await this.click(1, [427, 396]);
		await this.settle();
		await this.click(1, [427, 254]);
		await this.input("sleep", "0.3", "key", "ctrl+a", "key", "BackSpace", "type", "--delay", "80", address);
		await this.shot("direct-connect");
		await this.click(1, [427, 356]);
	}

	async hold(key: string, ms: number) {
		await this.input("keydown", key, "sleep", String(ms / 1000), "keyup", key);
	}

	async click(button: number, at?: [number, number]) {
		if (at) await this.input("mousemove", String(at[0] + 9), String(at[1] + 3), "sleep", "0.1", "mousemove", String(at[0]), String(at[1]), "sleep", "0.15");
		await this.input("mousedown", String(button), "sleep", "0.1", "mouseup", String(button));
	}

	async type(text: string, submit = true) {
		await this.input("key", "t", "sleep", "0.4", "type", "--delay", "40", text);
		if (submit) await this.input("sleep", "0.2", "key", "Return");
	}

	async #difference() {
		const frame = async () => (await Deno.readFile(`${this.dir}/Xvfb_screen0`)).subarray(-854 * 480 * 4);
		const before = await frame();
		await new Promise((r) => setTimeout(r, 700));
		const after = await frame();
		let changed = 0;
		for (let i = 0; i < before.length; i += 4) if (Math.abs(before[i] - after[i]) + Math.abs(before[i + 1] - after[i + 1]) > 24) changed++;
		return changed / (854 * 480);
	}

	async settle(tries = 12) {
		let calm = 0;
		for (let i = 0; i < tries && calm < 2; i++) calm = await this.#difference() < 0.02 ? calm + 1 : 0;
	}

	async shot(name: string) {
		const file = `${this.dir}/${String(this.#shots++).padStart(2, "0")}-${name}.png`;
		await new Deno.Command(`${this.tools.imagemagick}/bin/magick`, { args: [`xwd:${this.dir}/Xvfb_screen0`, file] }).output();
		return file;
	}
}
