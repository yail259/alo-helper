/**
 * Alo server: the broker between a senior's PC and their family's helper app, on Cloudflare Workers.
 *
 * Families are the unit: helpers (you, a sibling) and devices (Grandma's PC) belong to a family.
 * - Helpers sign in with an emailed link and use the web app at /app/ (static files in public/).
 * - A new PC registers itself and shows a 6-digit code; a helper enters the code to add it.
 * - PCs send Claude requests through here (the API key never leaves the server), with an
 *   allow-list, a daily spending cap and a cost log. Screenshots are passed through, never stored.
 * - Alerts from a PC become events in the family inbox and push notifications to every helper.
 * - Each PC keeps a live connection (a Durable Object, see live.ts), for online status, instant
 *   settings and "Sam is connecting".
 *
 * Secrets: ANTHROPIC_API_KEY, SECRET_KEY, SIGNUP_EMAILS (optional; `npm run signups` is the usual way), VAPID_PUBLIC_KEY, VAPID_PRIVATE_KEY,
 * VAPID_SUBJECT, MAIL_FROM (and the EMAIL binding). `npm run keys` makes SECRET_KEY and the VAPID keys.
 */
import { DB } from "./db";
import { outbox, pushConfigured, type PushSub } from "./notify";
import * as passkeys from "./passkeys";
import { open, seal } from "./secret";
import { summarise, type ActivityRow } from "./stats";
import {
	bodyOf,
	daysAgo,
	EMAIL_RE,
	HttpError,
	joinNames,
	json,
	newToken,
	now,
	round4,
	sha,
	sixDigits,
	str,
	today,
	type Env,
	type Row,
} from "./util";

export { DeviceLink } from "./live";

const ANTHROPIC_URL = "https://api.anthropic.com/v1/messages";
const ALLOWED_MODELS = new Set(["claude-opus-5-5", "claude-haiku-5-5", "claude-sonnet-5-5"]);
const ALLOWED_FALLBACKS = new Set([...ALLOWED_MODELS, "claude-opus-4-8", "claude-opus-5", "claude-sonnet-5"]);
const ALLOWED_BETAS = new Set(["server-side-fallback-2026-07-01"]);
const MAX_TOKENS_CAP = 16000;
const SESSION_DAYS = 60;
const LOGIN_LINK_MINUTES = 20;
const CODE_HOURS = 1; // the PC shows a fresh one by itself when it runs out

// $ per million tokens: [input, output, cache write, cache read]. Estimates for the cost log.
const PRICES: Record<string, [number, number, number, number]> = {
	"claude-opus-5-5": [4.0, 20.0, 5.0, 0.2],
	"claude-sonnet-5-5": [2.0, 10.0, 2.5, 0.1],
	"claude-haiku-5-5": [0.1, 0.5, 0.125, 0.01],
};

const DEFAULT_SETTINGS = {
	scan_enabled: true,
	scan_interval_seconds: 60,
	ask_before_acting: true,
	voice_yes_for_low_risk: true,
	wake_word: true,
	language: "en",
	share_questions: true,
	speech_speed: 0.9,
	font_size: 22,
	chimes: true,
	alo_volume: 1.0,
	end_pause: 0.8,
	interrupt: true,
	auto_volume: true,
	help_key: "rctrl",
	sentence_gap: 0.25,
	main_model: "claude-haiku-5-5", // everyday help: fast; it asks the expert model when it needs to
	expert_model: "claude-opus-5-5", // when the everyday model hands over, and the scam watch's second look
	watch_model: "typesafe/jev-1.14", // the scam watch's quick look: a decision model, via /api/device/decide
	decision_model: "claude-opus-5-5", // read by 0.1.10 only
	scan_model: "claude-haiku-5-5", // read by 0.1.9 and older
	effort: "low",
	mic_device: "auto", // a microphone name from the PC's "devices" report, or "auto"
	speaker_device: "auto",
	quiet_hours: "off", // or "HH:MM-HH:MM" (the PC's local time)
	night_quieter: true, // speak a little more quietly late in the evening
};
type SettingRule = ["bool"] | ["int" | "float", number, number] | ["one_of", ...string[]] | ["text", number] | ["hours"];
const SETTING_RULES: Record<string, SettingRule> = {
	language: ["one_of", "en", "zh", "auto"],
	scan_enabled: ["bool"],
	ask_before_acting: ["bool"],
	voice_yes_for_low_risk: ["bool"],
	wake_word: ["bool"],
	share_questions: ["bool"],
	scan_interval_seconds: ["int", 20, 3600],
	speech_speed: ["float", 0.6, 1.4],
	font_size: ["int", 14, 40],
	chimes: ["bool"],
	alo_volume: ["float", 0.3, 1.5],
	end_pause: ["float", 0.5, 2.0],
	interrupt: ["bool"],
	auto_volume: ["bool"],
	help_key: ["one_of", "off", "rctrl", "f8", "f9", "pause", "media"],
	sentence_gap: ["float", 0, 1],
	mic_device: ["text", 200],
	speaker_device: ["text", 200],
	quiet_hours: ["hours"],
	night_quieter: ["bool"],
};
// "off" or a from-to pair like "21:30-07:00" (may wrap past midnight; from and to must differ)
const HOURS_RE = /^([01]\d|2[0-3]):[0-5]\d-([01]\d|2[0-3]):[0-5]\d$/;
// What the person at the PC may change from Alo's own settings window. Safety choices (asking before
// acting, the scam watch, sharing questions) stay with the family.
const PC_EDITABLE = ["language", "wake_word", "speech_speed", "font_size", "chimes", "alo_volume", "end_pause",
	"interrupt", "auto_volume", "help_key", "sentence_gap", "mic_device", "speaker_device", "quiet_hours", "night_quieter"];
// Events that are just a record (no notification, not counted as unread)
const QUIET_KINDS = ["question", "device_added", "device_removed", "remote_viewed", "connect", "visit", "unattended", "passkey_added", "command"];

export function estimateCost(model: string, usage: Row): number {
	const [pIn, pOut, pWrite, pRead] = PRICES[model] ?? PRICES["claude-opus-5-5"];
	return (
		((usage.input_tokens ?? 0) * pIn +
			(usage.output_tokens ?? 0) * pOut +
			(usage.cache_creation_input_tokens ?? 0) * pWrite +
			(usage.cache_read_input_tokens ?? 0) * pRead) /
		1_000_000
	);
}

/** Only the kind of request the helper app makes is allowed through. */
export function checkRequestBody(body: Row): string | null {
	if (!ALLOWED_MODELS.has(body.model)) return "model not allowed";
	if (!Number.isInteger(body.max_tokens) || body.max_tokens > MAX_TOKENS_CAP) return "max_tokens too large";
	if ("stream" in body && typeof body.stream !== "boolean") return "stream must be true or false";
	for (const key of ["mcp_servers", "container", "speed"]) if (key in body) return `${key} not allowed`;
	// a fallback may only name models we allow (and price)
	const fallbacks = body.fallbacks;
	if (fallbacks !== undefined && fallbacks !== "default" && !(Array.isArray(fallbacks) && fallbacks.every((f) => ALLOWED_FALLBACKS.has(f?.model))))
		return "fallback model not allowed";
	const tools = body.tools ?? [];
	if (!Array.isArray(tools)) return "tools must be a list";
	for (const tool of tools) {
		const type = tool && typeof tool === "object" ? tool.type : "?";
		if (type !== undefined && type !== null && type !== "custom") return "server tools not allowed";
	}
	return null;
}

function cleanSettings(current: Row, changes: unknown): Row {
	const out = { ...current };
	if (!changes || typeof changes !== "object") return out;
	for (const [key, value] of Object.entries(changes)) {
		const rule = SETTING_RULES[key];
		if (!rule) continue;
		if (rule[0] === "bool") {
			out[key] = Boolean(value);
			continue;
		}
		if (rule[0] === "text") {
			if (typeof value !== "string" || value.length > rule[1]) throw new HttpError(400, `${key} is not valid`);
			out[key] = value.trim() || "auto";
			continue;
		}
		if (rule[0] === "hours") {
			const v = typeof value === "string" ? value.trim() : "";
			if (!(v === "off" || (HOURS_RE.test(v) && v.slice(0, 5) !== v.slice(6)))) throw new HttpError(400, `${key} is not valid`);
			out[key] = v;
			continue;
		}
		if (rule[0] === "one_of") {
			if (typeof value !== "string" || !rule.slice(1).includes(value)) throw new HttpError(400, `${key} is not valid`);
			out[key] = value;
			continue;
		}
		const n = typeof value === "number" ? value : typeof value === "string" && value.trim() ? Number(value) : NaN;
		if (!Number.isFinite(n)) throw new HttpError(400, `${key} is not valid`);
		const v = rule[0] === "int" ? Math.trunc(n) : n;
		out[key] = Math.max(rule[1], Math.min(v, rule[2]));
	}
	return out;
}

// Only what the family chose is stored; everything else (models, effort) always comes from the defaults,
// so a new default reaches every PC. (Older rows stored every default; those extra keys are ignored.)
const savedSettings = (d: Row): Row =>
	Object.fromEntries(Object.entries(JSON.parse(d.settings || "{}")).filter(([k]) => k in SETTING_RULES));
const settingsOf = (d: Row) => ({ ...DEFAULT_SETTINGS, ...savedSettings(d) });

// ---------------------------------------------------------------------------------------------

/** What one request needs: bindings, the database and the address it came in on. */
class Ctx {
	readonly db: DB;
	readonly url: URL;
	constructor(
		readonly env: Env,
		readonly request: Request,
	) {
		this.db = new DB(env.DB);
		this.url = new URL(request.url);
	}

	/** Counts a day of activity for retention (`who` 'd:<id>' or 'h:<id>'). Counts only, no content. */
	async noteActive(who: string, kind: "on" | "ask" | "open", add = false): Promise<void> {
		if (add)
			await this.db.run(
				"INSERT INTO activity (who, day, kind, n) VALUES (?,?,?,1) ON CONFLICT(who, day, kind) DO UPDATE SET n=n+1",
				who,
				today(),
				kind,
			);
		else await this.db.run("INSERT OR IGNORE INTO activity (who, day, kind, n) VALUES (?,?,?,1)", who, today(), kind);
	}

