// For whoever runs this server, from their own computer (it uses your Cloudflare sign-in):
//   npm run signin-link -- you@x.com       a sign-in link, for when email isn't set up (works once, 20 minutes)
//   npm run reset-passkeys -- you@x.com    lost every device with a passkey: they make a new one next time.
//                                          Be sure it's really them first; ring them.
import { createHash, randomBytes } from "node:crypto";
import { spawnSync } from "node:child_process";

const [cmd, raw] = process.argv.slice(2);
const email = (raw ?? "").trim().toLowerCase();
if (!["signin-link", "reset-passkeys"].includes(cmd) || !/^[^\s@'"\\]+@[^\s@'"\\]+\.[^\s@'"\\]+$/.test(email)) {
	console.error("Usage: npm run signin-link -- EMAIL | npm run reset-passkeys -- EMAIL");
	process.exit(1);
}
const token = randomBytes(32).toString("base64url");
const sql =
	cmd === "signin-link"
		? `INSERT INTO login_links SELECT '${createHash("sha256").update(token).digest("hex")}', '${email}', unixepoch()+1200 WHERE EXISTS (SELECT 1 FROM helpers WHERE email='${email}' UNION SELECT 1 FROM invites WHERE email='${email}' UNION SELECT 1 FROM signup_emails WHERE email IN ('${email}','*')) RETURNING expires`
		: `DELETE FROM passkeys WHERE helper_id=(SELECT id FROM helpers WHERE email='${email}') RETURNING created`;
const win = process.platform === "win32";
const where = process.env.LOCAL ? "--local" : "--remote";
const run = spawnSync("npx", ["wrangler", "d1", "execute", "alo", where, "--json", "--command", win ? `"${sql}"` : sql], { encoding: "utf8", shell: win });
if (run.status !== 0) {
	console.error(run.stderr || run.stdout);
	process.exit(1);
}
const rows = JSON.parse(run.stdout.slice(run.stdout.indexOf("[")))[0].results.length;
if (cmd === "reset-passkeys") console.log(rows ? `Removed ${rows} passkey(s).` : "They had no passkeys.");
else if (!rows) console.log("That email isn't allowed to sign in yet (npm run signups -- add EMAIL).");
else console.log(`${process.env.ALO_SERVER_URL ?? "https://alo.blueprintlab.workers.dev"}/auth/verify?token=${token}`);
