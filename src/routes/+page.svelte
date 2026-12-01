<script lang="ts">
  import "../app.css";
  import { invoke } from "@tauri-apps/api/core";
  import { parseCron, runsBetween, nextRuns, describe, rel, fmt, pad, type Cron } from "$lib/cron";
  import type { Job, RunResult } from "$lib/types";
  import Builder from "$lib/Builder.svelte";
  import RunsView from "$lib/RunsView.svelte";

  type Status = "ok" | "missed" | "fail" | "idle" | "bad" | "paused";
  type Tick = { t: number; kind: "ran" | "missed" | "past" | "future" | "last" | "paused" };
  type View = {
    job: Job; cron: Cron | null; error: string | null; status: Status; label: string;
    next: number | null; ticks: Tick[]; strip: boolean[]; lastStart: number | null;
  };
  type Draft = { id: string; expr: string; cmd: string };
  type Backup = { name: string; time: number; why: string; text: string };

  const SRC_LABEL = { user: "My crontab", system: "System cron", timer: "systemd timer" };
  const DAY = 864e5;
  const minute = (t: number) => Math.floor(t / 6e4);
  const PRESETS: [string, string][] = [
    ["Every 15 min", "*/15 * * * *"], ["Hourly", "0 * * * *"], ["Daily 02:00", "0 2 * * *"],
    ["Weekdays 09:00", "0 9 * * 1-5"], ["Mondays 09:00", "0 9 * * 1"], ["Monthly, 1st", "0 0 1 * *"],
  ];

  let jobs = $state<Job[]>([]);
  let loading = $state(true);
  let loadError = $state<string | null>(null);
  let now = $state(Date.now());
  let filter = $state("all");
  let q = $state("");
  let sel = $state<string | null>(null);
  let logText = $state<string | null>(null);
  let logError = $state<string | null>(null);
  let mode = $state<"jobs" | "backups" | "new" | "runs">("jobs");
  let draft = $state<Draft | null>(null);
  let busy = $state<string | null>(null); // which action is in flight
  let actionError = $state<string | null>(null);
  let confirmDelete = $state(false);
  let runs = $state<Record<string, RunResult | "running">>({});
  let runsRefresh = $state(0);
  let backups = $state<Backup[]>([]);
  let bkSel = $state(0);
  let confirmRestore = $state(false);
  let toastMsg = $state<string | null>(null);
  let toastTimer: ReturnType<typeof setTimeout>;

  const dayStart = () => { const d = new Date(); d.setHours(0, 0, 0, 0); return +d; };
  const toast = (m: string) => { toastMsg = m; clearTimeout(toastTimer); toastTimer = setTimeout(() => (toastMsg = null), 2800); };

  async function load() {
    loading = true;
    try {
      jobs = await invoke<Job[]>("load_jobs", { dayStart: dayStart() });
      loadError = null;
      if (!sel || !jobs.some(j => j.id === sel)) select(jobs[0]?.id ?? null);
    } catch (e) {
      loadError = `Could not read jobs: ${e}`;
    } finally {
      loading = false;
      now = Date.now();
    }
  }

  function select(id: string | null) {
    sel = id;
    const j = jobs.find(x => x.id === id);
    draft = j?.source === "user" ? { id: j.id, expr: j.expr ?? "", cmd: j.command } : null;
    confirmDelete = false;
    actionError = null;
    if (mode === "runs" && j?.source !== "user") mode = "jobs";
  }

  /** Run a backend write, then reload. A CHANGED error means the crontab moved under us. */
  async function act(name: string, cmd: string, args: Record<string, unknown>, done: string, after?: () => void): Promise<boolean> {
    busy = name;
    actionError = null;
    try {
      await invoke(cmd, args);
      after?.();
      await load();
      toast(done);
      return true;
    } catch (e) {
      const msg = String(e);
      actionError = msg.replace(/^CHANGED: /, "");
      if (msg.startsWith("CHANGED")) { await load(); select(sel); actionError = msg.replace(/^CHANGED: /, ""); }
      return false;
    } finally {
      busy = null;
    }
  }

  /** Run now. Tracked jobs record the run, so open it in Runs and logs; others show output inline. */
  async function runNow(j: Job) {
    runs[j.id] = "running";
    try {
      const r = await invoke<RunResult>("run_job", { command: j.cronCommand });
      if (j.tracking) {
        delete runs[j.id];
        sel = j.id;
        mode = "runs";
        runsRefresh++;
        toast(r.code === 0 ? "Run finished · saved to Runs and logs" : `Run failed with exit ${r.code} · see the log`);
      } else {
        runs[j.id] = r;
      }
    } catch (e) {
      runs[j.id] = { code: null, output: String(e), ms: 0, timedOut: false };
    }
  }

  async function added(line: number, test: boolean) {
    mode = "jobs";
    filter = "all";
    await load();
    select(`crontab -l:${line}`);
    toast("Job added · backup saved first");
    const j = jobs.find(x => x.id === sel);
    if (test && j) await runNow(j);
  }

  function view(job: Job, now: number): View {
    const d0 = dayStart(), d1 = d0 + DAY;
    const lastStart = job.starts.at(-1) ?? null;
    if (job.source === "timer") {
      const status: Status = job.result == null ? "idle" : job.result === "success" ? "ok" : "fail";
      const label = status === "idle" ? "No runs yet" : status === "ok" ? "Last run succeeded"
        : `Failed · ${job.result}${job.exitCode ? ` (exit ${job.exitCode})` : ""}`;
      const times = new Set(job.today);
      if (lastStart && lastStart >= d0) times.add(lastStart);
      if (job.next && job.next < d1) times.add(job.next);
      const ticks = [...times].sort((a, b) => a - b).map(t => ({
        t, kind: (lastStart && Math.abs(t - lastStart) < 6e4 ? "last" : t > now ? "future" : "past") as Tick["kind"],
      }));
      return { job, cron: null, error: null, status, label, next: job.next, ticks, strip: [], lastStart };
    }
    let cron: Cron;
    try { cron = parseCron(job.expr ?? ""); }
    catch (e) {
      return { job, cron: null, error: (e as Error).message, status: "bad", label: "Schedule not understood", next: null, ticks: [], strip: [], lastStart };
    }
    const todayRuns = runsBetween(cron, new Date(d0 - 6e4), new Date(d1));
    if (job.paused) {
      return { job, cron, error: null, status: "paused", label: "Paused", next: null,
        ticks: todayRuns.map(t => ({ t: +t, kind: "paused" })), strip: [], lastStart };
    }
    const started = new Set(job.starts.map(minute));
    const ran = (t: Date) => started.has(minute(+t));
    // ignore the last 90s so a run that is still being logged doesn't count as missed
    const past = runsBetween(cron, new Date(now - 7 * DAY), new Date(now - 9e4), 12000);
    const last = past.at(-1);
    const status: Status = cron.reboot ? (lastStart ? "ok" : "idle") : !last ? "idle" : ran(last) ? "ok" : "missed";
    const label = { ok: "Ran on schedule", missed: "Missed last run", idle: "No runs in the last 7 days" }[status as "ok"];
    const ticks = todayRuns.map(t => ({
      t: +t, kind: (+t > now - 9e4 ? "future" : ran(t) ? "ran" : "missed") as Tick["kind"],
    }));
    return { job, cron, error: null, status, label, next: +(nextRuns(cron, 1)[0] ?? 0) || null, ticks, strip: past.slice(-16).map(ran), lastStart };
  }

  const FILTERS: [string, string, (v: View) => boolean][] = [
    ["all", "All jobs", () => true],
    ["user", "My crontab", v => v.job.source === "user"],
    ["system", "System cron", v => v.job.source === "system"],
    ["timer", "systemd timers", v => v.job.source === "timer"],
    ["attention", "Needs attention", v => v.status === "missed" || v.status === "fail" || v.status === "bad"],
    ["paused", "Paused", v => v.job.paused],
  ];

  const views = $derived(jobs.map(j => view(j, now)));
  const visible = $derived.by(() => {
    const f = FILTERS.find(x => x[0] === filter)![2], needle = q.trim().toLowerCase();
    return views.filter(v => f(v) && (!needle || `${v.job.name} ${v.job.command} ${v.job.file}`.toLowerCase().includes(needle)));
  });
  const selected = $derived(views.find(v => v.job.id === sel) ?? null);
  const attention = $derived(views.filter(FILTERS[4][2]).length);
  const soonest = $derived(views.filter(v => v.next).sort((a, b) => a.next! - b.next!)[0]);

  // editor for the selected user job
  const check = $derived.by(() => {
    if (!draft) return null;
    let cron: Cron | null = null, err: string | null = null;
    try { cron = parseCron(draft.expr); } catch (e) { err = (e as Error).message; }
    const cmdErr = !draft.cmd.trim() ? "Enter the command to run." : /[\r\n]/.test(draft.cmd) ? "The command must be on one line." : null;
    const j = jobs.find(x => x.id === draft!.id);
    const dirtyExpr = !!j && draft.expr.trim() !== j.expr;
    const dirtyCmd = !!j && draft.cmd.trim() !== j.command;
    return { cron, err, cmdErr, dirtyExpr, dirtyCmd, dirty: dirtyExpr || dirtyCmd, percent: /(^|[^\\])%/.test(draft.cmd) };
  });

  function save() {
    const j = jobs.find(x => x.id === draft!.id)!;
    act("save", "save_job", { line: j.line, expected: j.raw, expr: draft!.expr, command: draft!.cmd }, "Saved · backup saved first")
      .then(ok => { if (ok) select(sel); }); // on failure keep the draft so nothing typed is lost
  }

  // backups
  async function openBackups() {
    mode = "backups";
    confirmRestore = false;
    bkSel = 0;
    backups = await invoke<Backup[]>("list_backups");
  }
  const currentText = $derived(jobs.filter(j => j.source === "user").map(j => j.raw).join("\n"));
  function diff(current: string, backup: string) {
    const A = current.split("\n"), B = backup.split("\n").filter(l => l !== "");
    const sa = new Set(A), sb = new Set(B);
    return [...B.filter(l => !sa.has(l)).map(l => ["add", l]), ...A.filter(l => l && !sb.has(l)).map(l => ["del", l])] as ["add" | "del", string][];
  }

  // timeline geometry
  const W = 1000, L = 190, ROW = 18, TOP = 4;
  const tx = (t: number) => L + (W - L - 8) * ((t - dayStart()) / DAY);

  $effect(() => {
    const path = selected?.job.logFile;
    logText = logError = null;
    if (path && mode === "jobs") invoke<string>("log_tail", { path }).then(t => (logText = t), e => (logError = String(e)));
  });

  $effect(() => {
    load();
    const tick = setInterval(() => (now = Date.now()), 30_000);
    const reload = setInterval(() => { if (!busy && mode !== "new") load(); }, 120_000);
    return () => { clearInterval(tick); clearInterval(reload); };
  });
