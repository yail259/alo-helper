// A tiny browser-ish client for the Worker: keeps the sign-in cookie, sends JSON or forms.
import { exports } from "cloudflare:workers";
import { env } from "cloudflare:test";
import { expect } from "vitest";
import { outbox, type PushSub } from "../src/notify";

export const BASE = "https://alo.example";
export const call = (request: Request) => (exports as any).default.fetch(request) as Promise<Response>;

type Opts = { json?: unknown; form?: Record<string, string>; headers?: Record<string, string> };

export class Client {
	cookies = new Map<string, string>();

	async req(method: string, path: string, opts: Opts = {}): Promise<Response> {
		const headers = new Headers(opts.headers);
		if (this.cookies.size) headers.set("cookie", [...this.cookies].map(([k, v]) => `${k}=${v}`).join("; "));
		let body: BodyInit | undefined;
		if (opts.json !== undefined) {
			headers.set("content-type", "application/json");
			body = JSON.stringify(opts.json);
		} else if (opts.form) {
			headers.set("content-type", "application/x-www-form-urlencoded");
			body = new URLSearchParams(opts.form).toString();
		}
		const resp = await call(new Request(BASE + path, { method, headers, body, redirect: "manual" }));
		const set = resp.headers.get("set-cookie");
		if (set) {
			const [name, value] = set.split(";")[0].split("=");
			if (value) this.cookies.set(name, value);
			else this.cookies.delete(name);
		}
		return resp;
	}
	get = (path: string, opts?: Opts) => this.req("GET", path, opts);
	post = (path: string, json: unknown = {}, opts?: Opts) => this.req("POST", path, { json, ...opts });
	patch = (path: string, json: unknown) => this.req("PATCH", path, { json });
	delete = (path: string) => this.req("DELETE", path);
	async json(method: string, path: string, json?: unknown): Promise<any> {
		return (await this.req(method, path, json === undefined ? {} : { json })).json();
	}
}

/** Records what would have gone out by email and push, instead of sending it. */
export function world() {
	const emails: [string, string, string][] = [];
	const pushes: [PushSub[], Record<string, unknown>][] = [];
	outbox.email = async (_env, to, subject, text) => {
		emails.push([to, subject, text]);
		return true;
	};
	outbox.push = async (_env, subs, payload) => {
		pushes.push([subs, payload]);
		return subs.map(() => "ok" as const);
	};
	return { emails, pushes };
}
export type World = ReturnType<typeof world>;

export async function signIn(w: World, email: string): Promise<Client> {
	const client = new Client();
	expect(await client.json("POST", "/api/auth/request", { email })).toEqual({ sent: true });
	const link = /token=([\w-]+)/.exec(w.emails.at(-1)![2])![1];
	expect(await (await client.get(`/auth/verify?token=${link}`)).text()).toContain("Sign in"); // a button, not instant sign-in
	const r = await client.req("POST", "/auth/verify", { form: { token: link } });
	expect(r.status).toBe(303);
	expect(client.cookies.has("hs")).toBe(true);
	expect((await new Client().req("POST", "/auth/verify", { form: { token: link } })).status).toBe(400); // one use only
	await confirmed(true);
	return client;
}

/** Every sign-in so far counts as passkey-checked (or not), without going through one. */
export const confirmed = (yes: boolean) => env.DB.prepare("UPDATE sessions SET verified_until=?").bind(yes ? 9e9 : 0).run();

export async function familyWithPc(w: World, email = "sam@example.com") {
	const helper = await signIn(w, email);
	await helper.patch("/api/me", { name: "Sam" });
	const fid: number = (await helper.json("POST", "/api/families", { name: "Grandma's helpers" })).id;
	const pc = new Client();
	const reg = await pc.json("POST", "/api/device/register", {
		computer_name: "GRANDMA-PC",
	});
	const token: string = reg.token;
	const auth = { Authorization: `Bearer ${token}` };
	expect(await (await pc.get("/api/device/config", { headers: auth })).json()).toEqual({ status: "pending", match_code: reg.match_code });
	expect((await pc.post("/api/device/alert", { title: "x" }, { headers: auth })).status).toBe(403); // not added yet
	const added = await helper.json("POST", `/api/families/${fid}/devices/claim`, { code: reg.match_code, person_name: "Grandma" });
	return { helper, fid, pc, token, auth, did: added.id as number };
}
