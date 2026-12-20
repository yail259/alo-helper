// Web push, checked the way a browser and a push service would: the message decrypts with the
// browser's keys (RFC 8291) and the VAPID token verifies with the server's public key (RFC 8292).
import { afterEach, expect, it, vi } from "vitest";
import { encryptPayload, hkdf, outbox, vapidAuth } from "../src/notify";
import { b64u, concat, unb64u, type Env } from "../src/util";

const enc = new TextEncoder();
afterEach(() => vi.restoreAllMocks());

async function serverKeys() {
	const pair = (await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"])) as CryptoKeyPair;
	const jwk = (await crypto.subtle.exportKey("jwk", pair.privateKey)) as JsonWebKey;
	const pub = new Uint8Array((await crypto.subtle.exportKey("raw", pair.publicKey)) as ArrayBuffer);
	return { env: { VAPID_PRIVATE_KEY: jwk.d, VAPID_PUBLIC_KEY: b64u(pub), VAPID_SUBJECT: "mailto:sam@example.com" } as Env, verifyKey: pair.publicKey };
}

async function browser() {
	const pair = (await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveBits"])) as CryptoKeyPair;
	const pub = new Uint8Array((await crypto.subtle.exportKey("raw", pair.publicKey)) as ArrayBuffer);
	const auth = crypto.getRandomValues(new Uint8Array(16));
	return { pair, pub, auth, sub: { endpoint: "https://push.example/send/abc", keys: { p256dh: b64u(pub), auth: b64u(auth) } } };
}

/** What the browser does when a push arrives. */
async function decrypt(b: Awaited<ReturnType<typeof browser>>, body: Uint8Array): Promise<string> {
	const salt = body.slice(0, 16);
	const rs = new DataView(body.buffer, body.byteOffset).getUint32(16);
	const idlen = body[20];
	const senderPub = body.slice(21, 21 + idlen);
	expect(rs).toBe(4096);
	const senderKey = await crypto.subtle.importKey("raw", senderPub, { name: "ECDH", namedCurve: "P-256" }, false, []);
	const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: "ECDH", public: senderKey } as any, b.pair.privateKey, 256));
	const ikm = await hkdf(b.auth, shared, concat(enc.encode("WebPush: info\0"), b.pub, senderPub), 32);
	const cek = await hkdf(salt, ikm, enc.encode("Content-Encoding: aes128gcm\0"), 16);
	const nonce = await hkdf(salt, ikm, enc.encode("Content-Encoding: nonce\0"), 12);
	const key = await crypto.subtle.importKey("raw", cek, "AES-GCM", false, ["decrypt"]);
	const plain = new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: nonce }, key, body.slice(21 + idlen)));
	expect(plain.at(-1)).toBe(2); // last-record delimiter
	return new TextDecoder().decode(plain.slice(0, -1));
}

it("encrypts so that only the browser can read it", async () => {
	const b = await browser();
	expect(await decrypt(b, await encryptPayload(b.sub, enc.encode("Possible scam on Mum's PC")))).toBe("Possible scam on Mum's PC");
});

it("signs a VAPID token the push service can verify", async () => {
	const { env, verifyKey } = await serverKeys();
	const header = await vapidAuth(env, "https://push.example/send/abc");
	const [, token, k] = /^vapid t=([^,]+), k=(.+)$/.exec(header)!;
	expect(k).toBe(env.VAPID_PUBLIC_KEY);
	const [h, c, sig] = token.split(".");
	expect(await crypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, verifyKey, unb64u(sig), enc.encode(`${h}.${c}`))).toBe(true);
	const claims = JSON.parse(new TextDecoder().decode(unb64u(c)));
	expect(claims.aud).toBe("https://push.example");
	expect(claims.sub).toBe("mailto:sam@example.com");
	expect(claims.exp).toBeGreaterThan(Date.now() / 1000);
});

it("sends one request per subscription and spots expired ones", async () => {
	const { env } = await serverKeys();
	const live = await browser();
	const gone = await browser();
	gone.sub.endpoint = "https://push.example/send/old";
	const sent: Request[] = [];
	vi.spyOn(globalThis, "fetch").mockImplementation(async (input: RequestInfo | URL, init?: RequestInit) => {
		const req = new Request(input, init);
		sent.push(req.clone());
		return new Response(null, { status: req.url.endsWith("/old") ? 410 : 201 });
	});
	const results = await outbox.push(env, [live.sub, gone.sub], { title: "Possible scam", body: "Fake virus pop-up", urgent: true });
	expect(results).toEqual(["ok", "gone"]);
	const first = sent[0];
	expect(first.headers.get("content-encoding")).toBe("aes128gcm");
	expect(first.headers.get("urgency")).toBe("high");
	expect(first.headers.get("authorization")).toMatch(/^vapid t=/);
	const payload = JSON.parse(await decrypt(live, new Uint8Array(await first.arrayBuffer())));
	expect(payload).toMatchObject({ title: "Possible scam", body: "Fake virus pop-up", urgent: true });
});
