// Remote help and passkeys: who can get in, and every way round that should fail.
import { env } from "cloudflare:test";
import { beforeEach, describe, expect, it } from "vitest";
import { b64u } from "../src/util";
import { BASE, call, Client, confirmed, familyWithPc, signIn, world, type World } from "./helpers";

let w: World;
const TABLES = ["families", "helpers", "memberships", "invites", "login_links", "sessions", "devices", "events", "push_subs", "rate", "device_reports", "help_visits", "passkeys"];
beforeEach(async () => {
	await env.DB.batch(TABLES.map((t) => env.DB.prepare(`DELETE FROM ${t}`)));
	w = world();
});

/** A family whose PC is online and has remote help; `got` is what the PC hears. */
async function ready() {
	const f = await familyWithPc(w);
	const resp = await call(new Request(`${BASE}/api/device/ws`, { headers: { Upgrade: "websocket", ...f.auth } }));
	const ws = resp.webSocket!;
	const got: any[] = [];
	ws.accept();
	ws.addEventListener("message", (e) => got.push(JSON.parse(e.data as string)));
	const pc = (path: string, json: unknown) => f.pc.req("POST", path, { json, headers: f.auth });
	await pc("/api/device/report", { kind: "remote", data: { available: true, unattended: false } });
	const answer = (id: number, state: string, extra = {}) => pc("/api/device/help", { id, state, ...extra });
	const ask = async (who = f.helper) => (await who.json("POST", `/api/devices/${f.did}/connect`, {})).id as number;
	return { ...f, got, answer, ask, ws };
}
const LET_IN = { rustdesk_id: "123456789", password: "fresh-password-1" };

describe("remote help", () => {
	it("gives the password of this visit to the one who asked, only after a Yes", async () => {
		const { helper, fid, got, answer, ask, did, ws } = await ready();
		const id = await ask();
		await expect.poll(() => got.at(-1)).toMatchObject({ type: "help_ask", id, from: "Sam" });
		expect(await helper.json("GET", `/api/help/${id}`)).toEqual({ state: "asking" });
		expect((await answer(id, "open", LET_IN)).status).toBe(200);
		expect(await helper.json("GET", `/api/help/${id}`)).toEqual({ state: "open", ...LET_IN });
		expect(await helper.json("GET", `/api/help/${id}?only-state`)).toEqual({ state: "open" });
		expect(JSON.stringify(await env.DB.prepare("SELECT * FROM help_visits").all())).not.toContain("fresh-password");
		// another member of the same family can't read it
		await helper.post(`/api/families/${fid}/invites`, { email: "ana@example.com" });
		const ana = await signIn(w, "ana@example.com");
		expect((await ana.get(`/api/help/${id}`)).status).toBe(404);
		// over: the password is gone, and the PC is told
		await helper.post(`/api/help/${id}/end`, {});
		expect(await helper.json("GET", `/api/help/${id}`)).toEqual({ state: "ended" });
		await expect.poll(() => got.at(-1)).toEqual({ type: "help_end", id });
		expect(await env.DB.prepare("SELECT password_enc AS p FROM help_visits").first("p")).toBe(null);
		expect((await answer(id, "open", LET_IN)).status).toBe(409); // can't be reopened
		expect(did).toBeGreaterThan(0);
		ws.close();
	});

	it("tells the others when someone asks and gets in, and keeps her own calls for help loud", async () => {
		const { helper, fid, answer, ask, pc, auth } = await ready();
		await helper.post(`/api/families/${fid}/invites`, { email: "ana@example.com" });
		const ana = await signIn(w, "ana@example.com");
		await ana.post("/api/push/subscribe", { endpoint: "https://push.example/ana", keys: { p256dh: "x", auth: "y" } });
		w.pushes.length = 0;
		await answer(await ask(), "open", LET_IN);
		expect(w.pushes.map((p) => [p[0].length, p[1].title])).toEqual([[1, "Sam asked to connect to Grandma's PC"], [1, "Sam was let in to Grandma's PC"]]);
		const unread = async () => (await ana.json("GET", "/api/me")).families[0].unread;
		const before = await unread();
		await pc.req("POST", "/api/device/alert", { json: { kind: "help", title: "Grandma needs help", message: "x" }, headers: auth });
		expect(await unread()).toBe(before + 1);
	});

	it("a No is a No, and an old question can't be answered", async () => {
		const { helper, answer, ask } = await ready();
		const id = await ask();
		await answer(id, "declined");
		expect(await helper.json("GET", `/api/help/${id}`)).toEqual({ state: "declined" });
		expect((await answer(id, "open", LET_IN)).status).toBe(409);
		const late = await ask();
		await env.DB.prepare("UPDATE help_visits SET created=created-600 WHERE id=?").bind(late).run();
		expect((await answer(late, "open", LET_IN)).status).toBe(409);
		expect(await helper.json("GET", `/api/help/${late}`)).toEqual({ state: "no_answer" });
	});

	it("ends when the member is removed, when someone else connects, and after two hours", async () => {
		const { helper, fid, answer, ask } = await ready();
		await helper.post(`/api/families/${fid}/invites`, { email: "ana@example.com" });
		const ana = await signIn(w, "ana@example.com");
		const anaId = (await ana.json("GET", "/api/me")).helper.id;
		const state = (id: number) => env.DB.prepare("SELECT state FROM help_visits WHERE id=?").bind(id).first("state");
		const one = await ask(ana);
		await answer(one, "open", LET_IN);
		const two = await ask(helper);
		expect(await state(one)).toBe("ended");
		await answer(two, "open", LET_IN);
		await env.DB.prepare("UPDATE help_visits SET created=created-7300 WHERE id=?").bind(two).run();
		expect(await helper.json("GET", `/api/help/${two}`)).toEqual({ state: "ended" });
		const three = await ask(ana);
		await answer(three, "open", LET_IN);
		expect((await helper.delete(`/api/families/${fid}/members/${anaId}`)).status).toBe(200);
		expect(await state(three)).toBe("ended");
		expect((await ana.get(`/api/help/${three}`)).status).toBe(404);
	});

	it("needs a PC that has it, is online, and answers only its own requests", async () => {
		const { helper, did, answer, ask, ws } = await ready();
		const id = await ask();
		const other = await familyWithPc(w, "eve@example.com");
		expect((await other.pc.req("POST", "/api/device/help", { json: { id, state: "open", ...LET_IN }, headers: other.auth })).status).toBe(409);
		expect((await other.helper.json("POST", `/api/devices/${other.did}/connect`, {})).code).toBe("help_not_set_up");
		expect((await answer(id, "open", { rustdesk_id: "1", password: "short" })).status).toBe(400);
		ws.close();
		await expect.poll(async () => (await helper.json("POST", `/api/devices/${did}/connect`, {})).code).toBe("pc_offline");
	});

	it("only asks the PC about connecting without a Yes", async () => {
		const { helper, did, got } = await ready();
		await helper.post(`/api/devices/${did}/unattended`, { on: true });
		await expect.poll(() => got.at(-1)).toEqual({ type: "unattended", on: true, from: "Sam" });
		expect((await helper.json("GET", "/api/me")).families[0].devices[0].report.remote.unattended).toBe(false); // until the PC says so
	});
});

