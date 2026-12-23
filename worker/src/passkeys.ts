// Passkeys (WebAuthn): the second step before remote help, and before changing who is in the family.
// Reading someone's email is enough to sign in; it isn't enough for these.
import {
	generateAuthenticationOptions,
	generateRegistrationOptions,
	verifyAuthenticationResponse,
	verifyRegistrationResponse,
	type AuthenticatorTransport,
} from "@simplewebauthn/server";
import type { DB } from "./db";
import { b64u, HttpError, now, unb64u, type Row } from "./util";

const CHALLENGE_SECONDS = 300;
/** After a passkey check, this sign-in may do protected things for this long. */
export const VERIFIED_SECONDS = 600;

export interface Site {
	origin: string;
	rpId: string;
}
export const siteOf = (publicUrl: string): Site => ({ origin: new URL(publicUrl).origin, rpId: new URL(publicUrl).hostname });

const keysOf = (db: DB, helperId: number) => db.q("SELECT * FROM passkeys WHERE helper_id=?", helperId);
const transports = (k: Row) => JSON.parse(k.transports) as AuthenticatorTransport[];

/** What the browser needs to make a passkey ("add") or use one ("use"). The challenge is kept with the sign-in. */
export async function options(db: DB, site: Site, helper: Row, session: string, kind: "add" | "use"): Promise<object> {
	const keys = await keysOf(db, helper.id);
	const out =
		kind === "add"
			? await generateRegistrationOptions({
					rpName: "Alo",
					rpID: site.rpId,
					userName: helper.email,
					userDisplayName: helper.name || helper.email,
					userID: new TextEncoder().encode(`alo-helper-${helper.id}`),
					excludeCredentials: keys.map((k) => ({ id: k.id, transports: transports(k) })),
					authenticatorSelection: { residentKey: "preferred", userVerification: "required" },
				})
			: await generateAuthenticationOptions({
					rpID: site.rpId,
					userVerification: "required",
					allowCredentials: keys.map((k) => ({ id: k.id, transports: transports(k) })),
				});
	await db.run("UPDATE sessions SET challenge=?, challenge_expires=? WHERE token_hash=?", `${kind}:${out.challenge}`, now() + CHALLENGE_SECONDS, session);
	return out;
}

/** The challenge this sign-in was given for `kind`; each works once. */
async function takeChallenge(db: DB, session: string, kind: string): Promise<string> {
	const row = await db.one("SELECT challenge, challenge_expires FROM sessions WHERE token_hash=?", session);
	await db.run("UPDATE sessions SET challenge=NULL WHERE token_hash=?", session);
	if (!row?.challenge?.startsWith(`${kind}:`) || row.challenge_expires < now()) throw new HttpError(400, "That took too long. Please try again.");
	return row.challenge.slice(kind.length + 1);
}

const markVerified = (db: DB, session: string) =>
	db.run("UPDATE sessions SET verified_until=? WHERE token_hash=?", now() + VERIFIED_SECONDS, session);

export async function add(db: DB, site: Site, helper: Row, session: string, response: any): Promise<void> {
	const expectedChallenge = await takeChallenge(db, session, "add");
	const r = await verifyRegistrationResponse({
		response, expectedChallenge, expectedOrigin: site.origin, expectedRPID: site.rpId, requireUserVerification: true,
	}).catch((e) => {
		console.warn("passkey refused:", e?.message);
		return null;
	});
	if (!r?.verified) throw new HttpError(400, "That passkey didn't work. Please try again.");
	const c = r.registrationInfo.credential;
	await db.run("INSERT INTO passkeys (id, helper_id, public_key, counter, transports, created) VALUES (?,?,?,?,?,?)",
		c.id, helper.id, b64u(c.publicKey), c.counter, JSON.stringify(c.transports ?? []), now());
	await markVerified(db, session);
}

export async function use(db: DB, site: Site, helper: Row, session: string, response: any): Promise<void> {
	const expectedChallenge = await takeChallenge(db, session, "use");
	const key = await db.one("SELECT * FROM passkeys WHERE id=? AND helper_id=?", String(response?.id ?? ""), helper.id);
	if (!key) throw new HttpError(400, "That passkey isn't one of yours.");
	const r = await verifyAuthenticationResponse({
		response, expectedChallenge, expectedOrigin: site.origin, expectedRPID: site.rpId, requireUserVerification: true,
		credential: { id: key.id, publicKey: unb64u(key.public_key) as Uint8Array<ArrayBuffer>, counter: key.counter, transports: transports(key) },
	}).catch((e) => {
		console.warn("passkey refused:", e?.message);
		return null;
	});
	if (!r?.verified) throw new HttpError(400, "That passkey didn't work. Please try again.");
	await db.run("UPDATE passkeys SET counter=? WHERE id=?", r.authenticationInfo.newCounter, key.id);
	await markVerified(db, session);
}

/** Throws unless this sign-in passed a passkey check in the last few minutes. The app reads `code`. */
export async function requireVerified(db: DB, helper: Row, session: string): Promise<void> {
	const row = await db.one("SELECT verified_until FROM sessions WHERE token_hash=?", session);
	if (row && row.verified_until > now()) return;
	const has = await db.one("SELECT 1 FROM passkeys WHERE helper_id=?", helper.id);
	throw new HttpError(403, has ? "Please confirm it's you with your passkey." : "Please set up a passkey first.", has ? "passkey_use" : "passkey_add");
}
