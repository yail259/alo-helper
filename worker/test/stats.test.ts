// Retention maths, and that the server records activity and keeps /admin to the owner.
import { env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { cohorts, people, rolling, summarise, weekOf, type ActivityRow } from "../src/stats";
import { Client, familyWithPc, signIn, world } from "./helpers";

const row = (who: string, day: string, kind = "on", n = 1): ActivityRow => ({ who, day, kind, n });

describe("retention maths", () => {
	it("finds the Monday of a week", () => {
		expect(weekOf("2026-12-14")).toBe("2026-12-14"); // a Monday
		expect(weekOf("2026-12-20")).toBe("2026-12-14"); // Sunday
		expect(weekOf("2026-12-21")).toBe("2026-12-21");
	});

	it("counts D1 / D7 rolling retention only among PCs old enough", () => {
		const rows = [
			row("d:1", "2026-12-01"), row("d:1", "2026-12-02"), row("d:1", "2026-12-09"), // stays
			row("d:2", "2026-12-01"), // never comes back
			row("d:3", "2026-12-13"), row("d:3", "2026-12-14"), // too new for D7
		];
		const ps = [...people(rows, "d:").values()];
		expect(rolling(ps, "on", 1, "2026-12-14")).toEqual({ rate: 2 / 3, of: 3 });
		expect(rolling(ps, "on", 7, "2026-12-14")).toEqual({ rate: 1 / 2, of: 2 });
		expect(rolling(ps, "on", 30, "2026-12-14")).toEqual({ rate: null, of: 0 });
	});

	it("builds weekly cohorts and leaves future weeks empty", () => {
		const rows = [row("d:1", "2026-12-01"), row("d:1", "2026-12-08"), row("d:2", "2026-12-02")];
		const [c] = cohorts([...people(rows, "d:").values()], "on", "2026-12-14", 4);
		expect(c.week).toBe("2026-11-30");
		expect(c.size).toBe(2);
		expect(c.cells).toEqual([1, 0.5, 0, null]);
	});

	it("separates asking from running and can leave test PCs out", () => {
		const rows = [row("d:1", "2026-12-14"), row("d:1", "2026-12-14", "ask", 3), row("d:2", "2026-12-14"), row("h:5", "2026-12-14", "open")];
		const s = summarise(rows, "2026-12-14");
		expect([s.pcs, s.on.today, s.ask.today, s.asksWeek, s.helpers.week]).toEqual([2, 2, 1, 3, 1]);
		expect(summarise(rows, "2026-12-14", new Set(["d:1"])).ask.today).toBe(0);
	});
});

describe("activity on the server", () => {
	it("records asks, days on and family visits, and shows /admin only to the owner", async () => {
		const w = world();
		const { pc, auth, did, helper } = await familyWithPc(w, "sam@example.com");
		await pc.get("/api/device/config", { headers: auth });
		expect((await pc.post("/api/device/activity", { question: "How do I make the text bigger?", answer: "…" }, { headers: auth })).status).toBe(200);
		await pc.post("/api/device/activity", { question: "What time is it?", answer: "…" }, { headers: auth });
		const kinds = await env.DB.prepare("SELECT kind, n FROM activity WHERE who=? ORDER BY kind").bind(`d:${did}`).all();
		expect(kinds.results).toEqual([
			{ kind: "ask", n: 2 },
			{ kind: "on", n: 1 },
		]);
		const stored = await env.DB.prepare("SELECT * FROM activity").all();
		expect(JSON.stringify(stored.results)).not.toContain("bigger"); // counts only, never the question

		// not signed in, or signed in but not an admin: the page doesn't exist
		expect((await new Client().get("/admin")).status).toBe(404);
		const eve = await signIn(w, "eve@example.com");
		expect((await eve.get("/admin")).status).toBe(404);
		expect((await eve.get("/api/admin/retention")).status).toBe(404);

		// the owner (ADMIN_EMAILS) sees the numbers
		const page = await helper.get("/admin");
		expect(page.status).toBe(200);
		const text = await page.text();
		expect(text).toContain("Alo retention");
		expect(text).toContain("GRANDMA-PC");
		const data = await helper.json("GET", "/api/admin/retention");
		expect(data.ask.today).toBeGreaterThanOrEqual(1);
		expect(data.devices.find((d: { id: number }) => d.id === did)).toMatchObject({ asks_total: 2, person: "Grandma" });
		expect(data.helpers.week).toBeGreaterThanOrEqual(1);
	});
});
