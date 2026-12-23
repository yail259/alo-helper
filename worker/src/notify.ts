// Reaching helpers: web push to their phones and computers (RFC 8291 encryption, RFC 8292 VAPID),
// plus email through Cloudflare Email Service for sign-in links and urgent alerts.
import { b64u, concat, unb64u, type Env } from "./util";

export interface PushSub {
	endpoint: string;
	keys: { p256dh: string; auth: string };
}
export type PushResult = "ok" | "gone" | "error";

const enc = new TextEncoder();

export const pushConfigured = (env: Env) => Boolean(env.VAPID_PRIVATE_KEY && env.VAPID_PUBLIC_KEY);

/** The Authorization header that proves to the push service that this server sent the message. */
export async function vapidAuth(env: Env, endpoint: string, ttlSeconds = 12 * 3600): Promise<string> {
	const pub = unb64u(env.VAPID_PUBLIC_KEY!);
	const key = await crypto.subtle.importKey(
		"jwk",
		{ kty: "EC", crv: "P-256", d: env.VAPID_PRIVATE_KEY, x: b64u(pub.slice(1, 33)), y: b64u(pub.slice(33, 65)), ext: true },
		{ name: "ECDSA", namedCurve: "P-256" },
		false,
		["sign"],
	);
	const part = (o: object) => b64u(enc.encode(JSON.stringify(o)));
	const unsigned = `${part({ typ: "JWT", alg: "ES256" })}.${part({
		aud: new URL(endpoint).origin,
		exp: Math.floor(Date.now() / 1000) + ttlSeconds,
		sub: env.VAPID_SUBJECT || "mailto:admin@example.com",
	})}`;
	const sig = await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, enc.encode(unsigned));
	return `vapid t=${unsigned}.${b64u(sig)}, k=${env.VAPID_PUBLIC_KEY}`;
}

export async function hkdf(salt: Uint8Array, ikm: Uint8Array, info: Uint8Array, bytes: number): Promise<Uint8Array> {
	const key = await crypto.subtle.importKey("raw", ikm, "HKDF", false, ["deriveBits"]);
	return new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt, info }, key, bytes * 8));
}

/** Encrypts a payload for one browser subscription (aes128gcm, a single record). */
export async function encryptPayload(sub: PushSub, payload: Uint8Array): Promise<Uint8Array> {
	const uaPublic = unb64u(sub.keys.p256dh);
	const uaKey = await crypto.subtle.importKey("raw", uaPublic, { name: "ECDH", namedCurve: "P-256" }, false, []);
	const mine = (await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveBits"])) as CryptoKeyPair;
	const myPublic = new Uint8Array((await crypto.subtle.exportKey("raw", mine.publicKey)) as ArrayBuffer);
	const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: "ECDH", public: uaKey } as any, mine.privateKey, 256));
	const ikm = await hkdf(unb64u(sub.keys.auth), shared, concat(enc.encode("WebPush: info\0"), uaPublic, myPublic), 32);
	const salt = crypto.getRandomValues(new Uint8Array(16));
	const cek = await hkdf(salt, ikm, enc.encode("Content-Encoding: aes128gcm\0"), 16);
	const nonce = await hkdf(salt, ikm, enc.encode("Content-Encoding: nonce\0"), 12);
	const aes = await crypto.subtle.importKey("raw", cek, "AES-GCM", false, ["encrypt"]);
	const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce }, aes, concat(payload, new Uint8Array([2]))));
	const header = new Uint8Array(21 + myPublic.length);
	header.set(salt, 0);
	new DataView(header.buffer).setUint32(16, 4096);
	header[20] = myPublic.length;
	header.set(myPublic, 21);
	return concat(header, sealed);
}

async function pushOne(env: Env, sub: PushSub, payload: Record<string, unknown>): Promise<PushResult> {
	try {
		const res = await fetch(sub.endpoint, {
			method: "POST",
			headers: {
				Authorization: await vapidAuth(env, sub.endpoint),
				"Content-Encoding": "aes128gcm",
				"Content-Type": "application/octet-stream",
				TTL: String(24 * 3600),
				Urgency: payload.urgent ? "high" : "normal",
			},
			body: await encryptPayload(sub, enc.encode(JSON.stringify(payload))),
		});
		if (res.status === 404 || res.status === 410) return "gone"; // the subscription expired: delete it
		return res.ok ? "ok" : "error";
	} catch (e) {
		console.warn("push failed:", e); // one bad subscription must not stop the others
		return "error";
	}
}

async function sendEmail(env: Env, to: string, subject: string, text: string): Promise<boolean> {
	if (!env.EMAIL || !env.MAIL_FROM) {
		// Never the text: it can hold a sign-in link, and logs are kept. `npm run signin-link` makes one by hand.
		console.warn("email isn't set up (MAIL_FROM and the EMAIL binding), so nothing was sent");
		if (env.LOG_EMAILS === "1") console.log(`EMAIL to=${to} subject=${subject}\n${text}`); // local testing only
		return false;
	}
	try {
		await env.EMAIL.send({ to, from: { email: env.MAIL_FROM, name: "Alo" }, subject, text });
		return true;
	} catch (e: any) {
		console.warn(`email to ${to} failed: ${e?.code ?? ""} ${e?.message ?? e}`);
		return false;
	}
}

/** Everything that leaves the server for a person. Tests swap these out. */
export const outbox = {
	email: sendEmail,
	async push(env: Env, subs: PushSub[], payload: Record<string, unknown>): Promise<PushResult[]> {
		if (!pushConfigured(env) || !subs.length) return [];
		return Promise.all(subs.map((s) => pushOne(env, s, payload)));
	},
};