	/** A PC talked to the server: one 'on' row per day (only a write when the day changed). */
	async notePcSeen(d: Row): Promise<void> {
		if (!d.family_id) return;
		const lastDay = d.last_seen ? new Date(d.last_seen * 1000).toISOString().slice(0, 10) : "";
		if (lastDay !== today()) await this.noteActive(`d:${d.id}`, "on");
	}

	get publicUrl(): string {
		return (this.env.PUBLIC_URL || this.url.origin).replace(/\/+$/, "");
	}

	get clientIp(): string {
		return this.request.headers.get("cf-connecting-ip") ?? "?";
	}

	link(deviceId: number) {
		return this.env.LINKS.get(this.env.LINKS.idFromName(String(deviceId)));
	}

	// ---------------- helper authentication ----------------

	/** The hash of this sign-in's token, once currentHelper has checked it. */
	session = "";

	async currentHelper(): Promise<Row> {
		const token = cookie(this.request, "hs");
		if (token) {
			this.session = await sha(token);
			const row = await this.db.one(
				"SELECT h.* FROM sessions s JOIN helpers h ON h.id=s.helper_id WHERE s.token_hash=? AND s.expires>?",
				this.session,
				now(),
			);
			if (row) {
				await this.noteActive(`h:${row.id}`, "open");
				return row;
			}
		}
		throw new HttpError(401, "sign in needed");
	}

	/** JSON-only writes: a page on another site can't send these, which blocks cross-site forgery. */
	async helperWrite(): Promise<Row> {
		const helper = await this.currentHelper();
		if (!(this.request.headers.get("content-type") ?? "").startsWith("application/json")) throw new HttpError(415, "send JSON");
		return helper;
	}

	/** A write that needs the passkey as well: remote help, and who is in the family. */
	async protectedWrite(): Promise<Row> {
		const helper = await this.currentHelper();
		if (this.request.method !== "DELETE" && !(this.request.headers.get("content-type") ?? "").startsWith("application/json"))
			throw new HttpError(415, "send JSON");
		await passkeys.requireVerified(this.db, helper, this.session);
		return helper;
	}

	get site(): passkeys.Site {
		return passkeys.siteOf(this.publicUrl);
	}

	async membership(helperId: number, familyId: number): Promise<string> {
		const row = await this.db.one("SELECT role FROM memberships WHERE family_id=? AND helper_id=?", familyId, helperId);
		if (!row) throw new HttpError(404, "family not found");
		return row.role;
	}

	async requireOwner(helperId: number, familyId: number): Promise<void> {
		if ((await this.membership(helperId, familyId)) !== "owner") throw new HttpError(403, "only a family owner can do that");
	}

	async deviceForHelper(deviceId: number, helperId: number): Promise<Row> {
		const d = await this.db.one("SELECT * FROM devices WHERE id=? AND status='active'", deviceId);
		if (!d) throw new HttpError(404, "PC not found");
		await this.membership(helperId, d.family_id);
		return d;
	}

	async signupAllowed(email: string): Promise<boolean> {
		if (
			(await this.db.one("SELECT 1 FROM helpers WHERE email=?", email)) ||
			(await this.db.one("SELECT 1 FROM invites WHERE email=?", email))
		)
			return true;
		if (await this.db.one("SELECT 1 FROM signup_emails WHERE email IN (?, '*')", email)) return true;
		const allowed = (this.env.SIGNUP_EMAILS ?? "").trim();
		if (allowed === "*") return true;
		return allowed
			.split(",")
			.map((e) => e.trim().toLowerCase())
			.filter(Boolean)
			.includes(email);
	}

	// ---------------- overview ----------------

	async deviceSummary(d: Row): Promise<Row> {
		const days = await this.db.q(
			"SELECT day, SUM(requests) AS r, SUM(cost_usd) AS c FROM usage WHERE device_id=? AND day>=? GROUP BY day ORDER BY day",
			d.id,
			daysAgo(6),
		);
		const lastQ = await this.db.one(
			"SELECT title, created FROM events WHERE device_id=? AND kind='question' ORDER BY id DESC LIMIT 1",
			d.id,
		);
		const t = today();
		return {
			id: d.id,
			person_name: d.person_name,
			computer_name: d.computer_name,
			status: d.status,
			online: await this.link(d.id).online(),
			last_seen: d.last_seen,
			today_cost: round4(days.filter((x) => x.day === t).reduce((s, x) => s + x.c, 0)),
			week: days.map((x) => ({ day: x.day, requests: x.r, cost: round4(x.c) })),
			daily_cap_usd: d.daily_cap_usd,
			settings: settingsOf(d),
			last_question: lastQ ?? null,
			report: await this.reports(d.id),
		};
	}

	/** The latest self-test and device list the PC sent (POST /api/device/report), with when they arrived. */
	async reports(deviceId: number): Promise<Row> {
		const out: Row = { self_test: null, devices: null, remote: null };
		for (const r of await this.db.q("SELECT kind, data, at FROM device_reports WHERE device_id=?", deviceId))
			if (r.kind in out) out[r.kind] = { ...JSON.parse(r.data), at: r.at };
		return out;
	}

	// ---------------- events, push and the live line ----------------

	async addEvent(
		familyId: number,
		deviceId: number | null,
		kind: string,
		title: string,
		message = "",
		{ urgent = false, push = true, except = 0 } = {}, // except: the helper who did it, who needn't be told
	): Promise<number> {
		const eid = await this.db.insert(
			"INSERT INTO events (family_id, device_id, kind, title, message, urgent, created) VALUES (?,?,?,?,?,?,?)",
			familyId,
			deviceId,
			kind,
			title.slice(0, 200),
			message.slice(0, 4000),
			urgent ? 1 : 0,
			now(),
		);
		if (push) {
			const subs = await this.db.q(
				"SELECT p.* FROM push_subs p JOIN memberships m ON m.helper_id=p.helper_id WHERE m.family_id=? AND m.helper_id<>?",
				familyId,
				except,
			);
			const results = await outbox.push(this.env, subs.map(asSub), {
				title,
				body: message.slice(0, 300),
				urgent,
				url: "/app/",
				tag: `event-${eid}`,
			});
			for (const [i, r] of results.entries()) if (r === "gone") await this.db.run("DELETE FROM push_subs WHERE endpoint=?", subs[i].endpoint);
			if (urgent) {
				for (const m of await this.db.q(
					"SELECT h.email FROM memberships m JOIN helpers h ON h.id=m.helper_id WHERE m.family_id=?",
					familyId,
				))
					await outbox.email(this.env, m.email, `Urgent: ${title}`, `${message}\n\nOpen the app: ${this.publicUrl}/app/`);
			}
		}
		return eid;
	}

	async sendLive(deviceId: number, message: Row): Promise<boolean> {
		try {
			return await this.link(deviceId).send(JSON.stringify(message));
		} catch (e) {
			console.warn("live send failed:", e);
			return false;
		}
	}

	async deviceConfig(d: Row): Promise<Row> {
		if (d.status !== "active") return { status: d.status, match_code: d.match_code };
		const names = (
			await this.db.q(
				"SELECT h.name, h.email FROM memberships m JOIN helpers h ON h.id=m.helper_id WHERE m.family_id=? ORDER BY m.role DESC, h.id",
				d.family_id,
			)
		).map((r) => r.name || r.email.split("@")[0]);
		return { status: "active", person_name: d.person_name, helper_name: joinNames(names), ...settingsOf(d) };
	}

	async sendSettingsToFamily(familyId: number): Promise<void> {
		for (const d of await this.db.q("SELECT * FROM devices WHERE family_id=? AND status='active'", familyId))
			await this.sendLive(d.id, { type: "settings", ...(await this.deviceConfig(d)) });
	}

	/** Ends every visit in progress that matches; the PC switches RustDesk off. */
	async endVisits(where: string, ...args: unknown[]): Promise<void> {
		const open = await this.db.q(`SELECT id, device_id FROM help_visits WHERE state IN ('asking','open') AND ${where}`, ...args);
		for (const v of open) {
			await this.db.run("UPDATE help_visits SET state='ended', password_enc=NULL, updated=? WHERE id=?", now(), v.id);
			await this.sendLive(v.device_id, { type: "help_end", id: v.id });
		}
	}

	// ---------------- device side ----------------

	async deviceFromToken(token: string | null, activeOnly = true): Promise<Row> {
		if (!token) throw new HttpError(401, "missing device token");
		const d = await this.db.one("SELECT * FROM devices WHERE token_hash=?", await sha(token));
		if (!d || d.status === "revoked") throw new HttpError(401, "unknown device");
		if (activeOnly && d.status !== "active") throw new HttpError(403, "this PC hasn't been added to a family yet");
		await this.notePcSeen(d);
		await this.db.run("UPDATE devices SET last_seen=? WHERE id=?", now(), d.id);
		return d;
	}

	async newCode(): Promise<string> {
		for (;;) {
			const code = sixDigits();
			if (!(await this.db.one("SELECT 1 FROM devices WHERE status='pending' AND match_code=? AND code_expires>?", code, now())))
				return code;
		}
	}
}

const asSub = (s: Row): PushSub => ({ endpoint: s.endpoint, keys: { p256dh: s.p256dh, auth: s.auth } });
const who = (helper: Row) => helper.name || helper.email;

function cookie(request: Request, name: string): string | null {
	for (const part of (request.headers.get("cookie") ?? "").split(";")) {
		const [k, ...v] = part.trim().split("=");
		if (k === name) return v.join("=");
	}
	return null;
}

function bearer(request: Request): string | null {
	const auth = request.headers.get("authorization") ?? "";
	const i = auth.indexOf(" ");
	return i > 0 ? auth.slice(i + 1) : null;
}

function html(body: string, status = 200): Response {
	return new Response(body, { status, headers: { "content-type": "text/html; charset=utf-8" } });
}

