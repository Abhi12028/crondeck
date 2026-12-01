// 5-field cron expressions with Vixie cron semantics: names, ranges, steps, lists, @macros.

export type Cron = {
  reboot?: false;
  min: Set<number>; hour: Set<number>; dom: Set<number>; mon: Set<number>; dow: Set<number>;
  domStar: boolean; dowStar: boolean;
} | { reboot: true };

const MACROS: Record<string, string> = {
  "@yearly": "0 0 1 1 *", "@annually": "0 0 1 1 *", "@monthly": "0 0 1 * *", "@weekly": "0 0 * * 0",
  "@daily": "0 0 * * *", "@midnight": "0 0 * * *", "@hourly": "0 * * * *",
};
const MON = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DOW = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
export const DOW_LABEL = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

function field(src: string, min: number, max: number, names: string[] | null, label: string): Set<number> {
  const set = new Set<number>();
  const weekday = label === "weekday";
  const val = (v: string) => {
    const i = names ? names.indexOf(v.toLowerCase()) : -1;
    if (i >= 0) return i + min;
    if (!/^\d+$/.test(v)) throw new Error(`"${v}" is not valid in the ${label} field`);
    return Number(v);
  };
  for (const part of src.split(",")) {
    const [range, stepS] = part.split("/");
    const step = stepS === undefined ? 1 : Number(stepS);
    if (!Number.isInteger(step) || step < 1) throw new Error(`Step "${stepS}" in the ${label} field must be a positive number`);
    let lo: number, hi: number;
    if (range === "*") [lo, hi] = [min, max];
    else if (range.includes("-")) [lo, hi] = range.split("-").map(val);
    else { lo = val(range); hi = stepS !== undefined ? max : lo; }
    const top = weekday ? 7 : max; // 7 is Sunday too
    if (lo < min || hi > top || lo > hi) throw new Error(`${range} is outside the ${label} range ${min}–${max}`);
    for (let v = lo; v <= hi; v += step) set.add(weekday && v === 7 ? 0 : v);
  }
  return set;
}

export function parseCron(expr: string): Cron {
  const e = expr.trim();
  if (e === "@reboot") return { reboot: true };
  const f = (MACROS[e.toLowerCase()] ?? e).split(/\s+/);
  if (f.length !== 5) throw new Error(`Expected 5 fields (minute hour day month weekday), got ${f.length}`);
  return {
    min: field(f[0], 0, 59, null, "minute"),
    hour: field(f[1], 0, 23, null, "hour"),
    dom: field(f[2], 1, 31, null, "day"),
    mon: field(f[3], 1, 12, MON, "month"),
    dow: field(f[4], 0, 6, DOW, "weekday"),
    domStar: f[2].startsWith("*"),
    dowStar: f[4].startsWith("*"),
  };
}

function dayMatches(c: Exclude<Cron, { reboot: true }>, d: Date) {
  const a = c.dom.has(d.getDate()), b = c.dow.has(d.getDay());
  if (c.domStar && c.dowStar) return true;
  if (c.domStar) return b;
  if (c.dowStar) return a;
  return a || b; // cron ORs day-of-month and weekday when both are restricted
}

/** Run times strictly after `from` and before `to`, at most `cap`. */
// ponytail: naive local-time stepping; runs inside a DST transition hour may be off by one
export function runsBetween(c: Cron, from: Date, to: Date, cap = 2000): Date[] {
  const out: Date[] = [];
  if (c.reboot) return out;
  const t = new Date(from);
  t.setSeconds(0, 0);
  t.setMinutes(t.getMinutes() + 1);
  for (let guard = 0; t < to && out.length < cap && guard < 200_000; guard++) {
    if (!c.mon.has(t.getMonth() + 1)) { t.setMonth(t.getMonth() + 1, 1); t.setHours(0, 0, 0, 0); continue; }
    if (!dayMatches(c, t)) { t.setDate(t.getDate() + 1); t.setHours(0, 0, 0, 0); continue; }
    if (!c.hour.has(t.getHours())) { t.setHours(t.getHours() + 1, 0, 0, 0); continue; }
    if (!c.min.has(t.getMinutes())) { t.setMinutes(t.getMinutes() + 1, 0, 0); continue; }
    out.push(new Date(t));
    t.setMinutes(t.getMinutes() + 1);
  }
  return out;
}

export const nextRuns = (c: Cron, n: number, from = new Date()) =>
  runsBetween(c, from, new Date(from.getTime() + 5 * 366 * 864e5), n);

export const pad = (n: number | string) => String(n).padStart(2, "0");

/** Plain-English schedule, or null when no simple phrasing fits. */
export function describe(expr: string): string | null {
  const e = expr.trim();
  if (e === "@reboot") return "Once, at every boot";
  const [m, h, dom, mon, dow] = (MACROS[e.toLowerCase()] ?? e).split(/\s+/);
  const num = (s: string) => /^\d+$/.test(s);
  const at = num(m) && num(h) ? `at ${pad(h)}:${pad(m)}` : null;
  const day = (x: string) => DOW_LABEL[Number(x) % 7] ?? x;
  const days = (s: string) => s.split(",").map(p => p.split("-").map(day).join("–")).join(", ");
  if (mon !== "*") return null;
  if (m === "*" && h === "*" && dom === "*" && dow === "*") return "Every minute";
  let mm = m.match(/^\*\/(\d+)$/);
  if (mm && h === "*" && dom === "*" && dow === "*") return `Every ${mm[1]} minutes`;
  mm = m.match(/^(\d+)-\d+\/(\d+)$/);
  if (mm && h === "*" && dom === "*" && dow === "*") return `Every ${mm[2]} minutes from :${pad(mm[1])}`;
  if (num(m) && h === "*" && dom === "*" && dow === "*") return `Every hour at :${pad(m)}`;
  const hr = h.match(/^(\d+)-(\d+)$/);
  if (num(m) && hr && dom === "*" && dow === "*") return `Hourly at :${pad(m)}, ${pad(hr[1])}:00 to ${pad(hr[2])}:${pad(m)}`;
  if (at && dom === "*" && dow === "*") return `Every day ${at}`;
  if (at && dom === "*") return `${dow === "1-5" ? "Weekdays" : "Every " + days(dow)} ${at}`;
  if (at && num(dom) && dow === "*") return `Day ${dom} of every month ${at}`;
  return null;
}

export function rel(d: Date | number, now = Date.now()): string {
  const s = Math.round((+d - now) / 1000), a = Math.abs(s);
  const txt = a < 60 ? `${a}s`
    : a < 3600 ? `${Math.round(a / 60)} min`
    : a < 86400 ? `${Math.floor(a / 3600)}h ${Math.round((a % 3600) / 60)}m`
    : `${Math.round(a / 86400)} days`;
  return s >= 0 ? `in ${txt}` : `${txt} ago`;
}

/** DD/MM HH:MM with weekday. */
export const fmt = (d: Date | number) => {
  const x = new Date(d);
  return `${DOW_LABEL[x.getDay()]} ${pad(x.getDate())}/${pad(x.getMonth() + 1)} ${pad(x.getHours())}:${pad(x.getMinutes())}`;
};
