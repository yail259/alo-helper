// Retention: is Alo still running on the PCs it was put on, and is she still asking it things?
// Works on the `activity` table (migration 0005): one row per (who, day, kind). Pure functions here;
// the admin route in index.ts reads the rows and renders the result.

export type Kind = "on" | "ask" | "open";
export interface ActivityRow { who: string; day: string; kind: string; n: number }

const DAY = 86400_000;
const dayNum = (d: string) => Math.floor(Date.parse(d + "T00:00:00Z") / DAY);
const dayStr = (n: number) => new Date(n * DAY).toISOString().slice(0, 10);
/** Monday of the day's ISO week. */
export const weekOf = (d: string) => {
	const n = dayNum(d);
	const dow = (new Date(n * DAY).getUTCDay() + 6) % 7; // Monday 0
	return dayStr(n - dow);
};

export interface Person {
	who: string;
	start: string; // first day seen at all
	days: Record<Kind, Set<number>>; // day numbers with that kind
	asks7: number;
	asksTotal: number;
	last: string; // last day seen
}

export function people(rows: ActivityRow[], prefix: "d:" | "h:"): Map<string, Person> {
	const out = new Map<string, Person>();
	for (const r of rows) {
		if (!r.who.startsWith(prefix)) continue;
		let p = out.get(r.who);
		if (!p) {
			p = { who: r.who, start: r.day, days: { on: new Set(), ask: new Set(), open: new Set() }, asks7: 0, asksTotal: 0, last: r.day };
			out.set(r.who, p);
		}
		if (r.day < p.start) p.start = r.day;
		if (r.day > p.last) p.last = r.day;
		const k = r.kind as Kind;
		if (p.days[k]) p.days[k].add(dayNum(r.day));
		if (k === "ask") p.asksTotal += r.n;
	}
	return out;
}

/** Share (0..1) of people who were active (`kind`) on any day ≥ start+n, among those whose start is ≥ n days ago. */
export function rolling(ps: Person[], kind: Kind, n: number, today: string): { rate: number | null; of: number } {
	const t = dayNum(today);
	const eligible = ps.filter((p) => t - dayNum(p.start) >= n);
	if (!eligible.length) return { rate: null, of: 0 };
	const kept = eligible.filter((p) => {
		const s = dayNum(p.start);
		for (const d of p.days[kind]) if (d >= s + n) return true;
		return false;
	}).length;
	return { rate: kept / eligible.length, of: eligible.length };
}

export interface Cohort { week: string; size: number; cells: (number | null)[] } // cells[k]: share active in week k

/** Weekly cohorts by start week; cell k = share of the cohort active (`kind`) in their k-th week. null = not reached yet. */
export function cohorts(ps: Person[], kind: Kind, today: string, weeks = 9): Cohort[] {
	const t = dayNum(today);
	const by = new Map<string, Person[]>();
	for (const p of ps) {
		const w = weekOf(p.start);
		by.set(w, [...(by.get(w) ?? []), p]);
	}
	return [...by.keys()].sort().map((week) => {
		const group = by.get(week)!;
		const w0 = dayNum(week);
		const cells: (number | null)[] = [];
		for (let k = 0; k < weeks; k++) {
			const from = w0 + 7 * k;
			if (from > t) {
				cells.push(null);
				continue;
			}
			const active = group.filter((p) => [...p.days[kind]].some((d) => d >= from && d < from + 7)).length;
			cells.push(active / group.length);
		}
		return { week, size: group.length, cells };
	});
}

/** People active (`kind`) within the last `n` days, today included. */
export function activeWithin(ps: Person[], kind: Kind, n: number, today: string): number {
	const t = dayNum(today);
	return ps.filter((p) => [...p.days[kind]].some((d) => d > t - n && d <= t)).length;
}

export function summarise(rows: ActivityRow[], today: string, exclude: Set<string> = new Set()) {
	const t = dayNum(today);
	const pcs = [...people(rows, "d:").values()].filter((p) => !exclude.has(p.who));
	for (const p of pcs)
		p.asks7 = rows.filter((r) => r.who === p.who && r.kind === "ask" && dayNum(r.day) > t - 7).reduce((a, r) => a + r.n, 0);
	const helpers = [...people(rows, "h:").values()];
	const lens = (kind: Kind) => ({
		today: activeWithin(pcs, kind, 1, today),
		week: activeWithin(pcs, kind, 7, today),
		month: activeWithin(pcs, kind, 30, today),
		d1: rolling(pcs, kind, 1, today),
		d7: rolling(pcs, kind, 7, today),
		d30: rolling(pcs, kind, 30, today),
		cohorts: cohorts(pcs, kind, today),
	});
	const asksWeek = pcs.reduce((a, p) => a + p.asks7, 0);
	return {
		today,
		pcs: pcs.length,
		on: lens("on"),
		ask: lens("ask"),
		asksWeek,
		helpers: { total: helpers.length, week: activeWithin(helpers, "open", 7, today), month: activeWithin(helpers, "open", 30, today) },
		list: pcs.sort((a, b) => (a.last < b.last ? 1 : -1)),
	};
}