/** A small page in Alo's look (the sign-in button, an expired link, a missing page). `body` is trusted HTML. */
function brandPage(title: string, body: string, status = 200, face = "alo"): Response {
	return html(
		`<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>${title} · Alo</title><meta name="theme-color" content="#f5f0e8"><link rel="icon" href="/favicon.svg?v=amber" type="image/svg+xml">
<link rel="preconnect" href="https://fonts.googleapis.com"><link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Hanken+Grotesk:wght@400;500;600&family=Instrument+Serif:ital@1&display=swap" rel="stylesheet">
<style>
*{box-sizing:border-box}html{background:#f5f0e8;color:#2b2520;font:400 18px/1.55 "Hanken Grotesk",system-ui,"Segoe UI",sans-serif;-webkit-font-smoothing:antialiased}
body{margin:0;min-height:100svh;display:grid;place-items:center;padding:24px}
main{width:min(440px,100%);background:#fffdf9;border:1px solid rgb(43 37 32/.13);border-radius:22px;padding:34px 30px 30px;text-align:center;box-shadow:0 18px 40px -26px rgb(43 37 32/.45)}
img{width:84px;height:84px;display:block;margin:0 auto 14px}
h1{font:italic 400 34px/1.1 "Instrument Serif",Georgia,serif;letter-spacing:-.01em;margin:0 0 10px}
p{margin:0 0 20px;color:#6b6157}
button,.btn{display:inline-flex;align-items:center;justify-content:center;min-height:54px;padding:0 30px;border:0;border-radius:14px;background:#f5a524;color:#2b2520;font:600 18px/1 "Hanken Grotesk",system-ui,sans-serif;text-decoration:none;cursor:pointer;width:100%}
button:hover,.btn:hover{background:#e8961a}button:focus-visible,.btn:focus-visible{outline:3px solid rgb(245 165 36/.55);outline-offset:3px}
small{display:block;margin-top:16px;color:#8f857a;font-size:15px}a{color:#2b2520}
@media (prefers-color-scheme:dark){html{background:#1d1915;color:#f3ece2}main{background:#27211c;border-color:rgb(255 245 230/.13)}p{color:#b5aa9c}a{color:#f3ece2}}
</style></head><body><main><img src="/img/${face}.svg" alt="">${body}</main></body></html>`,
		status,
	);
}

// ---------------------------------------------------------------------------------------------
// Routes. Each handler gets the request context and the numbers captured from its path.

type Handler = (c: Ctx, ...ids: number[]) => Promise<Response>;
const routes: [string, RegExp, Handler][] = [];
const on = (method: string, path: string, handler: Handler) =>
	routes.push([method, new RegExp("^" + path.replace(/:\w+/g, "(\\d+)") + "$"), handler]);

// ---------------- sign-in ----------------

on("POST", "/api/auth/request", async (c) => {
	const email = str((await bodyOf(c.request)).email).trim().toLowerCase();
	if (!EMAIL_RE.test(email)) throw new HttpError(400, "Please check the email address.");
	if (!((await c.db.rateOk(`login-ip:${c.clientIp}`, 20, 3600)) && (await c.db.rateOk(`login:${email}`, 5, 3600))))
		throw new HttpError(429, "Too many tries. Please wait a while.");
	if (await c.signupAllowed(email)) {
		const token = newToken();
		await c.db.run("DELETE FROM login_links WHERE expires<?", now());
		await c.db.run("INSERT INTO login_links VALUES (?,?,?)", await sha(token), email, now() + LOGIN_LINK_MINUTES * 60);
		await outbox.email(
			c.env,
			email,
			"Your Alo sign-in link",
			`Open this link to sign in (it works once, for ${LOGIN_LINK_MINUTES} minutes):\n\n` +
				`${c.publicUrl}/auth/verify?token=${token}\n\nIf you didn't ask for this, ignore it.`,
		);
	}
	return json({ sent: true }); // same answer either way, so nobody can probe which emails exist
});

on("GET", "/auth/verify", async (c) => {
	// A button, not an instant sign-in: email security scanners open links automatically,
	// which would use up the one-time link before you click it.
	const safe = (c.url.searchParams.get("token") ?? "").replace(/[^\w-]/g, "");
	return brandPage(
		"Sign in",
		`<h1>Welcome back</h1><p>Press the button to finish signing in to the family app.</p>
<form method="post" action="/auth/verify"><input type="hidden" name="token" value="${safe}"><button>Sign in to Alo</button></form>`,
	);
});

on("POST", "/auth/verify", async (c) => {
	// Only our own button may finish a sign-in: another site could otherwise sign you in to its account,
	// and you'd add their PC to a stranger's family. (Our page sends no referrer, so Origin can be "null".)
	const site = c.request.headers.get("sec-fetch-site"), origin = c.request.headers.get("origin");
	if (site ? site !== "same-origin" && site !== "none" : origin && origin !== "null" && origin !== c.url.origin)
		throw new HttpError(403, "Please open the link from your email again.");
	let token = "";
	try {
		token = str((await c.request.formData()).get("token"));
	} catch {
		// not a form
	}
	const link = token ? await c.db.one("SELECT * FROM login_links WHERE token_hash=? AND expires>?", await sha(token), now()) : null;
	if (!link)
		return brandPage(
			"Link expired",
			`<h1>That link has expired</h1><p>Sign-in links work once, for a little while. Ask for a fresh one and it'll be in your inbox in a moment.</p>
<a class="btn" href="/app/">Get a new link</a>`,
			400,
			"alo-worried",
		);
	await c.db.run("DELETE FROM login_links WHERE token_hash=?", await sha(token));
	const email: string = link.email;
	const helper = await c.db.one("SELECT * FROM helpers WHERE email=?", email);
	const helperId = helper ? helper.id : await c.db.insert("INSERT INTO helpers (email, created) VALUES (?,?)", email, now());
	for (const inv of await c.db.q("SELECT * FROM invites WHERE email=?", email))
		await c.db.run("INSERT OR IGNORE INTO memberships VALUES (?,?,'helper')", inv.family_id, helperId);
	await c.db.run("DELETE FROM invites WHERE email=?", email);
	const session = newToken();
	await c.db.run("INSERT INTO sessions (token_hash, helper_id, expires) VALUES (?,?,?)", await sha(session), helperId, now() + SESSION_DAYS * 86400);
	const secure = c.publicUrl.startsWith("https://") ? "; Secure" : "";
	return new Response(null, {
		status: 303,
		headers: {
			location: "/app/",
			"set-cookie": `hs=${session}; Max-Age=${SESSION_DAYS * 86400}; Path=/; HttpOnly; SameSite=Lax${secure}`,
		},
	});
});

on("POST", "/api/auth/logout", async (c) => {
	await c.helperWrite();
	await c.db.run("DELETE FROM sessions WHERE token_hash=?", await sha(cookie(c.request, "hs") ?? ""));
	return json({ ok: true }, 200, { "set-cookie": "hs=; Max-Age=0; Path=/; HttpOnly; SameSite=Lax" });
});

// ---------------- the helper app: overview ----------------

on("GET", "/api/me", async (c) => {
	const helper = await c.currentHelper();
	const families = [];
	for (const m of await c.db.q(
		"SELECT f.*, m.role FROM memberships m JOIN families f ON f.id=m.family_id WHERE m.helper_id=?",
		helper.id,
	)) {
		const members = await c.db.q(
			"SELECT h.id, h.email, h.name, m.role FROM memberships m JOIN helpers h ON h.id=m.helper_id WHERE m.family_id=? ORDER BY m.role DESC, h.id",
			m.id,
		);
		const invites = (await c.db.q("SELECT email FROM invites WHERE family_id=?", m.id)).map((r) => r.email);
		const devices = await Promise.all(
			(await c.db.q("SELECT * FROM devices WHERE family_id=? AND status='active' ORDER BY id", m.id)).map((d) => c.deviceSummary(d)),
		);
		const read = await c.db.one("SELECT last_read_id FROM event_reads WHERE helper_id=? AND family_id=?", helper.id, m.id);
		const unread = (await c.db.one(
			`SELECT COUNT(*) AS n FROM events WHERE family_id=? AND id>? AND kind NOT IN (${QUIET_KINDS.map(() => "?").join(",")})`,
			m.id,
			read ? read.last_read_id : 0,
			...QUIET_KINDS,
		))!.n;
		families.push({ id: m.id, name: m.name, role: m.role, unread, members, invites, devices });
	}
	return json({
		helper: { id: helper.id, email: helper.email, name: helper.name, passkey: Boolean(await c.db.one("SELECT 1 FROM passkeys WHERE helper_id=?", helper.id)) },
		families,
		push: { configured: pushConfigured(c.env), public_key: c.env.VAPID_PUBLIC_KEY ?? "" },
	});
});

on("PATCH", "/api/me", async (c) => {
	const helper = await c.helperWrite();
	const name = str((await bodyOf(c.request)).name).trim().slice(0, 40);
	await c.db.run("UPDATE helpers SET name=? WHERE id=?", name, helper.id);
	for (const m of await c.db.q("SELECT family_id FROM memberships WHERE helper_id=?", helper.id))
		await c.sendSettingsToFamily(m.family_id); // so the PC says the new name
	return json({ ok: true });
});

// ---------------- families and members ----------------

on("POST", "/api/families", async (c) => {
	const helper = await c.helperWrite();
	const name = str((await bodyOf(c.request)).name).trim().slice(0, 60) || "My family";
	const fid = await c.db.insert("INSERT INTO families (name, created) VALUES (?,?)", name, now());
	await c.db.run("INSERT INTO memberships VALUES (?,?,'owner')", fid, helper.id);
	return json({ id: fid });
});

on("PATCH", "/api/families/:fid", async (c, fid) => {
	const helper = await c.helperWrite();
	await c.requireOwner(helper.id, fid);
	const name = str((await bodyOf(c.request)).name).trim().slice(0, 60);
	if (name) await c.db.run("UPDATE families SET name=? WHERE id=?", name, fid);
	return json({ ok: true });
});

