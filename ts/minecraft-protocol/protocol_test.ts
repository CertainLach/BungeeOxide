import { assertEquals, assertThrows } from "@std/assert";
import { Input, Output, PdsError } from "./pds.ts";
import {
	type EntityDelta,
	lpVec3_to_f64,
	pds_anonOptionalNbt,
	pds_anonymousNbt,
	pds_entityDelta,
	pds_lpVec3,
	pds_vecDelta,
	type VecDelta,
} from "./pds_native.ts";
import * as gen from "./gen/mod.ts";

type Codec<T> = {
	deserialize(input: Input): T;
	serialize(v: T, output: Output): void;
	size_of(v: T): number;
};

function roundtrip<T>(codec: Codec<T>, bytes: ArrayLike<number>): T {
	const data = Uint8Array.from(bytes);
	const input = new Input(data);
	const v = codec.deserialize(input);
	assertEquals(input.offset, data.length);
	const out = new Output();
	codec.serialize(v, out);
	assertEquals(out.into_inner(), data);
	assertEquals(codec.size_of(v), data.length);
	return v;
}

function encode<T>(codec: Codec<T>, v: T): Uint8Array {
	const out = new Output();
	codec.serialize(v, out);
	return out.into_inner();
}

const hex = (s: string) => s.match(/../g)!.map((b) => parseInt(b, 16));

Deno.test("handshake", () => {
	const t = gen.handshaking.toServer.packet_set_protocol;
	const v = { protocolVersion: 774, serverHost: "localhost", serverPort: 25565, nextState: 2 };
	const bytes = encode(t, v);
	assertEquals(bytes.length, t.size_of(v));
	assertEquals(roundtrip(t, bytes), v);
});

Deno.test("position bitfield", () => {
	const t = gen.position;
	const v = { x: -123456, z: 654321, y: -42 };
	const bytes = encode(t, v);
	assertEquals(bytes.length, 8);
	assertEquals(roundtrip(t, bytes), v);
});

Deno.test("inline tag mapper", () => {
	const t = gen.soundSource;
	assertEquals([...encode(t, { kind: "hostile" })], [5]);
	assertEquals(roundtrip(t, [5]), { kind: "hostile" });
});

Deno.test("merged mapper switch", () => {
	const t = gen.SlotComponent_attribute_modifiers_Value_display;
	assertEquals([...encode(t, { kind: "hidden" })], [1]);
	assertEquals(roundtrip(t, [1]), { kind: "hidden" });
});

Deno.test("scalar tag merged into union", () => {
	const t = gen.play.toClient.packet_hide_message;
	const v = { kind: "v0" as const, value: new Uint8Array(256).fill(7) };
	const bytes = encode(t, v);
	assertEquals([bytes[0], bytes.length], [0, 257]);
	assertEquals(roundtrip(t, bytes), v);
	assertEquals(roundtrip(t, [5]), { kind: "default", tag: 5 });
});

Deno.test("option tag derived from union", () => {
	const t = gen.play.toClient.packet_scoreboard_score;
	const end = { value: { kind: "end" as const } };
	const v = {
		itemName: "a",
		scoreName: "b",
		value: 3,
		display_name: null,
		styling: { kind: "v1" as const, value: end },
	};
	const bytes = encode(t, v);
	assertEquals([...bytes], [1, 97, 1, 98, 3, 0, 1, 1, 0]);
	assertEquals(roundtrip(t, bytes), v);
	const none = { ...v, styling: { kind: "default" as const, tag: null } };
	assertEquals([...encode(t, none)], [1, 97, 1, 98, 3, 0, 0]);
});

Deno.test("top bit set terminated equipment", () => {
	const t = gen.play.toClient.packet_entity_equipment;
	const v = roundtrip(t, [7, 0x80, 0, 0x85, 0, 3, 0]);
	assertEquals(v.equipments.map((e) => e.slot), [0, 5, 3]);
});

Deno.test("entity metadata loop", () => {
	const t = gen.play.toClient.packet_entity_metadata;
	const v = roundtrip(t, [1, 0, 0, 7, 0xff]);
	assertEquals(v.metadata.length, 1);
	assertEquals(v.metadata[0].key, 0);
});

