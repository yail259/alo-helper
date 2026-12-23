// Server tests: sign-in, families, adding a PC by code, the Claude pass-through (driven by the
// real Anthropic SDK), caps, alerts and push, the live connection, and that families can't see each other.
import Anthropic from "@anthropic-ai/sdk";
import { env } from "cloudflare:test";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BASE, call, Client, familyWithPc, signIn, world, type World } from "./helpers";
import { checkQuietPcs, checkRequestBody } from "../src/index";

let w: World;
let upstream: Request[];
let decided: { auth: string | null; body: any }[];

const TABLES = ["families", "helpers", "memberships", "invites", "login_links", "sessions", "devices", "usage", "events", "event_reads", "push_subs", "waitlist", "rate", "signup_emails", "device_reports"];

beforeEach(async () => {
	await env.DB.batch(TABLES.map((t) => env.DB.prepare(`DELETE FROM ${t}`))); // every test starts with an empty database
	w = world();
	upstream = [];
	decided = [];
	vi.spyOn(globalThis, "fetch").mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
		const req = new Request(input, init);
		if (!req.url.startsWith("https://upstream.test/")) throw new Error(`unexpected fetch ${req.url}`);
		upstream.push(req.clone());
		const body: any = await req.json();
		if (req.url.endsWith("/decide")) {
			decided.push({ auth: req.headers.get("authorization"), body });
			return Response.json({ id: "gen-dec-1", model: body.model + "-20261014", answers: { yes: { type: "noul", noul: 0.97 } }, usage: { input_tokens: 3500, output_tokens: 0, cost: 0.0125 } });
		}
		if (body.stream) {
			const events = [
				{ type: "message_start", message: { id: "msg_s", type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 1_000_000, output_tokens: 1 } } },
				{ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
				{ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "Hel" } },
				{ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "lo!" } },
				{ type: "content_block_stop", index: 0 },
				{ type: "message_delta", delta: { stop_reason: "end_turn", stop_sequence: null }, usage: { output_tokens: 100_000 } },
				{ type: "message_stop" },
			];
			const sse = events.map((e) => `event: ${e.type}\ndata: ${JSON.stringify(e)}\n\n`).join("");
			return new Response(sse, { headers: { "content-type": "text/event-stream", "request-id": "req_s" } });
		}
		return Response.json(
			{
				id: "msg_1",
				type: "message",
				role: "assistant",
				model: body.model,
				content: [{ type: "text", text: "Hello!" }],
				stop_reason: "end_turn",
				stop_sequence: null,
				usage: { input_tokens: 1_000_000, output_tokens: 100_000 },
			},
			{ headers: { "request-id": "req_1" } },
		);
	});
});
afterEach(() => vi.restoreAllMocks());

const sdkFor = (apiKey: string) =>
	new Anthropic({ baseURL: `${BASE}/claude`, apiKey, maxRetries: 0, fetch: (url: any, init: any) => call(new Request(url, init)) });