on("POST", "/api/families/:fid/invites", async (c, fid) => {
	const helper = await c.protectedWrite();
	await c.requireOwner(helper.id, fid);
	const email = str((await bodyOf(c.request)).email).trim().toLowerCase();
	if (!EMAIL_RE.test(email)) throw new HttpError(400, "Please check the email address.");
	if (!(await c.db.rateOk(`invite:${helper.id}`, 20, 86400))) throw new HttpError(429, "Too many invites today.");
	const existing = await c.db.one("SELECT id FROM helpers WHERE email=?", email);
	if (existing) await c.db.run("INSERT OR IGNORE INTO memberships VALUES (?,?,'helper')", fid, existing.id);
	else await c.db.run("INSERT OR IGNORE INTO invites VALUES (?,?,?,?)", fid, email, helper.id, now());
	const family = await c.db.one("SELECT name FROM families WHERE id=?", fid);
	await outbox.email(
		c.env,
		email,
		`You've been added to ${family!.name} on Alo`,
		`${who(helper)} added you as a helper for ${family!.name}.\n\nSign in with this email address at ${c.publicUrl}/app/`,
	);
	await c.sendSettingsToFamily(fid);
	return json({ ok: true, added: Boolean(existing) });
});

on("POST", "/api/families/:fid/members/:hid/owner", async (c, fid, hid) => {
	const helper = await c.protectedWrite();
	await c.requireOwner(helper.id, fid);
	await c.db.run("UPDATE memberships SET role='owner' WHERE family_id=? AND helper_id=?", fid, hid);
	return json({ ok: true });
});

on("DELETE", "/api/families/:fid/members/:hid", async (c, fid, hid) => {
	const helper = await c.protectedWrite();
	await c.membership(helper.id, fid);
	if (hid !== helper.id) await c.requireOwner(helper.id, fid);
	const owners = (await c.db.q("SELECT helper_id FROM memberships WHERE family_id=? AND role='owner'", fid)).map((o) => o.helper_id);
	if (owners.length === 1 && owners[0] === hid) throw new HttpError(400, "The family needs an owner. Make someone else an owner first.");
	await c.db.run("DELETE FROM memberships WHERE family_id=? AND helper_id=?", fid, hid);
	await c.endVisits("helper_id=? AND device_id IN (SELECT id FROM devices WHERE family_id=?)", hid, fid);
	await c.sendSettingsToFamily(fid);
	return json({ ok: true });
});

// ---------------- events and push ----------------

on("GET", "/api/families/:fid/events", async (c, fid) => {
	const helper = await c.currentHelper();
	await c.membership(helper.id, fid);
	const before = Number(c.url.searchParams.get("before")) || Number.MAX_SAFE_INTEGER;
	const limit = Math.max(1, Math.min(Number(c.url.searchParams.get("limit")) || 50, 200));
	const events = await c.db.q(
		"SELECT e.*, d.person_name FROM events e LEFT JOIN devices d ON d.id=e.device_id WHERE e.family_id=? AND e.id<? ORDER BY e.id DESC LIMIT ?",
		fid,
		before,
		limit,
	);
	const read = await c.db.one("SELECT last_read_id FROM event_reads WHERE helper_id=? AND family_id=?", helper.id, fid);
	return json({ events, last_read_id: read ? read.last_read_id : 0 });
});

on("DELETE", "/api/families/:fid/events", async (c, fid) => {
	// "Delete history": everything in the family's activity feed (owners only)
	const helper = await c.helperWrite();
	await c.requireOwner(helper.id, fid);
	const gone = (await c.db.one("SELECT count(*) AS n FROM events WHERE family_id=?", fid))!.n;
	await c.db.run("DELETE FROM events WHERE family_id=?", fid);
	await c.db.run("DELETE FROM event_reads WHERE family_id=?", fid);
	await c.addEvent(fid, null, "history_cleared", `${who(helper)} deleted the history`, "", { push: false });
	return json({ deleted: gone });
});

on("POST", "/api/families/:fid/events/read", async (c, fid) => {
	const helper = await c.helperWrite();
	await c.membership(helper.id, fid);
	const lastId = Math.trunc(Number((await bodyOf(c.request)).last_id) || 0);
	await c.db.run(
		`INSERT INTO event_reads VALUES (?,?,?) ON CONFLICT(helper_id, family_id)
		 DO UPDATE SET last_read_id=MAX(last_read_id, excluded.last_read_id)`,
		helper.id,
		fid,
		lastId,
	);
	return json({ ok: true });
});

on("POST", "/api/push/subscribe", async (c) => {
	const helper = await c.helperWrite();
	const sub = await bodyOf(c.request);
	const endpoint = sub.endpoint;
	const keys = sub.keys && typeof sub.keys === "object" ? sub.keys : {};
	if (!(typeof endpoint === "string" && endpoint.startsWith("https://") && keys.p256dh && keys.auth))
		throw new HttpError(400, "bad subscription");
	await c.db.run("INSERT OR REPLACE INTO push_subs VALUES (?,?,?,?,?)", endpoint, helper.id, str(keys.p256dh), str(keys.auth), now());
	return json({ ok: true });
});

on("POST", "/api/push/unsubscribe", async (c) => {
	const helper = await c.helperWrite();
	await c.db.run("DELETE FROM push_subs WHERE endpoint=? AND helper_id=?", str((await bodyOf(c.request)).endpoint), helper.id);
	return json({ ok: true });
});

on("POST", "/api/push/test", async (c) => {
	const helper = await c.helperWrite();
	const subs = await c.db.q("SELECT * FROM push_subs WHERE helper_id=?", helper.id);
	const results = await outbox.push(c.env, subs.map(asSub), { title: "Test notification", body: "Notifications work!", url: "/app/" });
	return json({ sent: results.filter((r) => r === "ok").length, devices: subs.length });
});

// ---------------- devices: the helper side ----------------

on("POST", "/api/families/:fid/devices/claim", async (c, fid) => {
	const helper = await c.helperWrite();
	await c.membership(helper.id, fid);
	const body = await bodyOf(c.request);
	const code = str(body.code).replace(/\D/g, "");
	if (!((await c.db.rateOk(`claim:${helper.id}`, 10, 3600)) && (await c.db.rateOk(`claim-ip:${c.clientIp}`, 20, 3600)))) throw new HttpError(429, "Too many tries. Please wait an hour.");
	let d = await c.db.one("SELECT * FROM devices WHERE status='pending' AND match_code=? AND code_expires>?", code, now());
	if (!d) throw new HttpError(404, "That code didn't match a waiting PC. Check the code on their screen.");
	const person = str(body.person_name).trim().slice(0, 40) || "Grandma";
	await c.db.run("UPDATE devices SET family_id=?, status='active', match_code=NULL, person_name=? WHERE id=?", fid, person, d.id);
	await c.addEvent(fid, d.id, "device_added", `${person}'s PC was added`, `Added by ${who(helper)}.`, { push: false });
	await c.noteActive(`d:${d.id}`, "on"); // its first day (last_seen is already today, so notePcSeen wouldn't)
	d = (await c.db.one("SELECT * FROM devices WHERE id=?", d.id))!;
	await c.sendLive(d.id, { type: "settings", ...(await c.deviceConfig(d)) });
	return json(await c.deviceSummary(d));
});

const PROTECTIONS: Record<string, string> = {
	scan_enabled: "the scam check",
	ask_before_acting: "asking before Alo does things",
};

on("PATCH", "/api/devices/:did", async (c, did) => {
	const helper = await c.helperWrite();
	let d = await c.deviceForHelper(did, helper.id);
	const body = await bodyOf(c.request);
	const before: Row = settingsOf(d);
	const settings = cleanSettings(savedSettings(d), body.settings);
	if (Object.keys(PROTECTIONS).some((k) => before[k] && (settings as Row)[k] === false)) await passkeys.requireVerified(c.db, helper, c.session);
	const person = str(body.person_name ?? d.person_name).trim().slice(0, 40) || d.person_name;
	let cap = d.daily_cap_usd;
	if ("daily_cap_usd" in body) {
		const n = Number(body.daily_cap_usd);
		if (body.daily_cap_usd === null || body.daily_cap_usd === "" || !Number.isFinite(n)) throw new HttpError(400, "daily cap is not valid");
		cap = Math.max(0.1, Math.min(n, 50));
	}
	await c.db.run("UPDATE devices SET settings=?, person_name=?, daily_cap_usd=? WHERE id=?", JSON.stringify(settings), person, cap, did);
	d = (await c.db.one("SELECT * FROM devices WHERE id=?", did))!;
	await c.sendLive(did, { type: "settings", ...(await c.deviceConfig(d)) });
	// Turning a protection off is never silent: the rest of the family hears who did it.
	const after: Row = settingsOf(d);
	const off = Object.keys(PROTECTIONS).filter((k) => before[k] && !after[k]).map((k) => PROTECTIONS[k]);
	if (off.length)
		await c.addEvent(d.family_id, did, "safety_off", `${who(helper)} turned off a safety setting on ${d.person_name}'s PC`, `Now off: ${off.join(", ")}.`, { except: helper.id });
	return json(await c.deviceSummary(d));
});

on("DELETE", "/api/devices/:did", async (c, did) => {
	const helper = await c.protectedWrite();
	const d = await c.deviceForHelper(did, helper.id);
	await c.requireOwner(helper.id, d.family_id);
	await c.endVisits("device_id=?", did);
	await c.db.run("UPDATE devices SET status='revoked' WHERE id=?", did);
	try {
		await c.link(did).revoke();
	} catch (e) {
		console.warn("revoke failed:", e);
	}
	await c.addEvent(d.family_id, did, "device_removed", `${d.person_name}'s PC was disconnected`, `By ${who(helper)}.`, { push: false });
	return json({ ok: true });
});

// ---------------- remote help ----------------
// RustDesk on their PC is off. A family member asks (with their passkey), the person at the PC presses Yes,
// the PC switches RustDesk on with a password made for this visit, and off again when it's over.

const ASK_SECONDS = 130; // the card on the PC gives up a little sooner
const VISIT_SECONDS = 2 * 3600; // the PC ends it by itself then too
const whoIsIt = (helper: Row) => helper.name || helper.email;

