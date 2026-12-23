import { TextLineStream } from "jsr:@std/streams@1/text-line-stream";

type Options = { cwd?: string; env?: Record<string, string>; log: string; clearEnv?: boolean };

export class Process {
	readonly lines: string[] = [];
	readonly exited: Promise<number>;
	#child: Deno.ChildProcess;
	#input: WritableStreamDefaultWriter<Uint8Array>;
	#waiting = new Set<() => void>();
	#over = false;

	constructor(readonly name: string, command: string, args: string[], { log, ...options }: Options) {
		this.#child = new Deno.Command("nice", {
			args: ["-n", "10", command, ...args],
			stdin: "piped",
			stdout: "piped",
			stderr: "piped",
			...options,
		}).spawn();
		this.#input = this.#child.stdin.getWriter();
		const file = Deno.openSync(log, { write: true, create: true, truncate: true });
		const read = async (stream: ReadableStream<Uint8Array>) => {
			for await (const raw of stream.pipeThrough(new TextDecoderStream()).pipeThrough(new TextLineStream())) {
				// deno-lint-ignore no-control-regex
				const line = raw.replace(/\x1b\[[0-9;]*m/g, "");
				this.lines.push(line);
				file.writeSync(new TextEncoder().encode(`${line}\n`));
				this.#wake();
			}
		};
		this.exited = Promise.all([read(this.#child.stdout), read(this.#child.stderr)]).then(async () => {
			const { code } = await this.#child.status;
			this.#over = true;
			this.#wake();
			return code;
		});
	}

	get pid() {
		return this.#child.pid;
	}

	get over() {
		return this.#over;
	}

	#wake() {
		for (const wake of this.#waiting) wake();
	}

	async write(line: string) {
		await this.#input.write(new TextEncoder().encode(`${line}\n`));
	}

	find(pattern: RegExp, from = 0) {
		for (let i = from; i < this.lines.length; i++) {
			const match = this.lines[i].match(pattern);
			if (match) return match;
		}
	}

	async wait(pattern: RegExp, seconds: number, from = 0) {
		const until = Date.now() + seconds * 1000;
		while (true) {
			const match = this.find(pattern, from);
			if (match) return match;
			from = this.lines.length;
			if (this.#over) throw new Error(`${this.name} exited while waiting for ${pattern}`);
			const left = until - Date.now();
			if (left <= 0) throw new Error(`${this.name} did not print ${pattern} in ${seconds} s`);
			const { promise, resolve } = Promise.withResolvers<void>();
			this.#waiting.add(resolve);
			const timer = setTimeout(resolve, left);
			await promise;
			clearTimeout(timer);
			this.#waiting.delete(resolve);
		}
	}

	async quiet(ms: number) {
		for (let seen = -1; seen !== this.lines.length;) {
			seen = this.lines.length;
			await new Promise((r) => setTimeout(r, ms));
		}
	}

	async usage() {
		const stat = (await Deno.readTextFile(`/proc/${this.pid}/stat`)).split(") ")[1].split(" ");
		const status = await Deno.readTextFile(`/proc/${this.pid}/status`);
		const memory = (key: string) => Math.round(Number(status.match(new RegExp(`${key}:\\s+(\\d+)`))?.[1]) / 1024);
		return { cpu: (Number(stat[11]) + Number(stat[12])) / 100, rss: memory("VmRSS"), peak: memory("VmHWM") };
	}

	async stop(signal: Deno.Signal = "SIGTERM") {
		if (this.#over) return;
		try {
			this.#child.kill(signal);
		} catch {
			return;
		}
		const timer = setTimeout(() => this.#child.kill("SIGKILL"), 30_000);
		await this.exited;
		clearTimeout(timer);
	}
}
