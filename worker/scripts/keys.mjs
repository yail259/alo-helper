// Makes the keys the server needs and saves them straight into the Worker's secrets, so they are never
// shown on screen:
//   SECRET_KEY          encrypts the stored RustDesk passwords
//   VAPID_PRIVATE_KEY   signs phone notifications
//   VAPID_PUBLIC_KEY    the family app hands this to the phone's browser
//
//   npm run keys            (after the first `npm run deploy`)
//
// Run it once. New keys would make the saved RustDesk passwords unreadable and stop notifications on
// every phone until it is turned on again, so it refuses if the keys are already there.
import { spawnSync } from "node:child_process";

const b64u = (bytes) => Buffer.from(bytes).toString("base64url");

function wrangler(args, input) {
	const run = spawnSync("npx", ["wrangler", ...args], {
		input,
		encoding: "utf8",
		stdio: ["pipe", "pipe", "inherit"],
		shell: process.platform === "win32", // npx is npx.cmd there
	});
	if (run.status !== 0) {
		console.error(`\n\`wrangler ${args.join(" ")}\` didn't work (see above).`);
		console.error("Sign in with `npx wrangler login` and deploy once with `npm run deploy`, then try again.");
		process.exit(1);
	}
	return run.stdout;
}

const listed = wrangler(["secret", "list", "--format", "json"]);
const names = new Set(JSON.parse(listed.slice(listed.indexOf("["))).map((s) => s.name));
const ours = ["SECRET_KEY", "VAPID_PRIVATE_KEY", "VAPID_PUBLIC_KEY"];
const already = ours.filter((n) => names.has(n));
if (already.length) {
	console.error(`Already set: ${already.join(", ")}. Nothing changed.`);
	console.error("To replace one anyway: npx wrangler secret put NAME");
	process.exit(1);
}

const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
const keys = {
	SECRET_KEY: b64u(crypto.getRandomValues(new Uint8Array(32))),
	VAPID_PRIVATE_KEY: (await crypto.subtle.exportKey("jwk", pair.privateKey)).d,
	VAPID_PUBLIC_KEY: b64u(await crypto.subtle.exportKey("raw", pair.publicKey)),
};
wrangler(["secret", "bulk"], JSON.stringify(keys));
console.log(`Saved ${ours.join(", ")} to the Worker's secrets.`);