on("POST", "/api/devices/:did/connect", async (c, did) => {
	const helper = await c.protectedWrite();
	const d = await c.deviceForHelper(did, helper.id);
	const remote = (await c.reports(did)).remote;
	if (!remote?.available) throw new HttpError(409, "Remote help isn't set up on that PC.", "help_not_set_up");
	if (!(await c.link(did).online())) throw new HttpError(409, "Their PC is offline.", "pc_offline");
	if (!(await c.db.rateOk(`help:${did}`, 12, 3600))) throw new HttpError(429, "Too many requests to this PC. Please wait a while, or call them.");
	await c.endVisits("device_id=?", did); // one visit at a time
	const id = await c.db.insert("INSERT INTO help_visits (device_id, helper_id, state, created, updated) VALUES (?,?,'asking',?,?)", did, helper.id, now(), now());
	await c.sendLive(did, { type: "help_ask", id, from: whoIsIt(helper).slice(0, 60) });
	await c.addEvent(d.family_id, did, "connect", `${who(helper)} asked to connect to ${d.person_name}'s PC`,
		"If you didn't expect this, call them, and check who is in your family group.", { except: helper.id });
	return json({ id });
});

/** A visit, for the one person who asked for it. */
async function visitOf(c: Ctx, id: number, helper: Row): Promise<Row> {
	const v = await c.db.one("SELECT * FROM help_visits WHERE id=? AND helper_id=?", id, helper.id);
	if (!v) throw new HttpError(404, "Not Found");
	await c.deviceForHelper(v.device_id, helper.id); // still in the family
	const old = now() - v.created;
	if ((v.state === "asking" && old > ASK_SECONDS) || (v.state === "open" && old > VISIT_SECONDS)) {
		await c.endVisits("id=?", id);
		return { ...v, state: v.state === "asking" ? "no_answer" : "ended", password_enc: null };
	}
	return v;
}

on("GET", "/api/help/:id", async (c, id) => {
	const v = await visitOf(c, id, await c.currentHelper());
	if (v.state !== "open" || c.url.searchParams.has("only-state")) return json({ state: v.state });
	await passkeys.requireVerified(c.db, { id: v.helper_id }, c.session); // the sign-in that asked, not just the account
	return json({ state: v.state, rustdesk_id: v.rustdesk_id, password: v.password_enc && c.env.SECRET_KEY ? await open(c.env.SECRET_KEY, v.password_enc) : null });
});

on("POST", "/api/help/:id/end", async (c, id) => {
	await visitOf(c, id, await c.helperWrite());
	await c.endVisits("id=?", id);
	return json({ ok: true });
});

// "Connect when nobody's there": asked here, but decided on the PC itself, by someone pressing Yes. Switching it
// back off needs nobody.
on("POST", "/api/devices/:did/unattended", async (c, did) => {
	const helper = await c.protectedWrite();
	const d = await c.deviceForHelper(did, helper.id);
	const wanted = (await bodyOf(c.request)).on === true;
	if (!(await c.db.rateOk(`unattended:${did}`, 10, 3600))) throw new HttpError(429, "Too many requests to this PC. Please wait a while.");
	const sent = await c.sendLive(did, { type: "unattended", on: wanted, from: whoIsIt(helper).slice(0, 60) });
	if (!sent) throw new HttpError(409, "Their PC is offline.", "pc_offline");
	await c.addEvent(d.family_id, did, "unattended", wanted
		? `${who(helper)} asked to connect to ${d.person_name}'s PC without anyone pressing Yes`
		: `${who(helper)} switched off connecting without a Yes on ${d.person_name}'s PC`,
		wanted ? "It only starts if someone at the PC agrees." : "", { except: helper.id });
	return json({ sent });
});

// The PC's answers. A visit only moves forward: asking, then open or not, then ended.
const HELP_ANSWERS: Record<string, string[]> = {
	open: ["asking"],
	declined: ["asking"],
	no_answer: ["asking"],
	unavailable: ["asking"],
	failed: ["asking"],
	ended: ["asking", "open"],
};

on("POST", "/api/device/help", async (c) => {
	const d = await c.deviceFromToken(bearer(c.request));
	const body = await bodyOf(c.request);
	const state = str(body.state);
	if (!Object.hasOwn(HELP_ANSWERS, state)) throw new HttpError(400, "unknown answer");
	const v = await c.db.one("SELECT v.*, h.name, h.email FROM help_visits v JOIN helpers h ON h.id=v.helper_id WHERE v.id=? AND v.device_id=?", Number(body.id) || 0, d.id);
	if (!v || !HELP_ANSWERS[state].includes(v.state) || (v.state === "asking" && now() - v.created > ASK_SECONDS + 100))
		throw new HttpError(409, "that request is over");
	let sealed: string | null = null, rid: string | null = null;
	if (state === "open") {
		rid = str(body.rustdesk_id).replace(/\D/g, "").slice(0, 16);
		const password = str(body.password);
		if (!rid || password.length < 12 || !c.env.SECRET_KEY) throw new HttpError(400, "send the ID and the password");
		sealed = await seal(c.env.SECRET_KEY, password);
	}
	await c.db.run("UPDATE help_visits SET state=?, rustdesk_id=?, password_enc=?, updated=? WHERE id=?", state, rid, sealed, now(), v.id);
	const name = whoIsIt(v), pc = `${d.person_name}'s PC`;
	const said: Record<string, string> = {
		open: `${name} was let in to ${pc}`,
		declined: `${name} wasn't let in to ${pc}`,
		ended: v.state === "open" ? `${name}'s visit to ${pc} ended` : "",
	};
	if (said[state]) await c.addEvent(d.family_id, d.id, "visit", said[state], "", { push: state === "open", except: v.helper_id });
	return json({ ok: true });
});

// ---------------- passkeys ----------------

on("POST", "/api/passkeys/options", async (c) => {
	const helper = await c.helperWrite();
	const kind = (await bodyOf(c.request)).for === "add" ? "add" : "use";
	// the first passkey is free; another needs one you already have, or a stolen email could add its own
	if (kind === "add" && (await c.db.one("SELECT 1 FROM passkeys WHERE helper_id=?", helper.id))) await passkeys.requireVerified(c.db, helper, c.session);
	return json(await passkeys.options(c.db, c.site, helper, c.session, kind));
});

on("POST", "/api/passkeys/add", async (c) => {
	const helper = await c.helperWrite();
	if (await c.db.one("SELECT 1 FROM passkeys WHERE helper_id=?", helper.id)) await passkeys.requireVerified(c.db, helper, c.session);
	await passkeys.add(c.db, c.site, helper, c.session, await bodyOf(c.request));
	await outbox.email(c.env, helper.email, "A passkey was added to your Alo account",
		"A passkey was just added to your Alo account. It allows remote help and changes to your family group.\n\nIf that wasn't you, someone may be reading your email: change its password, and ask whoever runs your Alo to remove the passkey.");
	for (const m of await c.db.q("SELECT family_id FROM memberships WHERE helper_id=?", helper.id))
		await c.addEvent(m.family_id, null, "passkey_added", `${who(helper)} set up a passkey`, "They can now connect to your family's PCs. If this surprises you, give them a ring.", { except: helper.id });
	return json({ ok: true });
});

on("POST", "/api/passkeys/use", async (c) => {
	const helper = await c.helperWrite();
	if (!(await c.db.rateOk(`passkey:${helper.id}`, 30, 3600))) throw new HttpError(429, "Too many tries. Please wait a while.");
	await passkeys.use(c.db, c.site, helper, c.session, await bodyOf(c.request));
	return json({ ok: true });
});

// Fix-it commands the family can send to the PC over its live line. The PC answers a self-test with
// POST /api/device/report. "say" reads a short message aloud on the PC.
const COMMANDS: Record<string, string> = {
	restart: "restart Alo",
	find_mic: "find the microphone again",
	update: "check for an update",
	self_test: "run a self-test",
	say: "",
};
const SAY_MAX = 300;

on("POST", "/api/devices/:did/command", async (c, did) => {
	const helper = await c.helperWrite();
	const d = await c.deviceForHelper(did, helper.id);
	const body = await bodyOf(c.request);
	const name = str(body.name);
	if (!Object.hasOwn(COMMANDS, name)) throw new HttpError(400, "unknown command");
	const text = name === "say" ? str(body.text).trim() : "";
	if (name === "say" && !text) throw new HttpError(400, "Type a message to read aloud.");
	if (text.length > SAY_MAX) throw new HttpError(400, `Keep the message under ${SAY_MAX} characters.`);
	if (!(await c.db.rateOk(`command:${did}`, 60, 3600))) throw new HttpError(429, "Too many requests to this PC. Please wait a while.");
	const id = newToken().slice(0, 10);
	const from = helper.name || helper.email.split("@")[0];
	const sent = await c.sendLive(did, { type: "command", id, name, ...(text ? { text } : {}), from });
	const title = name === "say" ? `${from} sent a message to read aloud` : `${from} asked ${d.person_name}'s PC to ${COMMANDS[name]}`;
	await c.addEvent(d.family_id, did, "command", title, text, { push: false });
	return json({ sent, id });
});

// ---------------- the device API (their PC) ----------------

on("POST", "/api/device/register", async (c) => {
	if (!(await c.db.rateOk(`register:${c.clientIp}`, 10, 3600))) throw new HttpError(429, "too many registrations");
	const body = await bodyOf(c.request);
	const token = newToken();
	const code = await c.newCode();
	const did = await c.db.insert(
		"INSERT INTO devices (token_hash, status, match_code, code_expires, computer_name, created, last_seen) VALUES (?,?,?,?,?,?,?)",
		await sha(token),
		"pending",
		code,
		now() + CODE_HOURS * 3600,
		str(body.computer_name).slice(0, 80),
		now(),
		now(),
	);
	return json({ token, match_code: code });
});

on("GET", "/api/device/config", async (c) => {
	let d = await c.deviceFromToken(bearer(c.request), false);
	if (d.status === "pending" && (d.code_expires ?? 0) < now()) {
		await c.db.run("UPDATE devices SET match_code=?, code_expires=? WHERE id=?", await c.newCode(), now() + CODE_HOURS * 3600, d.id);
		d = (await c.db.one("SELECT * FROM devices WHERE id=?", d.id))!;
	}
	return json(await c.deviceConfig(d));
});