// ---------- a passkey made of WebCrypto ----------

const enc = new TextEncoder();
const join = (...p: Uint8Array[]) => Uint8Array.from(p.flatMap((x) => [...x]));
const sha = async (d: Uint8Array) => new Uint8Array(await crypto.subtle.digest("SHA-256", d));
const bytes = (n: number, ...head: number[]) => [...head, n >> 8, n & 255];

class SoftKey {
	id = crypto.getRandomValues(new Uint8Array(16));
	keys!: CryptoKeyPair;
	count = 0;
	static async make() {
		const k = new SoftKey();
		k.keys = (await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"])) as CryptoKeyPair;
		return k;
	}
	client = (type: string, challenge: string, origin: string) => enc.encode(JSON.stringify({ type, challenge, origin, crossOrigin: false }));
	async auth(rp: string, flags: number, more = new Uint8Array()) {
		return join(await sha(enc.encode(rp)), Uint8Array.of(flags, 0, 0, 0, ++this.count), more);
	}
	async create(challenge: string, { origin = BASE, rp = "alo.example" } = {}) {
		const raw = new Uint8Array((await crypto.subtle.exportKey("raw", this.keys.publicKey)) as ArrayBuffer);
		// COSE: {1: 2, 3: -7, -1: 1, -2: x, -3: y}
		const cose = join(Uint8Array.of(0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32), raw.slice(1, 33), Uint8Array.of(0x22, 0x58, 32), raw.slice(33));
		const data = await this.auth(rp, 0x45, join(new Uint8Array(16), Uint8Array.from(bytes(16)), this.id, cose));
		const text = (s: string) => join(Uint8Array.of(0x60 + s.length), enc.encode(s));
		const att = join(Uint8Array.of(0xa3), text("fmt"), text("none"), text("attStmt"), Uint8Array.of(0xa0), text("authData"), Uint8Array.from(bytes(data.length, 0x59)), data);
		return { id: b64u(this.id), rawId: b64u(this.id), type: "public-key", clientExtensionResults: {},
			response: { clientDataJSON: b64u(this.client("webauthn.create", challenge, origin)), attestationObject: b64u(att), transports: ["internal"] } };
	}
	async get(challenge: string, { origin = BASE, rp = "alo.example", flags = 0x05 } = {}) {
		const data = await this.auth(rp, flags);
		const client = this.client("webauthn.get", challenge, origin);
		const rs = new Uint8Array(await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, this.keys.privateKey, join(data, await sha(client))));
		const int = (v: Uint8Array) => {
			let n = [...v];
			while (n.length > 1 && n[0] === 0 && n[1] < 128) n = n.slice(1);
			if (n[0] >= 128) n = [0, ...n];
			return [2, n.length, ...n];
		};
		const body = [...int(rs.slice(0, 32)), ...int(rs.slice(32))];
		return { id: b64u(this.id), rawId: b64u(this.id), type: "public-key", clientExtensionResults: {},
			response: { clientDataJSON: b64u(client), authenticatorData: b64u(data), signature: b64u(Uint8Array.from([0x30, body.length, ...body])) } };
	}
}
const challenge = async (c: Client, kind: string) => (await c.json("POST", "/api/passkeys/options", { for: kind })).challenge as string;

