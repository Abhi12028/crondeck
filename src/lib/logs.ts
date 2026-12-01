// Turns plain log text into rows the viewer can colour: level, timestamp, traceback blocks.

export type Kind = "error" | "warn" | "info" | "debug" | "trace" | "plain";
export type Row = { no: number; ts: string; lv: string; tx: string; kind: Kind };

// "2026-12-01 12:00:01 INFO  message", "2026-12-01T12:00:01,123 [ERROR] message", "12:00:01 WARN message"
const STAMPED = /^(?:\d{4}-\d\d-\d\d[ T])?(\d\d:\d\d:\d\d)(?:[.,]\d+)?(?:Z|[+-]\d\d:?\d\d)?\s+\[?(DEBUG|INFO|NOTICE|WARN|WARNING|ERROR|CRITICAL|FATAL)\]?:?\s+(.*)$/i;
const BARE_LEVEL = /^\[?(DEBUG|INFO|WARN|WARNING|ERROR|CRITICAL|FATAL)\]?:?\s+(.*)$/i;
const PROBLEM = /\b(error|fatal|exception|failed|failure|denied|not found|cannot|can't)\b/i;

const level = (s: string): Kind => {
  const u = s.toUpperCase();
  if (u === "WARN" || u === "WARNING") return "warn";
  if (u === "ERROR" || u === "CRITICAL" || u === "FATAL") return "error";
  if (u === "DEBUG") return "debug";
  return "info";
};

export function classify(text: string): Row[] {
  const lines = text.replace(/\n$/, "").split("\n");
  let inTrace = false;
  return lines.map((raw, i) => {
    let ts = "", lv = "", tx = raw, kind: Kind = "plain";
    const m = raw.match(STAMPED) ?? null;
    const b = m ? null : raw.match(BARE_LEVEL);
    if (m) { ts = m[1]; kind = level(m[2]); tx = m[3]; }
    else if (b) { kind = level(b[1]); tx = b[2]; }
    if (/^Traceback \(most recent call last\)/.test(raw)) inTrace = true;
    if (inTrace) {
      // the traceback ends at its first unindented line after the header: the exception itself
      if (!/^\s/.test(raw) && !/^Traceback/.test(raw)) { inTrace = false; kind = "error"; }
      else kind = "trace";
    } else if (kind === "plain" && PROBLEM.test(raw)) {
      kind = "error";
    }
    if (kind === "error" || kind === "warn" || kind === "info" || kind === "debug") lv = kind === "warn" ? "WARN" : kind.toUpperCase();
    return { no: i + 1, ts, lv, tx, kind };
  });
}

/** The line that best explains a failure: the last error row. */
export const errorRow = (rows: Row[]) => rows.findLast(r => r.kind === "error");

export const isProblem = (r: Row) => r.kind === "error" || r.kind === "warn" || r.kind === "trace";