on("PATCH", "/api/device/settings", async (c) => {
	// Alo's own settings window on the PC: hearing, speaking and looks only.
	const d = await c.deviceFromToken(bearer(c.request));
	if (!(await c.db.rateOk(`settings:${d.id}`, 120, 3600))) throw new HttpError(429, "too many changes");
	const body = await bodyOf(c.request);
	const asked = body.settings && typeof body.settings === "object" ? body.settings : {};
	const allowed = Object.fromEntries(Object.entries(asked).filter(([k]) => PC_EDITABLE.includes(k)));
	const settings = cleanSettings(savedSettings(d), allowed);
	await c.db.run("UPDATE devices SET settings=? WHERE id=?", JSON.stringify(settings), d.id);
	return json({ ok: true, settings: { ...DEFAULT_SETTINGS, ...settings } });
});

on("POST", "/api/device/alert", async (c) => {
	const d = await c.deviceFromToken(bearer(c.request));
	if (!(await c.db.rateOk(`alert:${d.id}`, 20, 3600))) throw new HttpError(429, "too many alerts this hour");
	const body = await bodyOf(c.request);
	await c.addEvent(d.family_id, d.id, str(body.kind ?? "alert").slice(0, 30), str(body.title ?? "Helper"), str(body.message), {
		urgent: Boolean(body.urgent),
	});
	return json({ sent: true });
});

on("POST", "/api/device/forget", async (c) => {
	// Alo was uninstalled with its data deleted: the PC leaves the family's list.
	const d = await c.deviceFromToken(bearer(c.request));
	await c.endVisits("device_id=?", d.id);
	await c.db.run("UPDATE devices SET status='revoked' WHERE id=?", d.id);
	if (d.family_id)
		await c.addEvent(d.family_id, d.id, "device_removed", `${d.person_name}'s PC was removed`, "Alo was uninstalled from it, with its data.", { push: false });
	return json({ ok: true });
});

on("POST", "/api/device/activity", async (c) => {
	// What she asked and what the helper said, for the family's activity feed (no push).
	const d = await c.deviceFromToken(bearer(c.request));
	if (!(await c.db.rateOk(`activity:${d.id}`, 120, 3600))) throw new HttpError(429, "too much activity");
	const body = await bodyOf(c.request);
	await c.addEvent(d.family_id, d.id, "question", str(body.question).slice(0, 200), str(body.answer).slice(0, 1000), { push: false });
	await c.noteActive(`d:${d.id}`, "ask", true);
	await c.noteActive(`d:${d.id}`, "on");
	return json({ ok: true });
});

// What the PC reports back: the latest self-test, and the microphones and speakers it can see (for the
// family app's settings). Only the newest of each kind is kept.
const REPORT_MAX_ITEMS = 40;
const REPORT_MAX_STR = 200;
const shortStr = (v: unknown) => str(v).slice(0, REPORT_MAX_STR);
function strList(v: unknown): string[] {
	if (v === undefined || v === null) return [];
	if (!Array.isArray(v) || v.length > REPORT_MAX_ITEMS) throw new HttpError(400, `send a list of at most ${REPORT_MAX_ITEMS} names`);
	return v.map(shortStr);
}

export function cleanReport(kind: string, data: unknown): Row {
	const d: Row = data && typeof data === "object" && !Array.isArray(data) ? (data as Row) : {};
	if (kind === "self_test") {
		const results = d.results;
		if (!Array.isArray(results) || results.length > REPORT_MAX_ITEMS) throw new HttpError(400, `send at most ${REPORT_MAX_ITEMS} results`);
		return {
			results: results.map((r) => {
				const row: Row = r && typeof r === "object" ? r : {};
				return { check: shortStr(row.check), ok: row.ok === true, detail: shortStr(row.detail) };
			}),
			pc_at: typeof d.at === "number" && Number.isFinite(d.at) ? d.at : shortStr(d.at) || null,
		};
	}
	if (kind === "devices")
		return {
			mics: strList(d.mics),
			speakers: strList(d.speakers),
			using_mic: shortStr(d.using_mic),
			using_speaker: shortStr(d.using_speaker),
			version: shortStr(d.version),
		};
	if (kind === "crash") return { line: str(d.line).slice(0, 300), version: shortStr(d.version) };
	if (kind === "remote") return { available: d.available === true, unattended: d.unattended === true };
	throw new HttpError(400, "unknown report");
}

on("POST", "/api/device/report", async (c) => {
	const d = await c.deviceFromToken(bearer(c.request));
	if (!(await c.db.rateOk(`report:${d.id}`, 60, 3600))) throw new HttpError(429, "too many reports");
	const body = await bodyOf(c.request);
	const kind = str(body.kind);
	const data = cleanReport(kind, body.data);
	await c.db.run(
		`INSERT INTO device_reports (device_id, kind, data, at) VALUES (?,?,?,?)
		 ON CONFLICT(device_id, kind) DO UPDATE SET data=excluded.data, at=excluded.at`,
		d.id,
		kind,
		JSON.stringify(data),
		now(),
	);
	const failed = kind === "self_test" ? (data.results as Row[]).filter((r) => !r.ok) : [];
	if (failed.length)
		await c.addEvent(
			d.family_id,
			d.id,
			"self_test",
			`${d.person_name}'s PC self-test found ${failed.length === 1 ? "a problem" : `${failed.length} problems`}`,
			failed.map((r) => `${r.check}${r.detail ? `: ${r.detail}` : ""}`).join("\n"),
			{ push: false },
		);
	return json({ ok: true });
});

on("GET", "/api/device/ws", async (c) => {
	if ((c.request.headers.get("upgrade") ?? "").toLowerCase() !== "websocket") throw new HttpError(426, "expected a WebSocket");
	const token = bearer(c.request);
	const d = token ? await c.db.one("SELECT * FROM devices WHERE token_hash=? AND status='active'", await sha(token)) : null;
	if (!d) return new Response("unknown device", { status: 403 });
	await c.notePcSeen(d);
	await c.db.run("UPDATE devices SET last_seen=? WHERE id=?", now(), d.id);
	const headers = new Headers(c.request.headers);
	headers.set("x-alo-device", String(d.id));
	headers.set("x-alo-hello", encodeURIComponent(JSON.stringify({ type: "settings", ...(await c.deviceConfig(d)) })));
	return c.link(d.id).fetch(new Request(c.request.url, { headers }));
});

on("POST", "/claude/v1/messages", async (c) => {
	const d = await c.deviceFromToken(bearer(c.request) || c.request.headers.get("x-api-key"));
	const spent = (await c.db.one("SELECT COALESCE(SUM(cost_usd),0) AS c FROM usage WHERE device_id=? AND day=?", d.id, today()))!.c;
	if (spent >= d.daily_cap_usd) {
		if (await c.db.rateOk(`capnote:${d.id}:${today()}`, 1, 86400))
			await c.addEvent(
				d.family_id,
				d.id,
				"cap",
				`${d.person_name}'s helper reached today's spending cap`,
				`Cap: $${Number(d.daily_cap_usd).toFixed(2)}. You can raise it in the app.`,
			);
		throw new HttpError(429, "daily spending cap reached");
	}
	// Once a day, when today's spending passes 80% of the cap, the family hears before it runs out.
	const warnNearCap = async (spentNow: number) => {
		if (spentNow < 0.8 * d.daily_cap_usd || spentNow >= d.daily_cap_usd) return; // at the cap, the cap note says it
		if (!(await c.db.rateOk(`capwarn:${d.id}:${today()}`, 1, 86400))) return;
		await c.addEvent(
			d.family_id,
			d.id,
			"cap_warning",
			`${d.person_name}'s helper has used 80% of today's spending limit`,
			`$${spentNow.toFixed(2)} of $${Number(d.daily_cap_usd).toFixed(2)} so far today. You can raise the limit in the app.`,
		);
	};
	const spentToday = async () =>
		(await c.db.one("SELECT COALESCE(SUM(cost_usd),0) AS c FROM usage WHERE device_id=? AND day=?", d.id, today()))!.c as number;
	await warnNearCap(spent);
	const raw = await c.request.text();
	let body: Row;
	try {
		body = JSON.parse(raw);
	} catch {
		throw new HttpError(400, "send JSON");
	}
	if (!body || typeof body !== "object" || Array.isArray(body)) throw new HttpError(400, "send a JSON object");
	const problem = checkRequestBody(body);
	if (problem) throw new HttpError(400, problem);
	if (!c.env.ANTHROPIC_API_KEY) throw new HttpError(500, "Set the ANTHROPIC_API_KEY secret");
	const headers: Record<string, string> = {
		"x-api-key": c.env.ANTHROPIC_API_KEY,
		"content-type": "application/json",
		"anthropic-version": c.request.headers.get("anthropic-version") || "2023-06-01",
	};
	const betas = (c.request.headers.get("anthropic-beta") ?? "")
		.split(",")
		.map((b) => b.trim())
		.filter(Boolean);
	if (betas.some((b) => !ALLOWED_BETAS.has(b))) throw new HttpError(400, "beta not allowed");
	if (betas.length) headers["anthropic-beta"] = betas.join(",");
	const upstream = await fetch(c.env.UPSTREAM_URL || ANTHROPIC_URL, { method: "POST", headers, body: JSON.stringify(body) }); // what was checked, not the raw text
	const passthrough = new Headers();
	for (const k of ["request-id", "retry-after", "content-type"]) {
		const v = upstream.headers.get(k);
		if (v) passthrough.set(k, v);
	}
	const record = (usage: Row) =>
		c.db.run(
			`INSERT INTO usage VALUES (?,?,?,1,?,?,?)
			 ON CONFLICT(device_id, day, model) DO UPDATE SET requests=requests+1,
			 input_tokens=input_tokens+excluded.input_tokens,
			 output_tokens=output_tokens+excluded.output_tokens, cost_usd=cost_usd+excluded.cost_usd`,
			d.id,
			today(),
			body.model,
			(usage.input_tokens ?? 0) + (usage.cache_read_input_tokens ?? 0) + (usage.cache_creation_input_tokens ?? 0),
			usage.output_tokens ?? 0,
			estimateCost(body.model, usage),
		);
	if (body.stream && upstream.status === 200 && upstream.body) {
		// Pass every event straight on, so Alo can start speaking while the rest is still being written,
		// and add up the usage from the events on the way past.
		const usage: Row = {};
		const decoder = new TextDecoder();
		let pending = "";
		const scan = (line: string) => {
			if (!line.startsWith("data:")) return;
			try {
				const ev = JSON.parse(line.slice(5));
				if (ev.type === "message_start") Object.assign(usage, ev.message?.usage ?? {});
				else if (ev.type === "message_delta") Object.assign(usage, ev.usage ?? {});
			} catch {
				// not JSON: nothing to count
			}
		};
		const tap = new TransformStream<Uint8Array, Uint8Array>({
			transform(chunk, ctl) {
				ctl.enqueue(chunk);
				pending += decoder.decode(chunk, { stream: true });
				const lines = pending.split("\n");
				pending = lines.pop() ?? "";
				lines.forEach(scan);
			},
			async flush() {
				scan(pending);
				await record(usage);
				try {
					await warnNearCap(await spentToday());
				} catch (e) {
					console.warn("cap warning failed:", e);
				}
			},
		});
		return new Response(upstream.body.pipeThrough(tap), { status: 200, headers: passthrough });
	}
	const text = await upstream.text();
	if (upstream.status === 200) {
		let usage: Row = {};
		try {
			usage = JSON.parse(text).usage ?? {};
		} catch {
			// not JSON: nothing to log
		}
		await record(usage);
		await warnNearCap(await spentToday());
	}
	return new Response(text, { status: upstream.status, headers: passthrough });
});

