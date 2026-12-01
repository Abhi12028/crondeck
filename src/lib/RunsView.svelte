<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import LogViewer from "$lib/LogViewer.svelte";
  import { classify, errorRow } from "$lib/logs";
  import { fmt, rel } from "$lib/cron";
  import { shq, slugify, type Job, type RunInfo } from "$lib/types";

  let { job, now, refresh = 0, busy = false, ontrack }: {
    job: Job; now: number;
    refresh?: number; // bump to reload runs (after Run now)
    busy?: boolean;
    ontrack: (notify: boolean, keep: number) => void;
  } = $props();

  let runs = $state<RunInfo[]>([]);
  let errors = $state<Record<number, string>>({}); // run start -> its error line
  let sel = $state<number | null>(null); // run start
  let logText = $state<string | null>(null);
  let logError = $state<string | null>(null);
  let loadingLog = $state(false);
  let notify = $state(true);
  let keep = $state(30);

  const slug = $derived(job.tracking?.slug ?? null);
  const done = $derived(runs.filter(r => r.end != null));
  const failed = $derived(done.filter(r => r.code !== 0));
  const avg = $derived(done.length ? done.reduce((s, r) => s + (r.end! - r.start), 0) / done.length / 1000 : 0);
  const recent = $derived(runs.slice(0, 30));
  const maxMs = $derived(Math.max(1, ...recent.map(r => (r.end ?? now) - r.start)));
  const selRun = $derived(runs.find(r => r.start === sel) ?? null);
  const sameErr = $derived(selRun && errors[selRun.start] ? recent.filter(r => errors[r.start] === errors[selRun.start]).length : 0);

  // load the run list (tracked) or the shared log file (untracked)
  $effect(() => {
    refresh;
    const s = slug, file = job.logFile;
    runs = []; errors = {}; logText = logError = null;
    if (s) {
      invoke<RunInfo[]>("list_runs", { slug: s }).then(async list => {
        runs = list;
        sel = list[0]?.start ?? null;
        // error lines for the failed runs, so the list can show them
        for (const r of list.filter(r => r.end != null && r.code !== 0).slice(0, 30)) {
          const text = await invoke<string>("read_run", { slug: s, start: r.start }).catch(() => "");
          const e = errorRow(classify(text));
          if (e) errors[r.start] = e.tx;
        }
      }, e => (logError = String(e)));
    } else if (file) {
      loadingLog = true;
      invoke<string>("read_log", { path: file }).then(t => (logText = t), e => (logError = String(e))).finally(() => (loadingLog = false));
    }
  });

  // load the selected run's log
  $effect(() => {
    if (!slug || sel == null) return;
    loadingLog = true;
    invoke<string>("read_run", { slug, start: sel }).then(t => (logText = t), e => (logError = String(e))).finally(() => (loadingLog = false));
  });

  const secs = (r: RunInfo) => (((r.end ?? now) - r.start) / 1000).toFixed(1);
  const preview = $derived(`${job.expr} $HOME/.local/bin/crondeck-run ${slugify(job.name)}${notify ? " --notify" : ""} --keep ${keep}${job.logFile ? ` --log ${shq(job.logFile)}` : ""} -- '${job.command.replace(/'/g, `'\\''`)}'`);
</script>

{#if slug}
  <div class="runs">
    <div class="side">
      <div class="head">
        <div class="stats">
          <div><b>{done.length - failed.length}/{done.length}</b><span>succeeded</span></div>
          <div><b>{avg.toFixed(1)}s</b><span>average</span></div>
          <div><b class:bad={failed.length}>{failed.length ? rel(failed[0].start, now).replace(" ago", "") : "None"}</b><span>{failed.length ? "since a failure" : "failures"}</span></div>
        </div>
        {#if recent.length}
          <div class="strip" aria-label="Last {recent.length} runs, height is duration">
            {#each [...recent].reverse() as r (r.start)}
              <button class:f={r.end != null && r.code !== 0} class:running={r.end == null} style="height:{Math.max(18, ((r.end ?? now) - r.start) / maxMs * 100)}%"
                aria-pressed={r.start === sel} title="{fmt(r.start)} · {r.end == null ? 'running' : r.code === 0 ? 'OK' : `exit ${r.code}`} · {secs(r)}s"
                onclick={() => (sel = r.start)}></button>
            {/each}
          </div>
        {/if}
      </div>
      <div class="list">
        {#each runs as r (r.start)}
          <button class="run" aria-pressed={r.start === sel} onclick={() => (sel = r.start)}>
            <span class="d" class:f={r.end != null && r.code !== 0} class:running={r.end == null}></span>
            <span class="w">{fmt(r.start)}</span>
            <span class="m">{r.end == null ? "Running…" : `${r.code ? `exit ${r.code} · ` : ""}${secs(r)}s`}</span>
            {#if errors[r.start]}<span></span><span class="e">{errors[r.start]}</span>{/if}
          </button>
        {:else}
          <div class="empty small">No runs recorded yet. The first one appears after the next scheduled run, or use Run now.</div>
        {/each}
      </div>
    </div>
    <div class="main">
      {#if selRun}
        <div class="title">
          <h2>{fmt(selRun.start)}</h2>
          {#if selRun.end == null}<span class="pill idle">Running · {secs(selRun)}s</span>
          {:else if selRun.code === 0}<span class="pill ok">Succeeded · {secs(selRun)}s</span>
          {:else}<span class="pill fail">Failed · exit {selRun.code} · {secs(selRun)}s</span>{/if}
        </div>
        <LogViewer text={logText} loading={loadingLog} error={logError} failed={selRun.end != null && selRun.code !== 0}
          context={sameErr > 1 ? `Same error in ${sameErr} of the last ${recent.length} runs` : sameErr === 1 ? "First time this error appeared recently" : ""}
          footer="~/.local/share/crondeck/runs/{slug}/{selRun.start}.log" />
      {:else}
        <div class="empty">Select a run to read its log.</div>
      {/if}
    </div>
  </div>
{:else}
  <div class="untracked">
    <div class="track">
      <h3>See each run separately</h3>
      <p class="muted small">
        {job.logFile ? "This job appends every run to one file, so runs blur together and exit codes are lost." : "This job doesn't save its output anywhere, so there is nothing to show yet."}
        Tracking runs it through CronDeck's helper, which keeps each run's output, exit code and duration{job.logFile ? ", and still writes to the job's own log file" : ""}.
      </p>
      <div class="diffline"><div class="del">− {job.raw}</div><div class="add">+ {preview}</div></div>
      <div class="opts">
        <label><input type="checkbox" bind:checked={notify} /> Notify me when a run fails</label>
        <label>Keep logs for
          <select bind:value={keep}>{#each [7, 30, 90] as d}<option value={d}>{d} days</option>{/each}</select>
        </label>
        <button class="btn primary" disabled={busy} onclick={() => ontrack(notify, keep)}>{#if busy}<span class="spin"></span>{/if}Track this job</button>
      </div>
      <p class="muted small">Your crontab is backed up first, as with every change.</p>
    </div>
    {#if job.logFile}
      <LogViewer text={logText} loading={loadingLog} error={logError} footer={job.logFile} />
    {/if}
  </div>
{/if}

<style>
  .runs { display:grid; grid-template-columns:300px minmax(0,1fr); height:100%; min-height:0 }
  .side { border-right:1px solid var(--line); display:flex; flex-direction:column; min-height:0 }
  .head { padding:12px; border-bottom:1px solid var(--line); background:var(--surface-2); display:flex; flex-direction:column; gap:12px }
  .stats { display:grid; grid-template-columns:repeat(3, minmax(0,1fr)); gap:8px }
  .stats b { display:block; font-size:17px; font-variant-numeric:tabular-nums; letter-spacing:-0.01em }
  .stats b.bad { color:var(--fail) }
  .stats span { font-size:11.5px; color:var(--muted) }
  .strip { display:flex; align-items:flex-end; gap:2px; height:38px }
  .strip button { flex:1; min-width:3px; border:0; padding:0; border-radius:2px 2px 0 0; background:var(--ok); opacity:.55 }
  .strip button.f { background:var(--fail); opacity:.9 } .strip button.running { background:var(--idle) }
  .strip button[aria-pressed="true"] { opacity:1; outline:2px solid var(--fg); outline-offset:1px }
  .list { overflow:auto; flex:1 }
  .run { display:grid; grid-template-columns:10px 1fr auto; gap:3px 10px; align-items:center; width:100%; text-align:left; border:0; border-bottom:1px solid var(--line); background:none; padding:9px 12px }
  .run:hover { background:var(--surface-2) } .run[aria-pressed="true"] { background:var(--accent-soft) }
  .d { width:8px; height:8px; border-radius:50%; background:var(--ok) } .d.f { background:var(--fail) } .d.running { background:var(--idle) }
  .w { font-size:13px; font-weight:500; font-variant-numeric:tabular-nums }
  .m { font-size:12px; color:var(--muted); font-variant-numeric:tabular-nums }
  .e { font-size:12px; color:var(--fail); white-space:nowrap; overflow:hidden; text-overflow:ellipsis; font-family:var(--font-mono) }
  .main { padding:16px 18px; display:flex; flex-direction:column; gap:12px; min-width:0; min-height:0 }
  .title { display:flex; justify-content:space-between; align-items:center; gap:10px; flex-wrap:wrap }
  .untracked { padding:16px 18px; display:flex; flex-direction:column; gap:16px; height:100%; min-height:0 }
  .track { border:1px dashed var(--line); border-radius:10px; padding:14px; display:flex; flex-direction:column; gap:10px }
  .diffline { font-family:var(--font-mono); font-size:12px; border-radius:8px; overflow-x:auto; border:1px solid var(--line) }
  .diffline div { padding:4px 10px; white-space:pre }
  .diffline .del { background:var(--err-row) } .diffline .add { background:color-mix(in srgb, var(--ok) 13%, transparent) }
  .opts { display:flex; gap:16px; align-items:center; flex-wrap:wrap; font-size:13px }
  .opts label { display:flex; gap:6px; align-items:center }
  .opts input { accent-color:var(--accent) }
  .opts select { padding:3px 6px; border-radius:6px; border:1px solid var(--line); background:var(--surface) }
</style>
