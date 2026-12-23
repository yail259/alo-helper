// Small shared pieces: errors, time, hashing, tokens, base64url.
import type { DeviceLink } from "./live";

export interface Env {
	DB: D1Database;
	LINKS: DurableObjectNamespace<DeviceLink>;
	FILES?: R2Bucket; // the installer download
	UPLOAD_TOKEN?: string;
	OPENROUTER_API_KEY?: string;
	DECIDE_URL?: string; // lets the GitHub build upload a new installer
	EMAIL?: SendEmail;
	ANTHROPIC_API_KEY?: string;
	SECRET_KEY?: string; // encrypts the stored RustDesk passwords
	SIGNUP_EMAILS?: string; // optional, "*" or comma-separated; the signup_emails table is the editable list
	VAPID_PUBLIC_KEY?: string;
	VAPID_PRIVATE_KEY?: string;
	VAPID_SUBJECT?: string;
	LOG_EMAILS?: string; // "1" prints emails instead (wrangler dev only: put it in .dev.vars)
	MAIL_FROM?: string; // e.g. hello@yourdomain.com, on a domain onboarded to Email Service
	PUBLIC_URL?: string; // optional: links in emails; defaults to the address the request came in on
	ADMIN_EMAILS?: string; // comma-separated: who may see /admin (retention); a secret, not in the repo
	UPSTREAM_URL?: string; // tests only
}

export type Row = Record<string, any>;

export class HttpError extends Error {
	constructor(
		readonly status: number,
		message: string,
		readonly code?: string, // for the app, when it can do something about it
	) {
		super(message);
	}
}

export const EMAIL_RE = /^[^@\s]+@[^@\s]+\.[^@\s]+$/;

export const now = () => Date.now() / 1000;
export const today = () => new Date().toISOString().slice(0, 10);
export const daysAgo = (n: number) => new Date(Date.now() - n * 86400_000).toISOString().slice(0, 10);

export const str = (v: unknown) => (v === undefined || v === null ? "" : String(v));
export const round4 = (x: number) => Math.round(x * 10_000) / 10_000;

const enc = new TextEncoder();

export function b64u(data: ArrayBuffer | Uint8Array): string {
	const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
	let s = "";
	for (const b of bytes) s += String.fromCharCode(b);
	return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function unb64u(s: string): Uint8Array {
	const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((s.length + 3) % 4));
	return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

export function concat(...parts: Uint8Array[]): Uint8Array {
	const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
	let at = 0;
	for (const p of parts) {
		out.set(p, at);
		at += p.length;
	}
	return out;
}

export async function sha(token: string): Promise<string> {
	const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", enc.encode(token)));
	return [...digest].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/** 32 random bytes, URL-safe: for sign-in links, sessions and PC tokens. */
export const newToken = () => b64u(crypto.getRandomValues(new Uint8Array(32)));

/** A uniformly random six-digit code. */
export function sixDigits(): string {
	const buf = new Uint32Array(1);
	for (;;) {
		crypto.getRandomValues(buf);
		if (buf[0] < 4_294_000_000) return String(buf[0] % 1_000_000).padStart(6, "0");
	}
}

export function joinNames(names: string[]): string {
	const n = names.filter(Boolean);
	if (n.length === 1) return n[0];
	if (n.length === 2) return `${n[0]} and ${n[1]}`;
	return "your family";
}

export function json(data: unknown, status = 200, headers: HeadersInit = {}): Response {
	const h = new Headers(headers);
	h.set("content-type", "application/json");
	return new Response(JSON.stringify(data), { status, headers: h });
}

/** The JSON object a request carries ({} when it carries none). */
export async function bodyOf(request: Request): Promise<Row> {
	const text = await request.text();
	if (!text) return {};
	let data: unknown;
	try {
		data = JSON.parse(text);
	} catch {
		throw new HttpError(400, "send JSON");
	}
	return data && typeof data === "object" && !Array.isArray(data) ? (data as Row) : {};
}