Deno.test("lpVec3 real server payloads", () => {
	for (const h of ["00", "f9ff7ffeebed", "59e7800cebed", "51e880011541", "09e98000d8fd"]) {
		roundtrip(pds_lpVec3, hex(h));
	}
	const [x, y, z] = lpVec3_to_f64(roundtrip(pds_lpVec3, hex("f9ff7ffeebed")));
	assertEquals(Math.abs(y + 0.0784) < 0.001, true);
	assertEquals(Math.abs(x) < 1 && Math.abs(z) < 1, true);
});

Deno.test("entityDelta linear", () => {
	const v: EntityDelta = {
		onGround: true,
		delta: { kind: "linear", value: { dX: 769, dY: -145, dZ: 0 } },
	};
	assertEquals([...encode(pds_entityDelta, v)], hex("010301ff6f0000"));
	assertEquals(roundtrip(pds_entityDelta, hex("010301ff6f0000")), v);
	assertEquals(roundtrip(pds_entityDelta, hex("00fffe00028000")), {
		onGround: false,
		delta: { kind: "linear", value: { dX: -2, dY: 2, dZ: -32768 } },
	});
});

Deno.test("entityDelta stepped", () => {
	const v: EntityDelta = {
		onGround: true,
		delta: {
			kind: "stepped",
			value: [
				{ ticks: 200, dX: -1, dY: 2, dZ: -32768 },
				{ ticks: 3, dX: 32767, dY: 0, dZ: -300 },
			],
		},
	};
	const bytes = hex("05c801ffff00028000037fff0000fed4");
	assertEquals([...encode(pds_entityDelta, v)], bytes);
	assertEquals(roundtrip(pds_entityDelta, bytes), v);
	assertEquals(roundtrip(pds_entityDelta, hex("0201000100020003")), {
		onGround: false,
		delta: { kind: "stepped", value: [{ ticks: 1, dX: 1, dY: 2, dZ: 3 }] },
	});
});

Deno.test("entityDelta invalid", () => {
	const kind = (f: () => unknown) => assertThrows(f, PdsError).name;
	const decode = (s: number[]) => () => pds_entityDelta.deserialize(new Input(Uint8Array.from(s)));
	assertEquals(
		kind(() => encode(pds_entityDelta, { onGround: true, delta: { kind: "stepped", value: [] } })),
		"InvalidLength",
	);
	assertEquals(kind(decode(hex("05c801ffff00028000037fff"))), "NotEnoughData");
	assertEquals(kind(decode(hex("010301ff6f"))), "NotEnoughData");
	assertEquals(kind(decode([0xff, 0xff, 0xff, 0xff, 0x0f])), "NotEnoughData");
});

Deno.test("vecDelta stepped carries startImmediately", () => {
	const v: VecDelta = {
		onGround: true,
		delta: {
			kind: "stepped",
			value: {
				startImmediately: true,
				steps: [
					{ ticks: 200, dX: -1, dY: 2, dZ: -32768 },
					{ ticks: 3, dX: 32767, dY: 0, dZ: -300 },
				],
			},
		},
	};
	const bytes = hex("0501c801ffff00028000037fff0000fed4");
	assertEquals([...encode(pds_vecDelta, v)], bytes);
	assertEquals(roundtrip(pds_vecDelta, bytes), v);
	assertEquals(roundtrip(pds_vecDelta, hex("010301ff6f0000")), {
		onGround: true,
		delta: { kind: "linear", value: { dX: 769, dY: -145, dZ: 0 } },
	});
});

Deno.test("vecDelta invalid", () => {
	const kind = (f: () => unknown) => assertThrows(f, PdsError).name;
	const decode = (s: number[]) => () => pds_vecDelta.deserialize(new Input(Uint8Array.from(s)));
	assertEquals(
		kind(() =>
			encode(pds_vecDelta, {
				onGround: true,
				delta: { kind: "stepped", value: { startImmediately: false, steps: [] } },
			})
		),
		"InvalidLength",
	);
	assertEquals(kind(decode(hex("020200000000000000"))), "NonCanonicalBool");
	assertEquals(kind(decode(hex("0400000001000200"))), "NotEnoughData");
});

Deno.test("nbt text component", () => {
	const t = (s: string) => [...s].map((c) => c.charCodeAt(0));
	const v = roundtrip(pds_anonymousNbt, [
		10,
		...[8, 0, 4, ...t("text"), 0, 2, ...t("hi")],
		0,
	]);
	if (v.value.kind !== "compound") throw new Error("not a compound");
	assertEquals(v.value.value[0].name, "text");
	assertEquals(roundtrip(pds_anonOptionalNbt, [0]).value, { kind: "end" });
});