describe("passkeys", () => {
	it("a sign-in alone can't connect, invite, remove or switch protections off", async () => {
		const { helper, fid, did } = await ready();
		await confirmed(false);
		const tries: [string, string, unknown?][] = [
			["POST", `/api/devices/${did}/connect`, {}],
			["POST", `/api/devices/${did}/unattended`, { on: true }],
			["POST", `/api/families/${fid}/invites`, { email: "thief@example.com" }],
			["POST", `/api/families/${fid}/members/1/owner`, {}],
			["DELETE", `/api/families/${fid}/members/1`],
			["DELETE", `/api/devices/${did}`],
			["PATCH", `/api/devices/${did}`, { settings: { scan_enabled: false } }],
			["PATCH", `/api/devices/${did}`, { settings: { ask_before_acting: 0 } }],
		];
		for (const [method, path, json] of tries) {
			const r = await helper.req(method, path, json === undefined ? {} : { json });
			expect([path, r.status, (await r.json<any>()).code]).toEqual([path, 403, "passkey_add"]);
		}
		expect((await helper.patch(`/api/devices/${did}`, { settings: { chimes: false } })).status).toBe(200); // ordinary settings don't
	});

	it("works end to end, and a stolen email can't add its own", async () => {
		const { helper, ask } = await ready();
		await confirmed(false);
		const key = await SoftKey.make();
		expect((await helper.post("/api/passkeys/add", await key.create(await challenge(helper, "add")))).status).toBe(200);
		expect(await ask()).toBeGreaterThan(0); // making one counts as confirming
		expect(w.emails.at(-1)![1]).toContain("passkey was added");

		// someone who reads the email signs in: no way past the passkey
		await confirmed(false);
		const thief = await signIn(w, "sam@example.com");
		await confirmed(false);
		expect((await thief.json("POST", "/api/passkeys/options", { for: "add" })).code).toBe("passkey_use");
		const theirs = await SoftKey.make();
		expect((await thief.post("/api/passkeys/add", await theirs.create("AAAA"))).status).toBe(403);
		expect((await thief.post("/api/passkeys/use", await theirs.get(await challenge(thief, "use")))).status).toBe(400);

		// the real one confirms this sign-in only
		expect((await helper.post("/api/passkeys/use", await key.get(await challenge(helper, "use")))).status).toBe(200);
		expect(await ask()).toBeGreaterThan(0);
		expect(await ask(thief)).toBe(undefined);
	});

	it("refuses replays, other sites, other people's keys and a missing fingerprint", async () => {
		const { helper } = await ready();
		const key = await SoftKey.make();
		await helper.post("/api/passkeys/add", await key.create(await challenge(helper, "add")));
		const use = async (r: unknown) => (await helper.post("/api/passkeys/use", r)).status;
		const good = await key.get(await challenge(helper, "use"));
		expect(await use(good)).toBe(200);
		expect(await use(good)).toBe(400); // the challenge is spent
		await challenge(helper, "use");
		expect(await use(good)).toBe(400); // and doesn't fit a new one
		expect(await use(await key.get(await challenge(helper, "use"), { origin: "https://evil.example" }))).toBe(400);
		expect(await use(await key.get(await challenge(helper, "use"), { rp: "evil.example" }))).toBe(400);
		expect(await use(await key.get(await challenge(helper, "use"), { flags: 0x01 }))).toBe(400); // touched, but not verified
		expect(await use(await key.get(await challenge(helper, "add")))).toBe(400); // a challenge for making one
		const eve = await signIn(w, "eve@example.com");
		expect((await eve.post("/api/passkeys/use", await key.get(await challenge(eve, "use")))).status).toBe(400);
	});
});
