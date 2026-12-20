// Encrypts the RustDesk passwords at rest with AES-GCM, keyed from the SECRET_KEY secret.
import { b64u, unb64u } from "./util";

const enc = new TextEncoder();

async function keyFrom(secret: string): Promise<CryptoKey> {
	const raw = await crypto.subtle.digest("SHA-256", enc.encode(secret));
	return crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["encrypt", "decrypt"]);
}

export async function seal(secret: string, text: string): Promise<string> {
	const iv = crypto.getRandomValues(new Uint8Array(12));
	const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv }, await keyFrom(secret), enc.encode(text));
	return `v1.${b64u(iv)}.${b64u(sealed)}`;
}

/** The original text, or null if it can't be opened (wrong key, damaged, old format). */
export async function open(secret: string, sealed: string): Promise<string | null> {
	const [version, iv, data] = sealed.split(".");
	if (version !== "v1" || !iv || !data) return null;
	try {
		const plain = await crypto.subtle.decrypt({ name: "AES-GCM", iv: unb64u(iv) }, await keyFrom(secret), unb64u(data));
		return new TextDecoder().decode(plain);
	} catch {
		return null;
	}
}
