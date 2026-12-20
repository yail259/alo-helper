// D1 (SQLite) helpers: the same small surface the old server's DB class had.
import { now, type Row } from "./util";

export class DB {
	constructor(readonly d1: D1Database) {}

	async q(sql: string, ...args: unknown[]): Promise<Row[]> {
		return (await this.d1.prepare(sql).bind(...args.map(clean)).all<Row>()).results;
	}

	async one(sql: string, ...args: unknown[]): Promise<Row | null> {
		return (await this.d1.prepare(sql).bind(...args.map(clean)).first<Row>()) ?? null;
	}

	async run(sql: string, ...args: unknown[]): Promise<void> {
		await this.d1.prepare(sql).bind(...args.map(clean)).run();
	}

	async insert(sql: string, ...args: unknown[]): Promise<number> {
		return (await this.d1.prepare(sql).bind(...args.map(clean)).run()).meta.last_row_id;
	}

	/** Record one attempt for `key`; false if there were already `limit` in the last `window` seconds. */
	async rateOk(key: string, limit: number, window: number): Promise<boolean> {
		const t = now();
		const [, counted] = await this.d1.batch([
			this.d1.prepare("DELETE FROM rate WHERE time < ?").bind(t - 86400),
			this.d1.prepare("SELECT COUNT(*) AS n FROM rate WHERE key=? AND time>?").bind(key, t - window),
		]);
		if (((counted.results[0] as Row)?.n ?? 0) >= limit) return false;
		await this.run("INSERT INTO rate VALUES (?,?)", key, t);
		return true;
	}
}

// D1 takes null, numbers, strings and bytes: no undefined, no booleans
const clean = (v: unknown) => (v === undefined ? null : typeof v === "boolean" ? Number(v) : v);
