// Run: npm test  (Node strips the TS types on import)
import { test } from "node:test";
import assert from "node:assert/strict";
import { parseCron, runsBetween, nextRuns, describe } from "../src/lib/cron.ts";

const at = s => new Date(s);
const hm = d => `${d.getDate()} ${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;

test("steps, ranges and lists", () => {
  const runs = runsBetween(parseCron("5-55/10 * * * *"), at("2026-12-01T10:00"), at("2026-12-01T11:00"));
  assert.deepEqual(runs.map(d => d.getMinutes()), [5, 15, 25, 35, 45, 55]);
  assert.equal(runsBetween(parseCron("30 7-23 * * *"), at("2026-12-01T00:00"), at("2026-12-02T00:00")).length, 17);
});

test("weekday names, 7 = Sunday, and dom/dow OR", () => {
  // 1 Dec 2026 is a Tuesday
  assert.deepEqual(nextRuns(parseCron("0 9 * * mon-fri"), 3, at("2026-12-04T10:00")).map(hm), ["7 9:00", "8 9:00", "9 9:00"]);
  assert.equal(nextRuns(parseCron("0 0 * * 7"), 1, at("2026-12-01T00:00"))[0].getDay(), 0);
  // day 15 OR any Monday
  assert.deepEqual(nextRuns(parseCron("0 0 15 * 1"), 3, at("2026-12-01T00:00")).map(d => d.getDate()), [7, 14, 15]);
});

test("macros, month rollover, reboot", () => {
  assert.deepEqual(nextRuns(parseCron("@monthly"), 2, at("2026-12-01T00:00")).map(d => [d.getFullYear(), d.getMonth()]), [[2027, 0], [2027, 1]]);
  assert.deepEqual(nextRuns(parseCron("0 0 31 * *"), 2, at("2026-12-31T01:00")).map(d => d.getMonth()), [0, 2]); // skips Feb
  assert.deepEqual(nextRuns(parseCron("@reboot"), 3), []);
});

test("rejects bad input", () => {
  assert.throws(() => parseCron("60 * * * *"), /minute/);
  assert.throws(() => parseCron("* * *"), /5 fields/);
  assert.throws(() => parseCron("*/0 * * * *"), /Step/);
  assert.throws(() => parseCron("0 0 * * funday"), /weekday/);
});

test("describe", () => {
  assert.equal(describe("*/30 * * * *"), "Every 30 minutes");
  assert.equal(describe("0 4 * * *"), "Every day at 04:00");
  assert.equal(describe("5 20 * * 1-5"), "Weekdays at 20:05");
  assert.equal(describe("47 6 * * 7"), "Every Sun at 06:47");
  assert.equal(describe("30 7-23 * * *"), "Hourly at :30, 07:00 to 23:30");
  assert.equal(describe("0 0 1 1 *"), null);
});