// The scam watch's quick look: a decision model (Jev, via OpenRouter) answers one yes/no question
// about a screenshot with a probability. Fixed model, one question, one image: nothing else passes.
const DECISION_MODELS = new Set(["typesafe/jev-1.14"]);
const DECIDE_URL = "https://openrouter.ai/api/alpha/decisions";

on("POST", "/api/device/decide", async (c) => {
	const d = await c.deviceFromToken(bearer(c.request));
	if (!c.env.OPENROUTER_API_KEY) throw new HttpError(503, "no decision model configured");
	if (!(await c.db.rateOk(`decide:${d.id}`, 240, 3600))) throw new HttpError(429, "too many checks");
	const body = await bodyOf(c.request);
	const image = str(body.image);
	const question = str(body.question).slice(0, 1200);
	if (!/^data:image\/(jpeg|png);base64,[A-Za-z0-9+/=]+$/.test(image) || image.length > 3_000_000 || !question)
		throw new HttpError(400, "send one screenshot and one question");
	const model = DECISION_MODELS.has(settingsOf(d).watch_model) ? settingsOf(d).watch_model : "typesafe/jev-1.14";
	const upstream = await fetch(c.env.DECIDE_URL || DECIDE_URL, {
		method: "POST",
		headers: { authorization: `Bearer ${c.env.OPENROUTER_API_KEY}`, "content-type": "application/json" },
		body: JSON.stringify({
			model,
			state: [{ type: "image_url", image_url: { url: image } }],
			questions: { yes: { type: "noul", instructions: question } },
			provider: { zdr: true }, // only endpoints that keep nothing (zero data retention)
		}),
	});
	if (!upstream.ok) throw new HttpError(502, `decision model said ${upstream.status}: ${(await upstream.text()).slice(0, 300)}`);
	const out: Row = await upstream.json();
	const yes = Number(out.answers?.yes?.noul);
	if (!Number.isFinite(yes)) throw new HttpError(502, "decision model gave no answer");
	await c.db.run(
		`INSERT INTO usage VALUES (?,?,?,1,?,0,?)
		 ON CONFLICT(device_id, day, model) DO UPDATE SET requests=requests+1,
		 input_tokens=input_tokens+excluded.input_tokens, cost_usd=cost_usd+excluded.cost_usd`,
		d.id,
		today(),
		model,
		out.usage?.input_tokens ?? 0,
		Number(out.usage?.cost) || 0,
	);
	return json({ yes });
});

// ---------------- the landing page's waitlist ----------------

// ---------------- retention (owner only) ----------------