describe("Alo server", () => {
	it("limits sign-in to allowed emails", async () => {
		const client = new Client();
		await client.post("/api/auth/request", { email: "stranger@example.com" });
		expect(w.emails).toEqual([]); // nothing sent, same answer given
		expect((await client.get("/api/me")).status).toBe(401);
	});

	it("lets in emails added to the sign-up list, with no redeploy", async () => {
		const client = new Client();
		await env.DB.prepare("INSERT INTO signup_emails (email, added) VALUES (?, 0)").bind("newbie@example.com").run();
		await client.post("/api/auth/request", { email: "Newbie@Example.com" });
		expect(w.emails.map((e) => e[0])).toEqual(["newbie@example.com"]);
		await env.DB.prepare("DELETE FROM signup_emails").run();
		await env.DB.prepare("INSERT INTO signup_emails (email, added) VALUES ('*', 0)").run();
		await client.post("/api/auth/request", { email: "anyone@example.com" });
		expect(w.emails.map((e) => e[0])).toEqual(["newbie@example.com", "anyone@example.com"]);
	});

	it("adds a PC by code and serves its config", async () => {
		const { helper, fid, pc, auth } = await familyWithPc(w);
		const cfg = await (await pc.get("/api/device/config", { headers: auth })).json<any>();
		expect(cfg).toMatchObject({ status: "active", helper_name: "Sam", person_name: "Grandma" });
		const device = (await helper.json("GET", "/api/me")).families[0].devices[0];
		expect(device.rustdesk_id).toBe("123456789");
		expect(device.has_remote_password).toBe(true);
		// a wrong code is refused, and guessing is rate-limited
		for (let i = 0; i < 9; i++) expect((await helper.post(`/api/families/${fid}/devices/claim`, { code: "000000" })).status).toBe(404);
		expect((await helper.post(`/api/families/${fid}/devices/claim`, { code: "000000" })).status).toBe(429);
	});

	it("encrypts the remote password and logs who viewed it", async () => {
		const { helper, fid, did } = await familyWithPc(w);
		const raw = await env.DB.prepare("SELECT rustdesk_password_enc AS p FROM devices WHERE id=?").bind(did).first<string>("p");
		expect(raw).not.toContain("Secret-PW-1");
		expect(await helper.json("GET", `/api/devices/${did}/remote`)).toEqual({ rustdesk_id: "123456789", password: "Secret-PW-1" });
		const events = (await helper.json("GET", `/api/families/${fid}/events`)).events;
		expect(events[0].kind).toBe("remote_viewed");
		expect(events[0].title).toContain("Sam");
	});

	it("never opens remote help or drops a protection quietly", async () => {
		const { helper, fid, did, pc, auth } = await familyWithPc(w);
		await helper.post(`/api/families/${fid}/invites`, { email: "ana@example.com" });
		const ana = await signIn(w, "ana@example.com");
		await helper.post("/api/push/subscribe", { endpoint: "https://push.example/sam", keys: { p256dh: "x", auth: "y" } });
		w.pushes.length = 0;
		await ana.json("GET", `/api/devices/${did}/remote`);
		expect(w.pushes.map((p) => p[1].title)).toEqual(["ana@example.com opened remote help for Grandma's PC"]);
		await helper.json("GET", `/api/devices/${did}/remote`); // your own doesn't buzz your phone
		await ana.patch(`/api/devices/${did}`, { settings: { chimes: false } });
		await ana.patch(`/api/devices/${did}`, { settings: { scan_enabled: false } });
		await ana.patch(`/api/devices/${did}`, { settings: { scan_enabled: false } }); // already off
		const said = w.pushes.filter((p) => (p[0] as any[]).length).map((p) => p[1]);
		expect(said.length).toBe(2);
		expect(said[1]).toMatchObject({ body: "Now off: the scam check." });
		// the PC itself may replace its details; nobody without its key may
		expect((await pc.post("/api/device/remote", { rustdesk_id: "9", rustdesk_password: "new" })).status).toBe(401);
		expect((await pc.req("POST", "/api/device/remote", { json: { rustdesk_id: "987", rustdesk_password: "new" }, headers: auth })).status).toBe(200);
		expect(await helper.json("GET", `/api/devices/${did}/remote`)).toEqual({ rustdesk_id: "987", password: "new" });
	});

	it("won't let another site finish a sign-in, or name a pricier fallback model", async () => {
		const c = new Client();
		for (const headers of [{ "sec-fetch-site": "cross-site" }, { origin: "https://evil.example" }] as Record<string, string>[])
			expect((await c.req("POST", "/auth/verify", { form: { token: "x" }, headers })).status).toBe(403);
		const page = await c.get("/auth/verify?token=x");
		expect(page.headers.get("content-security-policy")).toContain("frame-ancestors 'none'");
		const base = { model: "claude-haiku-5-5", max_tokens: 10 };
		expect(checkRequestBody({ ...base, fallbacks: [{ model: "claude-fable-5-2" }] })).toBe("fallback model not allowed");
		expect(checkRequestBody({ ...base, fallbacks: "default" })).toBe(null);
	});

	it("passes the SDK through and enforces the spending cap", async () => {
		const { helper, did, token } = await familyWithPc(w);
		await helper.patch(`/api/devices/${did}`, { daily_cap_usd: 1 });
		const sdk = sdkFor(token);
		const msg: any = await sdk.beta.messages.create({
			model: "claude-opus-5-5",
			max_tokens: 1000,
			betas: ["server-side-fallback-2026-07-01"],
			fallbacks: "default",
			messages: [{ role: "user", content: "hi" }],
		} as any);
		expect(msg.content[0].text).toBe("Hello!");
		const sent = upstream.at(-1)!;
		expect(sent.headers.get("x-api-key")).toBe("sk-real-key");
		expect(sent.headers.get("anthropic-beta")).toBe("server-side-fallback-2026-07-01");
		// $4 + $2 = $6 spent, over the $1 cap: refused, and the family is told once
		await expect(
			sdk.messages.create({ model: "claude-opus-5-5", max_tokens: 1000, messages: [{ role: "user", content: "hi" }] }),
		).rejects.toBeInstanceOf(Anthropic.RateLimitError);
		expect(String(w.pushes.at(-1)![1].title)).toMatch(/^Grandma's helper reached/);
		expect((await helper.json("GET", "/api/me")).families[0].devices[0].today_cost).toBe(6);
	});

	it("streams replies straight through and still counts what they cost", async () => {
		const { helper, token } = await familyWithPc(w);
		const sdk = sdkFor(token);
		const seen: string[] = [];
		const stream = sdk.messages.stream({ model: "claude-haiku-5-5", max_tokens: 1000, messages: [{ role: "user", content: "hi" }] });
		stream.on("text", (t) => seen.push(t));
		const msg: any = await stream.finalMessage();
		expect(seen).toEqual(["Hel", "lo!"]);
		expect(msg.content[0].text).toBe("Hello!");
		// Haiku: 1M in at $0.10 + 100k out at $0.50/M = $0.15
		expect((await helper.json("GET", "/api/me")).families[0].devices[0].today_cost).toBeCloseTo(0.15, 5);
	});

	it("asks the decision model one yes/no question about a screenshot, and counts it", async () => {
		const { helper, token } = await familyWithPc(w);
		const pc = new Client();
		const auth = { Authorization: `Bearer ${token}` };
		const shot = "data:image/jpeg;base64,/9j/4AAQSkZJRg==";
		const res = await (await pc.post("/api/device/decide", { image: shot, question: "Is there a scam on screen?" }, { headers: auth })).json();
		expect(res).toEqual({ yes: 0.97 });
		expect(decided.length).toBe(1);
		expect(decided[0].auth).toBe("Bearer sk-or-test");
		expect(decided[0].body).toEqual({
			model: "typesafe/jev-1.14",
			state: [{ type: "image_url", image_url: { url: shot } }],
			questions: { yes: { type: "noul", instructions: "Is there a scam on screen?" } },
			provider: { zdr: true },
		});
		expect((await helper.json("GET", "/api/me")).families[0].devices[0].today_cost).toBeCloseTo(0.0125, 4);
		// only a screenshot and a question get through, and only from a paired PC
		expect((await pc.post("/api/device/decide", { image: "https://evil.test/x.png", question: "q" }, { headers: auth })).status).toBe(400);
		expect((await pc.post("/api/device/decide", { image: shot, question: "q" })).status).toBe(401);
	});

	it("stores only the family's own choices, so new model defaults reach every PC", async () => {
		const { helper, token } = await familyWithPc(w);
		const did = (await helper.json("GET", "/api/me")).families[0].devices[0].id;
		// an older row that froze every default, including an old everyday model
		await env.DB.prepare("UPDATE devices SET settings=?").bind(JSON.stringify({ main_model: "claude-opus-5-5", font_size: 26 })).run();
		await helper.patch(`/api/devices/${did}`, { settings: { speech_speed: 1.1 } });
		const stored = JSON.parse(((await env.DB.prepare("SELECT settings FROM devices").first()) as any).settings);
		expect(stored).toEqual({ font_size: 26, speech_speed: 1.1 });
		const cfg: any = await (await new Client().get("/api/device/config", { headers: { Authorization: `Bearer ${token}` } })).json();
		expect(cfg.main_model).toBe("claude-haiku-5-5");
		expect(cfg.font_size).toBe(26);
	});

	it("lets the PC change hearing and speaking settings, never the safety ones", async () => {
		const { token } = await familyWithPc(w);
		const pc = new Client();
		const headers = { Authorization: `Bearer ${token}` };
		const res: any = await (await pc.req("PATCH", "/api/device/settings", { headers,
			json: { settings: { end_pause: 1.2, help_key: "media", ask_before_acting: false, scan_enabled: false, main_model: "x" } } })).json();
		expect(res.settings.end_pause).toBe(1.2);
		expect(res.settings.help_key).toBe("media");
		expect(res.settings.ask_before_acting).toBe(true);
		const stored = JSON.parse(((await env.DB.prepare("SELECT settings FROM devices").first()) as any).settings);
		expect(stored).toEqual({ end_pause: 1.2, help_key: "media" });
		const bad = await pc.req("PATCH", "/api/device/settings", { headers, json: { settings: { help_key: "ctrl+alt+del" } } });
		expect(bad.status).toBe(400);
	});

	it("tells the family once when a PC has been off for two days", async () => {
		await familyWithPc(w);
		const threeDaysAgo = Date.now() / 1000 - 3 * 86400;
		await env.DB.prepare("UPDATE devices SET last_seen=?").bind(threeDaysAgo).run();
		expect(await checkQuietPcs(env as any)).toBe(1);
		const ev: any = await env.DB.prepare("SELECT * FROM events WHERE kind='offline'").first();
		expect(ev.title).toBe("Grandma's computer has been off for 3 days");
		expect(await checkQuietPcs(env as any)).toBe(0); // once per quiet spell
		await env.DB.prepare("UPDATE devices SET last_seen=?, offline_alerted=?").bind(Date.now() / 1000, threeDaysAgo).run();
		expect(await checkQuietPcs(env as any)).toBe(0); // seen again recently: nothing to say
	});

	it("warns the family once when today's spending passes 80% of the cap", async () => {
		const { helper, fid, did, token } = await familyWithPc(w);
		await helper.patch(`/api/devices/${did}`, { daily_cap_usd: 1 });
		const sdk = sdkFor(token);
		const ask = () => sdk.messages.create({ model: "claude-haiku-5-5", max_tokens: 100, messages: [{ role: "user", content: "hi" }] });
		const warnings = async () =>
			(await helper.json("GET", `/api/families/${fid}/events`)).events.filter((e: any) => e.kind === "cap_warning");
		for (let i = 0; i < 5; i++) await ask(); // $0.15 each: $0.75, under 80%
		expect(await warnings()).toEqual([]);
		await ask(); // $0.90: past 80%
		const [warning] = await warnings();
		expect(warning.title).toBe("Grandma's helper has used 80% of today's spending limit");
		expect(String(w.pushes.at(-1)![1].title)).toBe(warning.title);
		await ask(); // $1.05: no second warning
		await expect(ask()).rejects.toBeInstanceOf(Anthropic.RateLimitError);
		expect((await warnings()).length).toBe(1);
	});

	it("sends fix-it commands and spoken messages to the PC", async () => {
		const { helper, fid, did, auth } = await familyWithPc(w);
		// PC offline: not sent, but answered with an id
		const off = await helper.json("POST", `/api/devices/${did}/command`, { name: "restart" });
		expect(off.sent).toBe(false);
		expect(off.id).toMatch(/^[\w-]{10}$/);
		expect((await helper.post(`/api/devices/${did}/command`, { name: "format_c" })).status).toBe(400);
		expect((await helper.post(`/api/devices/${did}/command`, { name: "say", text: "  " })).status).toBe(400);
		expect((await helper.post(`/api/devices/${did}/command`, { name: "say", text: "x".repeat(301) })).status).toBe(400);
		expect((await helper.req("POST", `/api/devices/${did}/command`, { form: { name: "restart" } })).status).toBe(415);
		// another family's helper can't, and nor can someone signed out
		const eve = await signIn(w, "eve@example.com");
		expect((await eve.post(`/api/devices/${did}/command`, { name: "restart" })).status).toBe(404);
		expect((await new Client().post(`/api/devices/${did}/command`, { name: "restart" })).status).toBe(401);
		// online: the exact message goes down the live line
		const resp = await call(new Request(`${BASE}/api/device/ws`, { headers: { Upgrade: "websocket", ...auth } }));
		const ws = resp.webSocket!;
		const got: any[] = [];
		ws.addEventListener("message", (e) => {
			got.push(JSON.parse(e.data as string));
		});
		ws.accept();
		await vi.waitFor(() => expect(got.length).toBe(1));
		const r = await helper.json("POST", `/api/devices/${did}/command`, { name: "say", text: " Dinner is at six. " });
		expect(r.sent).toBe(true);
		await vi.waitFor(() => expect(got.length).toBe(2));
		expect(got[1]).toEqual({ type: "command", id: r.id, name: "say", text: "Dinner is at six.", from: "Sam" });
		const t = await helper.json("POST", `/api/devices/${did}/command`, { name: "self_test", text: "ignored" });
		await vi.waitFor(() => expect(got.length).toBe(3));
		expect(got[2]).toEqual({ type: "command", id: t.id, name: "self_test", from: "Sam" });
		ws.close();
		const titles = (await helper.json("GET", `/api/families/${fid}/events`)).events.filter((e: any) => e.kind === "command").map((e: any) => e.title);
		expect(titles).toEqual(["Sam asked Grandma's PC to run a self-test", "Sam sent a message to read aloud", "Sam asked Grandma's PC to restart Alo"]);
		expect((await helper.json("GET", "/api/me")).families[0].unread).toBe(0); // a record, not an alert
	});

	it("keeps the PC's latest self-test and device list for the family app", async () => {
		const { helper, fid, pc, auth } = await familyWithPc(w);
		const device = async () => (await helper.json("GET", "/api/me")).families[0].devices[0];
		expect((await device()).report).toEqual({ self_test: null, devices: null });
		const devices = { mics: ["Realtek Mic", "USB Headset"], speakers: ["Speakers"], using_mic: "USB Headset", using_speaker: "Speakers", version: "0.1.12" };
		expect((await pc.post("/api/device/report", { kind: "devices", data: devices }, { headers: auth })).status).toBe(200);
		const passing = { results: [{ check: "Microphone", ok: true, detail: "hears you" }], at: 1765600000 };
		await pc.post("/api/device/report", { kind: "self_test", data: passing }, { headers: auth });
		let report = (await device()).report;
		expect(report.devices).toMatchObject(devices);
		expect(report.devices.at).toBeGreaterThan(Date.now() / 1000 - 60);
		expect(report.self_test.results).toEqual(passing.results);
		const events = async () => (await helper.json("GET", `/api/families/${fid}/events`)).events.filter((e: any) => e.kind === "self_test");
		expect(await events()).toEqual([]); // all passed: nothing to say
		// a failed check replaces the old result and tells the family (no push)
		const n = w.pushes.length;
		const failing = { results: [{ check: "Microphone", ok: false, detail: "No sound from USB Headset" }, { check: "Internet", ok: true, detail: "" }], at: 1765600100 };
		await pc.post("/api/device/report", { kind: "self_test", data: failing }, { headers: auth });
		report = (await device()).report;
		expect(report.self_test.results.map((r: any) => r.ok)).toEqual([false, true]);
		const [ev] = await events();
		expect(ev.title).toBe("Grandma's PC self-test found a problem");
		expect(ev.message).toBe("Microphone: No sound from USB Headset");
		expect(w.pushes.length).toBe(n);
		// sizes are checked, strings trimmed to 200, unknown kinds and strangers refused
		const long = await pc.post("/api/device/report", { kind: "devices", data: { ...devices, version: "v".repeat(500) } }, { headers: auth });
		expect(long.status).toBe(200);
		expect((await device()).report.devices.version.length).toBe(200);
		expect((await pc.post("/api/device/report", { kind: "devices", data: { mics: Array(41).fill("m") } }, { headers: auth })).status).toBe(400);
		expect((await pc.post("/api/device/report", { kind: "self_test", data: { results: "all good" } }, { headers: auth })).status).toBe(400);
		expect((await pc.post("/api/device/report", { kind: "secrets", data: {} }, { headers: auth })).status).toBe(400);
		expect((await pc.post("/api/device/report", { kind: "devices", data: devices })).status).toBe(401);
	});

	it("checks the microphone, speaker and quiet-hours settings", async () => {
		const { helper, did, token } = await familyWithPc(w);
		const s = (await helper.json("GET", "/api/me")).families[0].devices[0].settings;
		expect(s).toMatchObject({ mic_device: "auto", speaker_device: "auto", quiet_hours: "off", night_quieter: true });
		const set = (settings: object) => helper.patch(`/api/devices/${did}`, { settings });
		for (const ok of ["21:30-07:00", "00:00-06:15", "off"]) expect((await set({ quiet_hours: ok })).status).toBe(200);
		for (const bad of ["9pm-7am", "24:00-07:00", "21:30", "21:30-21:30", "", 5]) expect((await set({ quiet_hours: bad })).status).toBe(400);
		expect((await set({ mic_device: "x".repeat(201) })).status).toBe(400);
		const res = await (await set({ mic_device: "USB Headset", speaker_device: "", night_quieter: false, quiet_hours: "22:00-07:00" })).json<any>();
		expect(res.settings).toMatchObject({ mic_device: "USB Headset", speaker_device: "auto", night_quieter: false, quiet_hours: "22:00-07:00" });
		// the person at the PC may change these too
		const pcRes: any = await (await new Client().req("PATCH", "/api/device/settings", {
			headers: { Authorization: `Bearer ${token}` }, json: { settings: { mic_device: "Realtek Mic", quiet_hours: "off" } } })).json();
		expect(pcRes.settings).toMatchObject({ mic_device: "Realtek Mic", quiet_hours: "off", night_quieter: false });
	});

	it("rejects other uses of the proxy", async () => {
		const { token } = await familyWithPc(w);
		const sdk = sdkFor(token);
		const base = { model: "claude-haiku-5-5", max_tokens: 100, messages: [{ role: "user" as const, content: "x" }] };
		for (const extra of [
			{ model: "claude-fable-5-2" },
			{ max_tokens: 20000 },
			{ tools: [{ type: "web_search_20260318", name: "web_search" }] },
		])
			await expect(sdk.messages.create({ ...base, ...extra } as any)).rejects.toBeInstanceOf(Anthropic.BadRequestError);
		await expect(sdkFor("stolen?").messages.create(base)).rejects.toBeInstanceOf(Anthropic.AuthenticationError);
		expect(upstream).toEqual([]);
	});

	it("turns alerts into events and pushes", async () => {
		const { helper, fid, pc, auth } = await familyWithPc(w);
		await helper.post("/api/push/subscribe", { endpoint: "https://push.example/abc", keys: { p256dh: "k", auth: "a" } });
		await pc.post("/api/device/alert", { title: "Possible scam", message: "Fake virus pop-up", urgent: true, kind: "scam" }, { headers: auth });
		const [subs, payload] = w.pushes.at(-1)!;
		expect(subs[0].endpoint).toBe("https://push.example/abc");
		expect(payload.urgent).toBe(true);
		expect(w.emails.some((e) => e[1] === "Urgent: Possible scam")).toBe(true); // urgent also emails
		expect((await helper.json("GET", "/api/me")).families[0].unread).toBe(1);
		const events = (await helper.json("GET", `/api/families/${fid}/events`)).events;
		await helper.post(`/api/families/${fid}/events/read`, { last_id: events[0].id });
		expect((await helper.json("GET", "/api/me")).families[0].unread).toBe(0);
		// questions go to the activity feed without a push
		const n = w.pushes.length;
		await pc.post("/api/device/activity", { question: "How do I print?", answer: "Press Ctrl and P." }, { headers: auth });
		expect(w.pushes.length).toBe(n);
		expect((await helper.json("GET", "/api/me")).families[0].devices[0].last_question.title).toBe("How do I print?");
	});

	it("keeps families apart", async () => {
		const { fid, did } = await familyWithPc(w);
		const eve = await signIn(w, "eve@example.com");
		const eveFid = (await eve.json("POST", "/api/families", { name: "Eve's" })).id;
		expect((await eve.get(`/api/families/${fid}/events`)).status).toBe(404);
		expect((await eve.get(`/api/devices/${did}/remote`)).status).toBe(404);
		expect((await eve.patch(`/api/devices/${did}`, { person_name: "x" })).status).toBe(404);
		expect((await eve.post(`/api/families/${fid}/invites`, { email: "eve@example.com" })).status).toBe(404);
		expect((await eve.post(`/api/families/${eveFid}/devices/claim`, { code: "123" })).status).toBe(404);
		expect((await eve.json("GET", "/api/me")).families.map((f: any) => f.name)).toEqual(["Eve's"]);
	});

	it("lets an invited helper join on sign-in", async () => {
		const { helper, fid, pc, auth, did } = await familyWithPc(w);
		await helper.post(`/api/families/${fid}/invites`, { email: "alex@example.com" });
		const alex = await signIn(w, "alex@example.com"); // allowed because invited
		const fam = (await alex.json("GET", "/api/me")).families[0];
		expect(fam.id).toBe(fid);
		expect(fam.role).toBe("helper");
		expect((await alex.delete(`/api/devices/${did}`)).status).toBe(403); // only owners can disconnect PCs
		await alex.patch("/api/me", { name: "Alex" });
		expect((await (await pc.get("/api/device/config", { headers: auth })).json<any>()).helper_name).toBe("Sam and Alex");
		// and the owner can cancel an invite by email address
		await helper.post(`/api/families/${fid}/invites`, { email: "jo@example.com" });
		expect((await helper.json("GET", "/api/me")).families[0].invites).toEqual(["jo@example.com"]);
		await helper.delete(`/api/families/${fid}/invites/${encodeURIComponent("jo@example.com")}`);
		expect((await helper.json("GET", "/api/me")).families[0].invites).toEqual([]);
	});

	it("needs JSON for writes", async () => {
		const helper = await signIn(w, "sam@example.com");
		expect((await helper.req("POST", "/api/families", { form: { name: "x" } })).status).toBe(415);
	});

	it("keeps a live connection to the PC", async () => {
		const { helper, did, pc, auth } = await familyWithPc(w);
		const resp = await call(new Request(`${BASE}/api/device/ws`, { headers: { Upgrade: "websocket", ...auth } }));
		expect(resp.status).toBe(101);
		const ws = resp.webSocket!;
		const got: any[] = [];
		let closed: CloseEvent | null = null;
		ws.addEventListener("message", (e) => {
			got.push(JSON.parse(e.data as string));
		});
		ws.addEventListener("close", (e) => {
			closed = e;
		});
		ws.accept();
		await vi.waitFor(() => expect(got.length).toBe(1));
		expect(got[0].type).toBe("settings");
		expect((await helper.json("GET", "/api/me")).families[0].devices[0].online).toBe(true);
		// the PC's pings keep its "last seen" fresh
		await env.DB.prepare("UPDATE devices SET last_seen=1 WHERE id=?").bind(did).run();
		ws.send("ping");
		await vi.waitFor(async () => {
			const row = await env.DB.prepare("SELECT last_seen FROM devices WHERE id=?").bind(did).first<any>();
			expect(row.last_seen).toBeGreaterThan(Date.now() / 1000 - 60);
		});
		await helper.patch(`/api/devices/${did}`, { settings: { font_size: 30, scan_enabled: false } });
		await vi.waitFor(() => expect(got.length).toBe(2));
		expect(got[1]).toMatchObject({ font_size: 30, scan_enabled: false });
		expect((await helper.json("POST", `/api/devices/${did}/connect`, {})).announced).toBe(true);
		await helper.get(`/api/devices/${did}/remote`); // opening the password is what's announced, not the button
		await vi.waitFor(() => expect(got.length).toBe(3));
		expect(got[2].text).toContain("Sam is connecting");
		await helper.delete(`/api/devices/${did}`);
		await vi.waitFor(() => expect(closed).not.toBeNull());
		expect(closed!.code).toBe(4001); // closed: the PC was disconnected
		expect((await pc.get("/api/device/config", { headers: auth })).status).toBe(401);
		// a removed or unknown PC can't open the line again
		expect((await call(new Request(`${BASE}/api/device/ws`, { headers: { Upgrade: "websocket", ...auth } }))).status).toBe(403);
	});

	it("takes the landing page's waitlist form", async () => {
		const c = new Client();
		expect((await c.post("/api/waitlist", { email: "nope" })).status).toBe(400);
		const ok = { email: "Ann@Example.com", who: "A grandparent", computer: "Mac", note: "x".repeat(5000) };
		expect(await c.json("POST", "/api/waitlist", ok)).toEqual({ ok: true });
		expect(await c.json("POST", "/api/waitlist", { ...ok, computer: "Windows laptop or desktop" })).toEqual({ ok: true });
		const rows = (await env.DB.prepare("SELECT email, computer, note FROM waitlist").all<any>()).results;
		expect(rows.map((r) => [r.email, r.computer, r.note.length])).toEqual([["ann@example.com", "Windows laptop or desktop", 600]]);
		for (let i = 0; i < 8; i++) await c.post("/api/waitlist", ok);
		expect((await c.post("/api/waitlist", ok)).status).toBe(429);
		// a plain form post works too
		const r = await new Client().req("POST", "/api/waitlist", {
			form: { email: "bo@example.com", who: "A grandparent", computer: "Windows" },
			headers: { "cf-connecting-ip": "203.0.113.9" },
		});
		expect(await r.json()).toEqual({ ok: true });
	});

	it("answers unknown paths with 404 and health checks with ok", async () => {
		expect((await new Client().get("/api/nothing")).status).toBe(404);
		expect(await new Client().json("GET", "/health")).toEqual({ ok: true });
	});

	it("takes each new build from GitHub and serves the installers and latest.json", async () => {
		const post = (path: string, body?: BodyInit, token = "test-upload-token") =>
			call(new Request(`${BASE}${path}`, { method: "POST", body, headers: { "X-Upload-Token": token } }));
		expect((await post("/upload/start?name=Alo-Setup.exe", undefined, "wrong")).status).toBe(404);
		expect((await call(new Request(`${BASE}/upload/start?name=Alo-Setup.exe`, { method: "POST" }))).status).toBe(404);
		expect((await post("/upload/start?name=evil.exe")).status).toBe(400);

		// big files go up in parts
		const { id } = (await (await post("/upload/start?name=Alo-Update-0.1.7.exe")).json()) as { id: string };
		const q = encodeURIComponent(id);
		const part = await (await post(`/upload/part?name=Alo-Update-0.1.7.exe&id=${q}&n=1`, "MZ fake installer")).json();
		expect(await (await post(`/upload/done?name=Alo-Update-0.1.7.exe&id=${q}`, JSON.stringify([part]))).json()).toEqual({ size: 17 });
		// latest.json in one go
		expect((await post("/upload/put?name=latest.json", JSON.stringify({ version: "0.1.7" }))).status).toBe(200);

		const r = await call(new Request(`${BASE}/download/Alo-Update-0.1.7.exe`));
		expect(r.status).toBe(200);
		expect(r.headers.get("Content-Disposition")).toContain("Alo-Update-0.1.7.exe");
		expect(await r.text()).toBe("MZ fake installer");
		const latest = await call(new Request(`${BASE}/download/latest.json`));
		expect(latest.headers.get("Cache-Control")).toBe("no-cache");
		expect(await latest.json()).toEqual({ version: "0.1.7" });
		expect((await call(new Request(`${BASE}/download/Alo-Setup.exe`))).status).toBe(404);
		expect((await call(new Request(`${BASE}/download/secrets.txt`))).status).toBe(404);
		// the Mac's own files
		expect((await post("/upload/put?name=Alo-Mac.dmg", "dmg bytes")).status).toBe(200);
		expect((await post("/upload/put?name=Alo-Update-0.3.4.tar.gz", "gz bytes")).status).toBe(200);
		expect((await post("/upload/put?name=latest-mac.json", JSON.stringify({ version: "0.3.4" }))).status).toBe(200);
		const dmg = await call(new Request(`${BASE}/download/Alo-Mac.dmg`));
		expect(dmg.headers.get("Content-Type")).toBe("application/x-apple-diskimage");
		expect(dmg.headers.get("Content-Disposition")).toContain("Alo-Mac.dmg");
		expect((await call(new Request(`${BASE}/download/Alo-Update-0.3.4.tar.gz`))).headers.get("Content-Type")).toBe("application/gzip");
		expect(await (await call(new Request(`${BASE}/download/latest-mac.json`))).json()).toEqual({ version: "0.3.4" });
	});

	it("forgets a PC that was uninstalled with its data", async () => {
		const { helper, fid, pc, auth } = await familyWithPc(w);
		expect((await pc.post("/api/device/forget", {}, { headers: auth })).status).toBe(200);
		expect((await pc.post("/api/device/alert", { title: "x" }, { headers: auth })).status).not.toBe(200);
		const { events } = await helper.json("GET", `/api/families/${fid}/events`);
		expect(events[0].kind).toBe("device_removed");
		expect(events[0].message).toContain("uninstalled");
	});

	it("lets an owner delete the family's history, and only with a JSON request", async () => {
		const { helper, fid, pc, auth } = await familyWithPc(w);
		await pc.post("/api/device/activity", { question: "how do I zoom", answer: "press ctrl plus" }, { headers: auth });
		expect((await helper.delete(`/api/families/${fid}/events`)).status).toBe(415);
		const res: any = await (await helper.req("DELETE", `/api/families/${fid}/events`, { json: {} })).json();
		expect(res.deleted).toBeGreaterThan(0);
		const { events } = await helper.json("GET", `/api/families/${fid}/events`);
		expect(events.map((e: any) => e.kind)).toEqual(["history_cleared"]);
		// someone else can't
		const other = await signIn(w, "eve@example.com");
		expect((await other.req("DELETE", `/api/families/${fid}/events`, { json: {} })).status).not.toBe(200);
	});

	it("keeps one crash line per PC, cut to 300 characters", async () => {
		const { pc, auth, did } = await familyWithPc(w);
		expect((await pc.post("/api/device/report", { kind: "crash", data: { line: "x".repeat(500), version: "0.2.10" } }, { headers: auth })).status).toBe(200);
		const row: any = await env.DB.prepare("SELECT data FROM device_reports WHERE device_id=? AND kind='crash'").bind(did).first();
		expect(JSON.parse(row.data)).toEqual({ line: "x".repeat(300), version: "0.2.10" });
	});
});