</script>

{#snippet tabs(j: Job)}
  <div class="tabs" role="tablist">
    <button role="tab" aria-selected={mode === "jobs"} onclick={() => (mode = "jobs")}>Overview</button>
    <button role="tab" aria-selected={mode === "runs"} onclick={() => (mode = "runs")}>Runs and logs{#if j.tracking}<span class="tk">tracked</span>{/if}</button>
  </div>
{/snippet}

<div class="app">
  <header class="bar">
    <img src="/favicon.png" alt="" width="22" height="22" />
    <strong>CronDeck</strong>
    <span class="summary">
      {#if jobs.length}
        {jobs.length} jobs · {attention ? `${attention} need attention` : "all on schedule"}
        {#if soonest} · next: {soonest.job.name} {rel(soonest.next!, now)}{/if}
      {/if}
    </span>
    <input class="search" type="search" placeholder="Search jobs or commands" aria-label="Search jobs" bind:value={q} oninput={() => { if (mode !== "jobs") mode = "jobs"; }} />
    <button class="btn" onclick={load} disabled={loading}>{loading ? "Reading…" : "Refresh"}</button>
    <button class="btn primary" onclick={() => (mode = "new")} disabled={mode === "new"}>New job</button>
  </header>

  {#if loadError}<div class="banner">{loadError}</div>{/if}

  <div class="body">
    <nav class="side" aria-label="Job sources">
      {#each FILTERS as [key, label, f], i}
        {#if i === 1}<div class="grp">Sources</div>{/if}
        {#if i === 4}<div class="grp">Status</div>{/if}
        {@const n = views.filter(f).length}
        <button class="nav" aria-pressed={mode === "jobs" && filter === key} onclick={() => { mode = "jobs"; filter = key; }}>
          <span>{label}</span><span class="count" class:bad={key === "attention" && n > 0}>{n}</span>
        </button>
      {/each}
      <div class="grp">Safety</div>
      <button class="nav" aria-pressed={mode === "backups"} onclick={openBackups}><span>Backups</span></button>
    </nav>

    {#if mode === "new"}
      <div class="span2">
        <Builder exprs={jobs.filter(j => j.expr && !j.paused).map(j => j.expr!)} onclose={() => (mode = "jobs")} onadded={added} />
      </div>

    {:else if mode === "runs" && selected}
      {@const j = selected.job}
      <div class="span2 runsmode">
        <div class="runsbar">
          <div class="who"><span class="dot {selected.status}"></span><h2>{j.name}</h2><span class="muted small mono">{j.expr}</span></div>
          {@render tabs(j)}
          <button class="btn" disabled={runs[j.id] === "running" || j.paused} onclick={() => runNow(j)}>
            {#if runs[j.id] === "running"}<span class="spin"></span>Running…{:else}Run now{/if}</button>
        </div>
        {#if actionError}<div class="banner">{actionError}</div>{/if}
        <div class="runsbody">
          <RunsView job={j} {now} refresh={runsRefresh} busy={busy === "track"}
            ontrack={(notify, keep) => act("track", "track_job", { line: j.line, expected: j.raw, notify, keep }, "Job tracked · backup saved first").then(ok => { if (ok) runsRefresh++; })} />
        </div>
      </div>

    {:else if mode === "backups"}
      {@const b = backups[bkSel]}
      <div class="list bklist">
        {#each backups as x, i (x.name)}
          <button class="bkrow" aria-pressed={i === bkSel} onclick={() => { bkSel = i; confirmRestore = false; }}>
            <span class="t">{fmt(x.time)} <span class="muted plain">· {rel(x.time, now)}</span></span>
            <span class="muted small">{x.why}</span>
          </button>
        {:else}
          <div class="empty">No backups yet. One is saved automatically before every change you make.</div>
        {/each}
      </div>
      <aside class="detail">
        {#if b}
          {@const d = diff(currentText, b.text)}
          <div class="eyebrow">Restoring this backup would change</div>
          {#if d.length}
            <div class="diff">{#each d as [k, l]}<div class={k}>{k === "add" ? "+ " : "− "}{l}</div>{/each}</div>
            <p class="muted small"><span class="plus">+</span> lines the backup adds back · <span class="minus">−</span> lines it removes</p>
            {#if confirmRestore}
              <div class="confirm">
                <strong>Replace your crontab with this backup?</strong>
                <span class="muted small">Your current crontab is backed up first, so this can be undone.</span>
                <div class="actions">
                  <button class="btn danger solid" disabled={busy === "restore"}
                    onclick={() => act("restore", "restore_backup", { name: b.name }, "Backup restored · previous crontab saved first", () => (confirmRestore = false)).then(openBackups)}>
                    {#if busy === "restore"}<span class="spin"></span>{/if}Restore backup</button>
                  <button class="btn" onclick={() => (confirmRestore = false)}>Cancel</button>
                </div>
              </div>
            {:else}
              <div class="actions"><button class="btn primary" onclick={() => (confirmRestore = true)}>Restore…</button></div>
            {/if}
          {:else}
            <p class="muted">This backup matches your current crontab.</p>
          {/if}
          {#if actionError}<div class="err">{actionError}</div>{/if}
          <p class="note">Backups are plain text files in ~/.local/share/crondeck/backups/. The 50 newest are kept.</p>
        {/if}
      </aside>

    {:else}
    <main class="main">
      <section class="today">
        <div class="today-head">
          <h3>Today</h3>
          <span class="legend">
            <i class="lg ran"></i>ran <i class="lg missed"></i>missed <i class="lg fail"></i>failed <i class="lg future"></i>upcoming
          </span>
        </div>
        <div class="tl-scroll">
          <svg viewBox="0 0 {W} {TOP + visible.length * ROW + 20}" role="img" aria-label="Runs scheduled today per job">
            {#each [0, 3, 6, 9, 12, 15, 18, 21, 24] as h}
              <line x1={tx(dayStart() + h * 36e5)} x2={tx(dayStart() + h * 36e5)} y1={TOP} y2={TOP + visible.length * ROW} class="grid" />
              <text x={tx(dayStart() + h * 36e5)} y={TOP + visible.length * ROW + 14} class="axis">{pad(h)}:00</text>
            {/each}
            {#each visible as v, i (v.job.id)}
              {@const y = TOP + i * ROW + ROW / 2}
              {#if v.job.id === sel}<rect x="0" y={y - ROW / 2} width={W} height={ROW} class="selrow" />{/if}
              <text x="8" y={y + 4} class="rowlabel" class:on={v.job.id === sel}>{v.job.name.length > 26 ? v.job.name.slice(0, 25) + "…" : v.job.name}</text>
              {#each v.ticks as k}
                {@const kind = k.kind === "last" ? (v.status === "fail" ? "fail" : "ran") : k.kind}
                <line x1={tx(k.t)} x2={tx(k.t)} y1={y - (kind === "missed" || kind === "fail" ? 6 : 4)} y2={y + (kind === "missed" || kind === "fail" ? 6 : 4)} class="tick {kind}" />
              {/each}
            {/each}
            <line x1={tx(now)} x2={tx(now)} y1="0" y2={TOP + visible.length * ROW} class="now" />
          </svg>
        </div>
      </section>

      <div class="list" role="listbox" aria-label="Jobs">
        {#each visible as v (v.job.id)}
          <button class="row" class:paused={v.job.paused} role="option" aria-selected={v.job.id === sel} onclick={() => select(v.job.id)}>
            <span class="dot {v.status}" title={v.label}></span>
            <span class="cell"><div class="t">{v.job.name}</div><div class="c mono">{v.job.command}</div></span>
            <span class="cell sched"><div class="t plain">{v.job.expr ? (describe(v.job.expr) ?? "Custom schedule") : "systemd timer"}</div><div class="c mono">{v.job.expr ?? v.job.spec}</div></span>
            <span class="next" class:muted={v.job.paused}>{v.job.paused ? "Paused" : v.next ? rel(v.next, now) : "—"}</span>
            <span class="runs" title="Last 16 scheduled runs">
              {#each v.strip as ok}<i class:f={!ok}></i>{/each}
            </span>
          </button>
        {:else}
          <div class="empty">{loading ? "Reading crontabs and timers…" : q ? `No jobs match "${q}".` : "No jobs in this view."}</div>
        {/each}
      </div>
    </main>

    <aside class="detail" aria-live="polite">
      {#if draft && check && selected}
        {@const j = selected.job}
        {@const run = runs[j.id]}
        <div class="stack">
          <div class="spread"><span class="tag">My crontab</span><span class="pill {selected.status}">{selected.label}</span></div>
          <h2>{j.name}</h2>
          {@render tabs(j)}
        </div>

        <div class="field">
          <label for="fExpr">Schedule</label>
          <input id="fExpr" class="input" class:bad={check.err} class:changed={check.dirtyExpr} bind:value={draft.expr} spellcheck="false" autocomplete="off" />
          <div class="chips">
            {#each PRESETS as [label, expr]}<button class="chip" onclick={() => (draft!.expr = expr)}>{label}</button>{/each}
          </div>
          {#if check.err}
            <div class="err">{check.err}</div>
          {:else if check.cron}
            <div class="human">{describe(draft.expr) ?? "Custom schedule"}</div>
            {#if !check.cron.reboot}
              <ol class="nextlist">{#each nextRuns(check.cron, 5) as t}<li>{fmt(t)} <span class="muted">· {rel(t, now)}</span></li>{/each}</ol>
            {/if}
          {/if}
        </div>

        <div class="field">
          <label for="fCmd">Command</label>
          <textarea id="fCmd" class="input" class:bad={check.cmdErr} class:changed={check.dirtyCmd} bind:value={draft.cmd} spellcheck="false"></textarea>
          {#if check.cmdErr}<div class="err">{check.cmdErr}</div>{/if}
          {#if check.percent}<div class="warnline">Cron reads % as a new line. Write it as \% (for example date +\%F).</div>{/if}
        </div>

        {#if check.dirty}
          <div class="savebar">
            <span>Unsaved changes. A backup is saved before writing.</span>
            <button class="btn" onclick={() => select(j.id)}>Discard</button>
            <button class="btn primary" disabled={!!check.err || !!check.cmdErr || busy === "save"} onclick={save}>
              {#if busy === "save"}<span class="spin"></span>{/if}Save</button>
          </div>
        {/if}
        {#if actionError}<div class="err">{actionError}</div>{/if}

        <div class="actions">
          <button class="btn" disabled={run === "running"} onclick={() => runNow(j)}>{#if run === "running"}<span class="spin"></span>Running…{:else}Run now{/if}</button>
          <button class="btn" disabled={busy === "pause"}
            onclick={() => act("pause", "set_paused", { line: j.line, expected: j.raw, paused: !j.paused }, j.paused ? `${j.name} resumed` : `${j.name} paused. Cron will skip it.`)}>
            {#if busy === "pause"}<span class="spin"></span>{/if}{j.paused ? "Resume" : "Pause"}</button>
          <button class="btn danger" onclick={() => (confirmDelete = true)}>Delete…</button>
        </div>

        {#if confirmDelete}
          <div class="confirm">
            <strong>Delete {j.name}?</strong>
            <span class="muted small">The line is removed from your crontab. A backup is saved first, so you can restore it from Backups.</span>
            <div class="actions">
              <button class="btn danger solid" disabled={busy === "delete"}
                onclick={() => act("delete", "delete_job", { line: j.line, expected: j.raw }, "Job deleted · restore it from Backups if needed", () => (sel = null))}>
                {#if busy === "delete"}<span class="spin"></span>{/if}Delete job</button>
              <button class="btn" onclick={() => (confirmDelete = false)}>Keep it</button>
            </div>
          </div>
        {/if}

        {#if run && run !== "running"}
          <div class="out">
            <div class="h">
              <span>{#if run.timedOut}<span class="code-bad">Stopped after 10 minutes</span>{:else}Exit <span class={run.code === 0 ? "code-ok" : "code-bad"}>{run.code ?? "?"}</span>{/if} · {(run.ms / 1000).toFixed(1)}s</span>
              <button class="btn sm" onclick={() => delete runs[j.id]}>Close</button>
            </div>
            <pre>{run.output || (j.logFile ? `No output here. This command writes its output to ${j.logFile}.` : "No output.")}</pre>
            <div class="h foot"><span class="muted">Run from your desktop session. Cron uses a shorter PATH, so a pass here can still fail on schedule.</span></div>
          </div>
        {/if}

        <dl class="kv">
          <dt>Last start</dt><dd>{selected.lastStart ? `${fmt(selected.lastStart)} · ${rel(selected.lastStart, now)}` : "None found"}</dd>
          <dt>Starts (7 days)</dt><dd>{j.starts.length}</dd>
          <dt>Run logs</dt><dd>{j.tracking ? `Every run, kept ${j.tracking.keep} days${j.tracking.notify ? " · notifies on failure" : ""}` : "Not tracked"}</dd>
          {#if j.logFile}<dt>Log file</dt><dd class="mono">{j.logFile}</dd>{/if}
          <dt>Crontab line</dt><dd>{j.line}</dd>
        </dl>
        {#if j.logFile && !j.tracking}
          <div class="stack">
            <div class="eyebrow">Log output · last 40 lines</div>
            {#if logError}<div class="note">Can't read the log file: {logError}</div>
            {:else if logText === ""}<div class="note">The log file is empty.</div>
            {:else if logText}<pre class="cmd log">{logText}</pre>{/if}
          </div>
        {/if}
        <p class="note">Saving writes your crontab with <code>crontab -</code>. Only this line changes, and a backup is saved first.</p>
      {:else if selected}
        {@const j = selected.job}
        <div class="stack">
          <div class="spread"><span class="tag">{SRC_LABEL[j.source]}</span><span class="pill {selected.status}">{selected.label}</span></div>
          <h2>{j.name}</h2>
          <pre class="cmd">{j.command}</pre>
        </div>

        <div class="stack">
          <div class="eyebrow">Schedule</div>
          <code class="expr">{j.expr ?? j.spec}</code>
          {#if selected.error}
            <div class="err">{selected.error}</div>
          {:else if selected.cron}
            <div class="human">{describe(j.expr!) ?? "Custom schedule"}</div>
            {#if !selected.cron.reboot}
              <ol class="nextlist">
                {#each nextRuns(selected.cron, 5) as t}<li>{fmt(t)} <span class="muted">· {rel(t, now)}</span></li>{/each}
              </ol>
            {/if}
          {:else if j.next}
            <div class="human">Next run {fmt(j.next)} <span class="muted">· {rel(j.next, now)}</span></div>
          {/if}
        </div>

        <dl class="kv">
          <dt>Runs as</dt><dd>{j.user}</dd>
          <dt>Defined in</dt><dd class="mono">{j.file || "—"}</dd>
          <dt>Last start</dt><dd>{selected.lastStart ? `${fmt(selected.lastStart)} · ${rel(selected.lastStart, now)}` : "None found"}</dd>
          {#if j.source !== "timer"}<dt>Starts (7 days)</dt><dd>{j.starts.length}</dd>{/if}
          {#if j.logFile}<dt>Log file</dt><dd class="mono">{j.logFile}</dd>{/if}
        </dl>

        {#if j.logFile}
          <div class="stack">
            <div class="eyebrow">Log output · last 40 lines</div>
            {#if logError}<div class="note">Can't read the log file: {logError}</div>
            {:else if logText === ""}<div class="note">The log file is empty.</div>
            {:else if logText}<pre class="cmd log">{logText}</pre>{/if}
          </div>
        {/if}

        <p class="note">{j.source === "timer" ? "systemd timers are read-only." : "System cron files are owned by root."} Editing them needs your password and comes in Phase 3.</p>
      {:else}
        <p class="muted">Select a job to see its schedule and recent runs.</p>
      {/if}
    </aside>
    {/if}
  </div>
</div>

{#if toastMsg}<div class="toast" role="status">{toastMsg}</div>{/if}

<style>
  .app { height:100%; display:flex; flex-direction:column; background:var(--surface) }
  .bar { display:flex; align-items:center; gap:10px; padding:10px 14px; border-bottom:1px solid var(--line); background:var(--surface-2) }
  .summary { color:var(--muted); font-size:13px; flex:1; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis }
  .search { background:var(--surface); border:1px solid var(--line); border-radius:7px; padding:5px 10px; width:230px }
  .banner { padding:8px 14px; background:color-mix(in srgb, var(--fail) 14%, transparent); color:var(--fail); font-size:13px }

  .body { flex:1; min-height:0; display:grid; grid-template-columns:200px minmax(0,1fr) 400px }
  .span2 { grid-column:2 / 4; min-width:0; min-height:0 }
  .side { border-right:1px solid var(--line); padding:12px 8px; display:flex; flex-direction:column; gap:2px; background:var(--surface-2); overflow:auto }
  .grp { margin:14px 10px 4px; font-size:11px; text-transform:uppercase; letter-spacing:0.09em; color:var(--muted); font-weight:600 }
  .nav { display:flex; justify-content:space-between; gap:8px; width:100%; text-align:left; border:0; background:none; padding:7px 10px; border-radius:7px }
  .nav:hover { background:var(--line) }
  .nav[aria-pressed="true"] { background:var(--accent-soft); color:var(--accent); font-weight:600 }
  .count { font-size:12px; color:var(--muted); font-variant-numeric:tabular-nums }
  .count.bad { color:var(--warn); font-weight:600 }

  .main { display:flex; flex-direction:column; min-width:0; min-height:0 }
  .today { padding:12px 16px 8px; border-bottom:1px solid var(--line) }
  .today-head { display:flex; justify-content:space-between; align-items:baseline; gap:12px; margin-bottom:6px }
  .legend { font-size:12px; color:var(--muted); display:flex; align-items:center; gap:4px 6px; flex-wrap:wrap }
  .lg { display:inline-block; width:3px; height:11px; border-radius:1px; margin-left:6px }
  .lg.ran { background:var(--ok) } .lg.missed { background:var(--warn) } .lg.fail { background:var(--fail) } .lg.future { background:var(--idle); opacity:.5 }
  .tl-scroll { max-height:230px; overflow:auto }
  svg { width:100%; height:auto; display:block }
  .grid { stroke:var(--line) }
  .axis { font-size:11px; fill:var(--muted); text-anchor:middle; font-family:var(--font-mono) }
  .rowlabel { font-size:11.5px; fill:var(--muted) } .rowlabel.on { fill:var(--fg); font-weight:600 }
  .selrow { fill:var(--accent-soft) }
  .tick { stroke-width:1.5 }
  .tick.ran { stroke:var(--ok) } .tick.past { stroke:var(--idle) } .tick.future { stroke:var(--idle); opacity:.45 }
  .tick.paused { stroke:var(--idle); opacity:.25; stroke-dasharray:2 2 }
  .tick.missed { stroke:var(--warn); stroke-width:2.5 } .tick.fail { stroke:var(--fail); stroke-width:2.5 }
  .now { stroke:var(--accent); stroke-width:2 }

  .list { overflow:auto; flex:1; min-width:0 }
  .row { display:grid; grid-template-columns:12px minmax(0,1.5fr) minmax(0,1.1fr) 96px 90px; gap:14px; align-items:center;
    width:100%; text-align:left; border:0; border-bottom:1px solid var(--line); background:none; padding:10px 16px }
  .row:hover { background:var(--surface-2) }
  .row[aria-selected="true"] { background:var(--accent-soft) }
  .row.paused .cell { opacity:.55 }
  .cell { min-width:0 }
  .t { font-weight:500; white-space:nowrap; overflow:hidden; text-overflow:ellipsis } .plain { font-weight:400 }
  .c { color:var(--muted); white-space:nowrap; overflow:hidden; text-overflow:ellipsis }
  .next { font-variant-numeric:tabular-nums; font-size:13px }
  .runs { display:flex; gap:2px; height:16px; align-items:stretch }
  .runs i { width:4px; border-radius:1px; background:var(--ok); opacity:.7 }
  .runs i.f { background:var(--warn); opacity:1 }

  .detail { border-left:1px solid var(--line); padding:18px; display:flex; flex-direction:column; gap:16px; min-width:0; overflow:auto }
  .stack, .field { display:flex; flex-direction:column; gap:8px }
  .field label { font-size:11px; text-transform:uppercase; letter-spacing:0.09em; color:var(--muted); font-weight:600 }
  .spread { display:flex; justify-content:space-between; align-items:center; gap:8px }
  .tabs { display:flex; gap:2px; border-bottom:1px solid var(--line) }
  .tabs button { border:0; background:none; padding:6px 12px; font-weight:500; color:var(--muted); border-bottom:2px solid transparent; margin-bottom:-1px; display:flex; gap:6px; align-items:center }
  .tabs button[aria-selected="true"] { color:var(--fg); border-bottom-color:var(--accent); font-weight:600 }
  .tk { font-size:10.5px; font-weight:600; color:var(--ok); background:color-mix(in srgb, var(--ok) 14%, transparent); padding:0 6px; border-radius:99px }
  .savebar { display:flex; gap:8px; align-items:center; padding:10px 12px; border-radius:10px; background:var(--accent-soft) }
  .savebar span { flex:1; font-size:13px }
  .actions { display:flex; gap:8px; flex-wrap:wrap }
  .confirm { border:1px solid var(--fail); border-radius:10px; padding:12px; display:flex; flex-direction:column; gap:10px; background:color-mix(in srgb, var(--fail) 6%, transparent) }
  .out { border:1px solid var(--line); border-radius:10px; overflow:hidden }
  .out .h { display:flex; justify-content:space-between; align-items:center; gap:8px; padding:8px 12px; background:var(--surface-2); font-size:12.5px; font-variant-numeric:tabular-nums }
  .out .foot { background:none; border-top:1px solid var(--line) }
  .out pre { margin:0; padding:10px 12px; font-family:var(--font-mono); font-size:12px; max-height:200px; overflow:auto; white-space:pre-wrap; overflow-wrap:anywhere }
  .code-ok { color:var(--ok); font-weight:600 } .code-bad { color:var(--fail); font-weight:600 }
  .cmd { font-family:var(--font-mono); font-size:12.5px; background:var(--surface-2); border:1px solid var(--line); border-radius:8px; padding:10px; margin:0; overflow-x:auto; white-space:pre-wrap; overflow-wrap:anywhere }
  .cmd.log { max-height:260px; overflow:auto; white-space:pre; overflow-wrap:normal }
  .expr { font-size:15px; padding:8px 10px; border-radius:8px; border:1px solid var(--line); background:var(--surface-2) }
  .human { font-weight:500 }
  .nextlist { margin:0; padding:0; list-style:none; display:flex; flex-direction:column; gap:3px; font-variant-numeric:tabular-nums; font-size:13px }

  .runsmode { display:flex; flex-direction:column }
  .runsbar { display:flex; align-items:center; gap:16px; padding:10px 18px 0; border-bottom:1px solid var(--line); flex-wrap:wrap }
  .runsbar .who { display:flex; align-items:center; gap:10px; padding-bottom:8px; min-width:0 }
  .runsbar .tabs { border-bottom:0; flex:1 }
  .runsbar .btn { margin-bottom:8px }
  .runsbody { flex:1; min-height:0 }

  .bklist { border-right:0 }
  .bkrow { display:flex; flex-direction:column; gap:2px; width:100%; text-align:left; border:0; border-bottom:1px solid var(--line); background:none; padding:11px 16px }
  .bkrow:hover { background:var(--surface-2) } .bkrow[aria-pressed="true"] { background:var(--accent-soft) }
  .diff { font-family:var(--font-mono); font-size:12px; border:1px solid var(--line); border-radius:8px; overflow:auto; max-height:360px }
  .diff div { padding:1px 10px; white-space:pre }
  .diff .add { background:color-mix(in srgb, var(--ok) 14%, transparent) } .diff .del { background:color-mix(in srgb, var(--fail) 14%, transparent) }
  .plus { color:var(--ok) } .minus { color:var(--fail) }

  .toast { position:fixed; bottom:20px; left:50%; transform:translateX(-50%); background:var(--fg); color:var(--bg); padding:9px 16px; border-radius:8px; font-size:13px; z-index:5 }

  @media (max-width:1180px) { .body { grid-template-columns:180px minmax(0,1fr) 340px } .row { grid-template-columns:12px minmax(0,1fr) minmax(0,1fr) 84px } .runs { display:none } }
</style>