const pct = (v: number | null | undefined) => (v === null || v === undefined ? "–" : `${Math.round(v * 100)}%`);
const escHtml = (s: unknown) => str(s).replace(/[&<>"']/g, (ch) => `&#${ch.charCodeAt(0)};`);

async function adminStats(c: Ctx): Promise<ReturnType<typeof summarise> & { names: Map<string, Row> }> {
	const helper = await c.currentHelper().catch(() => null);
	const admins = (c.env.ADMIN_EMAILS ?? "").split(",").map((e) => e.trim().toLowerCase()).filter(Boolean);
	if (!helper || !admins.includes(String(helper.email).toLowerCase())) throw new HttpError(404, "Not Found");
	const rows = (await c.db.q("SELECT who, day, kind, n FROM activity")) as ActivityRow[];
	const exclude = new Set((c.url.searchParams.get("exclude") ?? "").split(",").filter((x) => /^\d+$/.test(x)).map((x) => `d:${x}`));
	const names = new Map<string, Row>();
	for (const d of await c.db.q("SELECT id, person_name, computer_name, family_id, status FROM devices")) names.set(`d:${d.id}`, d);
	return { ...summarise(rows, today(), exclude), names };
}

/** The latest crash each PC reported (version and one line), newest first. */
async function crashList(c: Ctx): Promise<Row[]> {
	return c.db.q("SELECT device_id, data, at FROM device_reports WHERE kind='crash' ORDER BY at DESC LIMIT 50");
}

function crashBlock(rows: Row[]): string {
	if (!rows.length) return `<section><h2>Crashes</h2><p class="note">No PC has reported a crash.</p></section>`;
	return `<section><h2>Crashes</h2><p class="note">The latest crash from each PC: Alo's version and the line where it failed.</p>
<table><tr><th>PC</th><th>When (UTC)</th><th>Version</th><th style="text-align:left">Where it failed</th></tr>
${rows.map((r) => { const d = JSON.parse(r.data); return `<tr><td>${r.device_id}</td><td>${new Date(r.at * 1000).toISOString().slice(0, 16).replace("T", " ")}</td><td>${escHtml(d.version ?? "")}</td><td style="text-align:left;white-space:normal">${escHtml(d.line ?? "")}</td></tr>`; }).join("")}
</table></section>`;
}

on("GET", "/api/admin/retention", async (c) => {
	const s = await adminStats(c);
	const { names, list, ...rest } = s;
	return json({
		...rest,
		crashes: (await crashList(c)).map((r) => ({ device: r.device_id, at: r.at, ...JSON.parse(r.data) })),
		devices: list.map((p) => ({
			id: Number(p.who.slice(2)),
			person: names.get(p.who)?.person_name ?? "",
			computer: names.get(p.who)?.computer_name ?? "",
			status: names.get(p.who)?.status ?? "gone",
			start: p.start,
			last: p.last,
			days_on: p.days.on.size,
			days_asked: p.days.ask.size,
			asks_7d: p.asks7,
			asks_total: p.asksTotal,
		})),
	});
});

on("GET", "/admin", async (c) => {
	let s: Awaited<ReturnType<typeof adminStats>>;
	try {
		s = await adminStats(c);
	} catch {
		return brandPage("Not found", `<h1>Nothing here</h1><p>This page doesn't exist.</p><a class="btn" href="/">Go to the Alo home page</a>`, 404, "alo-worried");
	}
	const crashes = await crashList(c);
	const lensBlock = (title: string, note: string, l: typeof s.on) => `
<section><h2>${title}</h2><p class="note">${note}</p>
<div class="tiles">
 <div><b>${l.today}</b><span>today</span></div><div><b>${l.week}</b><span>last 7 days</span></div><div><b>${l.month}</b><span>last 30 days</span></div>
 <div><b>${pct(l.d1.rate)}</b><span>D1 (of ${l.d1.of})</span></div><div><b>${pct(l.d7.rate)}</b><span>D7 (of ${l.d7.of})</span></div><div><b>${pct(l.d30.rate)}</b><span>D30 (of ${l.d30.of})</span></div>
</div>
<table><tr><th>Started week of</th><th>PCs</th>${Array.from({ length: 9 }, (_, k) => `<th>W${k}</th>`).join("")}</tr>
${l.cohorts.map((co) => `<tr><td>${co.week}</td><td>${co.size}</td>${co.cells.map((v) => `<td style="background:${v === null ? "transparent" : `rgb(245 165 36/${(0.08 + v * 0.8).toFixed(2)})`}">${v === null ? "" : pct(v)}</td>`).join("")}</tr>`).join("") || `<tr><td colspan="11">No PCs yet.</td></tr>`}
</table></section>`;
	const body = `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex"><title>Retention · Alo</title><link rel="icon" href="/favicon.svg?v=amber" type="image/svg+xml">
<style>
*{box-sizing:border-box}html{background:#f5f0e8;color:#2b2520;font:400 16px/1.5 system-ui,"Segoe UI",sans-serif}
body{max-width:1040px;margin:0 auto;padding:28px 20px 60px}h1{font:600 28px/1.2 system-ui;margin:0 0 4px}h2{font:600 20px/1.2 system-ui;margin:0 0 4px}
.sub,.note{color:#6b6157;margin:0 0 14px}section{background:#fffdf9;border:1px solid rgb(43 37 32/.13);border-radius:16px;padding:20px;margin:18px 0}
.tiles{display:grid;grid-template-columns:repeat(6,1fr);gap:10px;margin-bottom:16px}.tiles div{background:#f5f0e8;border-radius:12px;padding:10px 12px}
.tiles b{display:block;font-size:24px;font-variant-numeric:tabular-nums}.tiles span{color:#6b6157;font-size:13px}
table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums;font-size:14px}th,td{padding:6px 8px;text-align:right;border-bottom:1px solid rgb(43 37 32/.08);white-space:nowrap}
th:first-child,td:first-child{text-align:left}th{color:#6b6157;font-weight:500}a{color:#2b2520}
@media (max-width:760px){.tiles{grid-template-columns:repeat(3,1fr)}section{overflow-x:auto}}
</style></head><body>
<h1>Alo retention</h1><p class="sub">${s.today} (UTC) · ${s.pcs} PCs · ${s.asksWeek} questions in the last 7 days · family members active this week: ${s.helpers.week} of ${s.helpers.total}</p>
${lensBlock("Still asking", "PCs where she asked Alo at least one thing. D7 = asked again on day 7 or later, of the PCs at least 7 days old.", s.ask)}
${lensBlock("Still running", "PCs where Alo was on and reached the server (installed and not removed).", s.on)}
<section><h2>PCs</h2><p class="note">Leave your own test PCs out with <code>?exclude=ID,ID</code>.</p>
<table><tr><th>ID</th><th>Person</th><th>Computer</th><th>First day</th><th>Last day</th><th>Days on</th><th>Days asked</th><th>Asks 7d</th><th>Asks total</th></tr>
${s.list.map((p) => { const n = s.names.get(p.who); return `<tr><td>${p.who.slice(2)}</td><td>${escHtml(n?.person_name ?? "")}</td><td>${escHtml(n?.computer_name ?? "")}${n?.status === "revoked" ? " (removed)" : ""}</td><td>${p.start}</td><td>${p.last}</td><td>${p.days.on.size}</td><td>${p.days.ask.size}</td><td>${p.asks7}</td><td>${p.asksTotal}</td></tr>`; }).join("")}
</table></section>
${crashBlock(crashes)}
<p class="note">Counts only: which days a PC was on and how many questions, never what was asked. JSON: <a href="/api/admin/retention">/api/admin/retention</a></p>
</body></html>`;
	return html(body);
});

on("POST", "/api/waitlist", async (c) => {
	// the landing page posts JSON; a plain form post is accepted too
	let body: Row;
	if ((c.request.headers.get("content-type") ?? "").startsWith("application/json")) body = await bodyOf(c.request);
	else {
		try {
			body = Object.fromEntries((await c.request.formData()).entries());
		} catch {
			body = {};
		}
	}
	const email = str(body.email).trim().toLowerCase().slice(0, 200);
	if (!EMAIL_RE.test(email)) throw new HttpError(400, "Please check the email address.");
	if (!(await c.db.rateOk(`waitlist:${c.clientIp}`, 10, 3600))) throw new HttpError(429, "Too many tries. Please wait a little.");
	await c.db.run(
		`INSERT INTO waitlist (email, who, computer, note, created) VALUES (?,?,?,?,?)
		 ON CONFLICT(email) DO UPDATE SET who=excluded.who, computer=excluded.computer, note=excluded.note`,
		email,
		str(body.who).slice(0, 80),
		str(body.computer).slice(0, 80),
		str(body.note).slice(0, 600),
		now(),
	);
	return json({ ok: true });
});

on("GET", "/health", async () => json({ ok: true }));

// Cancelling an invite carries an email address in the path, so it is matched on its own.
const CANCEL_INVITE = /^\/api\/families\/(\d+)\/invites\/([^/]+)$/;

// What the site hands out from the FILES bucket: the full installer, each version's update installer
// (Alo downloads and runs these by itself), and latest.json, which says which version is newest.
// The Mac has its own: Alo-Mac.dmg, Alo-Update-<v>.tar.gz (the app bundle) and latest-mac.json.
const EXE = "application/vnd.microsoft.portable-executable";
const PUBLIC_FILE = /^(Alo-Setup\.exe|latest\.json|Alo-Update-\d+\.\d+\.\d+\.exe|Alo-Mac\.dmg|latest-mac\.json|Alo-Update-\d+\.\d+\.\d+\.tar\.gz)$/;
const fileType = (name: string) =>
	name.endsWith(".json") ? "application/json"
	: name.endsWith(".dmg") ? "application/x-apple-diskimage"
	: name.endsWith(".tar.gz") ? "application/gzip"
	: EXE;

async function uploadAllowed(c: Ctx): Promise<boolean> {
	const want = c.env.UPLOAD_TOKEN, got = c.request.headers.get("X-Upload-Token");
	if (!want || !got || !c.env.FILES) return false;
	const hash = async (v: string) => crypto.subtle.digest("SHA-256", new TextEncoder().encode(v));
	return crypto.subtle.timingSafeEqual(await hash(want), await hash(got));
}

async function route(c: Ctx): Promise<Response> {
	const path = c.url.pathname;
	const method = c.request.method;
	// The installer build on GitHub uploads each new build here (R2 multipart: one request can't carry
	// hundreds of MB). Needs the UPLOAD_TOKEN secret; without it these paths don't exist.
	if (path.startsWith("/upload/") && method === "POST" && (await uploadAllowed(c))) {
		const files = c.env.FILES!, q = c.url.searchParams, name = q.get("name") ?? "";
		if (!PUBLIC_FILE.test(name)) throw new HttpError(400, "unknown file");
		const type = fileType(name);
		if (path === "/upload/put") return json({ size: (await files.put(name, c.request.body!, { httpMetadata: { contentType: type } }))!.size });
		if (path === "/upload/start")
			return json({ id: (await files.createMultipartUpload(name, { httpMetadata: { contentType: type } })).uploadId });
		const upload = files.resumeMultipartUpload(name, q.get("id") ?? "");
		if (path === "/upload/part") return json(await upload.uploadPart(Number(q.get("n")), c.request.body!));
		if (path === "/upload/done") return json({ size: (await upload.complete(await c.request.json())).size });
	}
	const file = path.startsWith("/download/") ? path.slice("/download/".length) : "";
	if (file && PUBLIC_FILE.test(file) && (method === "GET" || method === "HEAD")) {
		const obj = method === "HEAD" ? await c.env.FILES?.head(file) : await c.env.FILES?.get(file);
		if (!obj) throw new HttpError(404, "That file isn't uploaded yet.");
		const isJson = file.endsWith(".json");
		const headers = new Headers({
			"Content-Type": fileType(file),
			"Content-Length": String(obj.size),
			"Cache-Control": isJson ? "no-cache" : "public, max-age=300",
			ETag: obj.httpEtag,
		});
		if (!isJson) headers.set("Content-Disposition", `attachment; filename="${file}"`);
		return new Response("body" in obj ? (obj as R2ObjectBody).body : null, { headers });
	}
	const cancel = method === "DELETE" && CANCEL_INVITE.exec(path);
	if (cancel) {
		const fid = Number(cancel[1]);
		const helper = await c.currentHelper();
		await c.requireOwner(helper.id, fid);
		await c.db.run("DELETE FROM invites WHERE family_id=? AND email=?", fid, decodeURIComponent(cancel[2]).toLowerCase());
		return json({ ok: true });
	}
	for (const [m, re, handler] of routes) {
		if (m !== method) continue;
		const match = re.exec(path);
		if (match) return handler(c, ...match.slice(1).map(Number));
	}
	if (method === "GET" && !path.startsWith("/api/") && (c.request.headers.get("accept") ?? "").includes("text/html"))
		return brandPage(
			"Not found",
			`<h1>Nothing here</h1><p>This page doesn't exist. It may have moved, or the address has a typo.</p><a class="btn" href="/">Go to the Alo home page</a>
<small><a href="/app/">Family app sign-in</a></small>`,
			404,
			"alo-worried",
		);
	throw new HttpError(404, "Not Found");
}

// ---------------- every few hours: PCs that have gone quiet ----------------
// A PC that hasn't checked in for two days is probably just switched off, but the family should know
// once, in case it isn't. Told once per quiet spell: it resets when the PC is seen again.
const QUIET_AFTER = 48 * 3600;

export async function checkQuietPcs(env: Env): Promise<number> {
	const c = new Ctx(env, new Request(env.PUBLIC_URL || "https://alo.invalid/"));
	const quiet = await c.db.q(
		`SELECT * FROM devices WHERE status='active' AND family_id IS NOT NULL AND last_seen < ?
		 AND (offline_alerted IS NULL OR offline_alerted < last_seen)`,
		now() - QUIET_AFTER,
	);
	let told = 0;
	for (const d of quiet) {
		if (await c.link(d.id).online()) {
			await c.db.run("UPDATE devices SET last_seen=? WHERE id=?", now(), d.id); // connected, just quiet
			continue;
		}
		const days = Math.max(2, Math.floor((now() - d.last_seen) / 86400));
		await c.addEvent(
			d.family_id,
			d.id,
			"offline",
			`${d.person_name}'s computer has been off for ${days} days`,
			"Alo hasn't been able to check in. It's probably just switched off or unplugged, but if it should be on, it may be worth a quick call.",
		);
		await c.db.run("UPDATE devices SET offline_alerted=? WHERE id=?", now(), d.id);
		told++;
	}
	return told;
}

export default {
	async scheduled(_event: ScheduledController, env: Env, ctx: ExecutionContext): Promise<void> {
		ctx.waitUntil(checkQuietPcs(env));
		const c = new Ctx(env, new Request(env.PUBLIC_URL || "https://alo.invalid/"));
		ctx.waitUntil(c.endVisits("created<?", now() - VISIT_SECONDS));
	},

	async fetch(request: Request, env: Env): Promise<Response> {
		const c = new Ctx(env, request);
		let resp: Response;
		try {
			resp = await route(c);
		} catch (e) {
			const status = e instanceof HttpError ? e.status : 500;
			const message = e instanceof HttpError ? e.message : "Something went wrong on the server.";
			if (!(e instanceof HttpError)) console.error(e);
			// Claude-shaped errors on the pass-through, so the SDK raises its normal exception types
			resp = c.url.pathname.startsWith("/claude/")
				? json({ type: "error", error: { type: "invalid_request_error", message } }, status)
				: json({ detail: message, ...(e instanceof HttpError && e.code ? { code: e.code } : {}) }, status);
		}
		if (resp.webSocket) return resp;
		resp = new Response(resp.body, resp);
		if (!resp.headers.has("X-Content-Type-Options")) resp.headers.set("X-Content-Type-Options", "nosniff");
		resp.headers.set("Strict-Transport-Security", "max-age=31536000");
		if ((resp.headers.get("content-type") ?? "").startsWith("text/html"))
			resp.headers.set("Content-Security-Policy", "default-src 'none'; img-src 'self'; style-src 'unsafe-inline' https://fonts.googleapis.com; font-src https://fonts.gstatic.com; form-action 'self'; base-uri 'none'; frame-ancestors 'none'");
		if (!resp.headers.has("Referrer-Policy")) resp.headers.set("Referrer-Policy", "no-referrer");
		return resp;
	},
} satisfies ExportedHandler<Env>;
