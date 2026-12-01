export type Tracking = { slug: string; notify: boolean; keep: number; log: string | null };

export type Job = {
  id: string; source: "user" | "system" | "timer"; file: string; user: string; name: string;
  command: string; // what the job does (the wrapper is stripped for tracked jobs)
  cronCommand: string; // exactly what cron runs
  expr: string | null; spec: string | null; starts: number[]; next: number | null; today: number[];
  result: string | null; exitCode: number | null; logFile: string | null;
  line: number | null; raw: string | null; paused: boolean; tracking: Tracking | null;
};

export type RunInfo = { start: number; end: number | null; code: number | null };
export type RunResult = { code: number | null; output: string; ms: number; timedOut: boolean };

/** Single-quote for sh. `~/x` keeps expanding: it becomes "$HOME"/'x'. */
export function shq(p: string): string {
  if (/^[\w@%+=:,./~-]+$/.test(p)) return p;
  const q = (s: string) => `'${s.replace(/'/g, `'\\''`)}'`;
  return p.startsWith("~/") ? `"$HOME"/${q(p.slice(2))}` : q(p);
}

/** Cron turns a bare % into a newline; escape them so the command runs as written. */
export const cronEscape = (cmd: string) => cmd.replace(/(?<!\\)%/g, "\\%");

export const slugify = (s: string) =>
  s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 40).replace(/-+$/, "") || "job";
