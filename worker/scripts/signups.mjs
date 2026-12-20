// Who may start a new family. Changes take effect at once, with no redeploy.
//   npm run signups                      list them
//   npm run signups -- add you@x.com     allow an email (or '*' for anyone)
//   npm run signups -- remove you@x.com  take one off
// Invited helpers can always join, whether or not they're on this list.
import { spawnSync } from "node:child_process";

const [cmd = "list", raw] = process.argv.slice(2);
const email = (raw ?? "").trim().toLowerCase();
const looksLikeEmail = email === "*" || /^[^\s@'"]+@[^\s@'"]+\.[^\s@'"]+$/.test(email);

let sql;
if (cmd === "list") sql = "SELECT email, datetime(added,'unixepoch') AS added FROM signup_emails ORDER BY added";
else if ((cmd === "add" || cmd === "remove") && looksLikeEmail)
	sql =
		cmd === "add"
			? `INSERT OR IGNORE INTO signup_emails (email, added) VALUES ('${email}', unixepoch())`
			: `DELETE FROM signup_emails WHERE email='${email}'`;
else {
	console.error("Usage: npm run signups [-- add EMAIL | -- remove EMAIL]");
	process.exit(1);
}

const win = process.platform === "win32";
const run = spawnSync("npx", ["wrangler", "d1", "execute", "alo", "--remote", "--command", win ? `"${sql}"` : sql], {
	stdio: "inherit",
	shell: process.platform === "win32", // npx is npx.cmd there
});
process.exit(run.status ?? 1);
