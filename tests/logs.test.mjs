import { test } from "node:test";
import assert from "node:assert/strict";
import { classify, errorRow } from "../src/lib/logs.ts";

test("levels and timestamps", () => {
  const rows = classify("2026-12-01 12:00:01 INFO  Starting\n2026-12-01T12:00:02,331 [WARNING] Slow query\nERROR: disk full\nplain line\n");
  assert.deepEqual(rows.map(r => [r.ts, r.kind, r.tx]), [
    ["12:00:01", "info", "Starting"], ["12:00:02", "warn", "Slow query"], ["", "error", "disk full"], ["", "plain", "plain line"],
  ]);
});

test("python traceback folds and its last line is the error", () => {
  const rows = classify([
    "2026-12-01 12:00:01 INFO  Connecting", "Traceback (most recent call last):",
    '  File "a.py", line 4, in main', "    db.connect()",
    "pymysql.err.OperationalError: (2003, \"Can't connect\")", "after",
  ].join("\n"));
  assert.deepEqual(rows.map(r => r.kind), ["info", "trace", "trace", "trace", "error", "plain"]);
  assert.equal(errorRow(rows).no, 5);
});

test("unlabelled problem lines count as errors", () => {
  const rows = classify("fatal: unable to access 'https://x/'\nrsync: failed to set times\nDone");
  assert.deepEqual(rows.map(r => r.kind), ["error", "error", "plain"]);
  assert.equal(errorRow(rows).tx, "rsync: failed to set times");
});
