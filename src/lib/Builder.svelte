<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { open } from "@tauri-apps/plugin-dialog";
  import { parseCron, runsBetween, nextRuns, fmt, rel, pad, DOW_LABEL, type Cron } from "$lib/cron";
  import { shq, cronEscape, slugify } from "$lib/types";

  let { exprs, onclose, onadded }: {
    exprs: string[]; // schedules of existing jobs, for the busy-minute hint
    onclose: () => void;
    onadded: (line: number, test: boolean) => void;
  } = $props();

  type Tpl = "script" | "backup" | "clean" | "url" | "custom";
  const TPL: { id: Tpl; name: string; d: string; icon: string }[] = [
    { id: "script", name: "Run a script", d: "A .sh or .py file you already have", icon: "M4 17l5-5-5-5M12 19h8" },
    { id: "backup", name: "Back up a folder", d: "Copy a folder somewhere safe", icon: "M3 7h6l2 2h10v10H3zM12 17v-5m0 0l-2.5 2.5M12 12l2.5 2.5" },
    { id: "clean", name: "Clean up old files", d: "Delete files older than N days", icon: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6" },
    { id: "url", name: "Check a website", d: "Call a URL, fail if it is down", icon: "M3 12h18M12 3c2.5 2.6 3.7 5.6 3.7 9s-1.2 6.4-3.7 9c-2.5-2.6-3.7-5.6-3.7-9S9.5 5.6 12 3zM21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0" },
    { id: "custom", name: "Custom command", d: "Type any shell command", icon: "M8 9l-4 3 4 3M16 9l4 3-4 3M13.5 6l-3 12" },
  ];
  const FREQ = [["minutes", "Every few minutes"], ["hourly", "Hourly"], ["daily", "Daily"], ["weekly", "Weekly"], ["monthly", "Monthly"], ["advanced", "Advanced"]] as const;
  const TIMES: [string, string][] = [["06:00", "Early morning"], ["09:00", "Start of day"], ["13:00", "After lunch"], ["18:00", "End of day"], ["23:30", "Late night"], ["00:00", "Midnight"]];
  const DAYNAME = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

  let step = $state(0);
  let tpl = $state<Tpl>("script");
  let f = $state({
    script: "", cwd: "", src: "", dest: "", mirror: true, folder: "~/Downloads", pattern: "", days: 30,
    url: "https://", custom: "", name: "",
  });
  let freq = $state<(typeof FREQ)[number][0]>("daily");
  let every = $state(15), minute = $state(0), h = $state(9), m = $state(0);
  let days7 = $state<number[]>([1, 2, 3, 4, 5]), dom = $state<number[]>([1]);
  let raw = $state("0 9 * * *");
  let track = $state(true), keep = $state(30), notify = $state(true), test = $state(true);
  let saving = $state(false), saveError = $state<string | null>(null);
  let cleanup = $state<{ files: number; bytes: number } | string | null>(null);

  const command = $derived.by(() => {
    switch (tpl) {
      case "script": return f.script.trim() ? (f.cwd.trim() ? `cd ${shq(f.cwd.trim())} && ` : "") + shq(f.script.trim()) : "";
      case "backup": return f.src.trim() && f.dest.trim() ? `rsync -a${f.mirror ? " --delete" : ""} ${shq(f.src.trim().replace(/\/?$/, "/"))} ${shq(f.dest.trim().replace(/\/?$/, "/"))}` : "";
      case "clean": return f.folder.trim() ? `find ${shq(f.folder.trim())} -type f${f.pattern.trim() ? ` -name ${shq(f.pattern.trim())}` : ""} -mtime +${f.days} -delete` : "";
      case "url": return `curl -fsS --max-time 30 ${shq(f.url.trim())}`;
      default: return f.custom.trim();
    }
  });
  const base = (p: string) => p.trim().replace(/\/+$/, "").split("/").pop() || "";
  const defaultName = $derived.by(() => {
    switch (tpl) {
      case "script": return base(f.script).replace(/\.(sh|py|pl|rb|js)$/, "").replace(/[-_]+/g, " ") || "Run script";
      case "backup": return `Back up ${base(f.src) || "folder"}`;
      case "clean": return `Clean up ${base(f.folder) || "folder"}`;
      case "url": try { return `Check ${new URL(f.url.trim()).hostname}`; } catch { return "Check website"; }
      default: return "Custom job";
    }
  });
  const name = $derived(f.name.trim() || defaultName);
  const sorted = (a: number[]) => [...a].sort((x, y) => x - y);
  const expr = $derived.by(() => {
    switch (freq) {
      case "minutes": return `*/${every} * * * *`;
      case "hourly": return `${minute} * * * *`;
      case "daily": return `${m} ${h} * * *`;
      case "weekly": return `${m} ${h} * * ${sorted(days7).join(",")}`;
      case "monthly": return `${m} ${h} ${sorted(dom).join(",")} * *`;
      default: return raw.trim();
    }
  });
  const taskError = $derived.by(() => {
    if (tpl === "script" && !f.script.trim()) return "Choose the script to run.";
    if (tpl === "backup" && (!f.src.trim() || !f.dest.trim())) return "Choose the folder to back up and where to copy it.";
    if (tpl === "backup" && f.src.trim().replace(/\/+$/, "") === f.dest.trim().replace(/\/+$/, "")) return "The copy must go to a different folder.";
    if (tpl === "clean" && !f.folder.trim()) return "Choose the folder to clean up.";
    if (tpl === "url" && !/^https?:\/\/[^\s/]+\.\S*/.test(f.url.trim())) return "Enter a full web address, for example https://example.com/health";
    if (tpl === "custom" && !f.custom.trim()) return "Type the command to run.";
    if (/[\r\n]/.test(command)) return "The command must be on one line.";
    return null;
  });
  const sched = $derived.by((): { cron: Cron | null; error: string | null } => {
    if (freq === "weekly" && !days7.length) return { cron: null, error: "Pick at least one day." };
    if (freq === "monthly" && !dom.length) return { cron: null, error: "Pick at least one date." };
    try { return { cron: parseCron(expr), error: null }; } catch (e) { return { cron: null, error: (e as Error).message }; }
  });
  const ord = (n: number) => n + (n % 10 === 1 && n !== 11 ? "st" : n % 10 === 2 && n !== 12 ? "nd" : n % 10 === 3 && n !== 13 ? "rd" : "th");
  /** Segments of the plain-English schedule; `em` parts are highlighted. */
  const when = $derived.by((): { t: string; em?: boolean }[] => {
    const at = { t: `${pad(h)}:${pad(m)}`, em: true };
    const list = (xs: string[]) => xs.length > 1 ? `${xs.slice(0, -1).join(", ")} and ${xs.at(-1)}` : xs[0];
    switch (freq) {
      case "minutes": return [{ t: "every " }, { t: `${every} minutes`, em: true }];
      case "hourly": return [{ t: "every hour at " }, { t: `:${pad(minute)}`, em: true }];
      case "daily": return [{ t: "every day at " }, at];
      case "weekly": {
        const k = sorted(days7).join();
        const d = k === "1,2,3,4,5" ? "weekday" : k === "0,6" ? "weekend day" : k === "0,1,2,3,4,5,6" ? "day" : list(sorted(days7).map(x => DAYNAME[x]));
        return [{ t: "every " }, { t: d, em: true }, { t: " at " }, at];
      }
      case "monthly": return [{ t: "on the " }, { t: list(sorted(dom).map(ord)), em: true }, { t: " of each month at " }, at];
      default: return [{ t: "on the schedule " }, { t: raw.trim(), em: true }];
    }
  });
  const nextRun = $derived(sched.cron ? nextRuns(sched.cron, 1)[0] : null);
  const busyAt = $derived(exprs.reduce((n, e) => { try { const c = parseCron(e); return n + (!c.reboot && c.hour.has(h) && c.min.has(m) ? 1 : 0); } catch { return n; } }, 0));
  const finalCommand = $derived(cronEscape(command));
  const cronPreview = $derived.by(() => {
    const run = track ? `$HOME/.local/bin/crondeck-run ${slugify(name)}${notify ? " --notify" : ""} --keep ${keep} -- '${finalCommand.replace(/'/g, `'\\''`)}'` : finalCommand;
    return `# crondeck: name="${name.replace(/"/g, "")}"\n${expr} ${run}`;
  });

  // 7-day grid: runs per (day, hour)
  const week = $derived.by(() => {
    if (!sched.cron) return null;
    const d0 = new Date(); d0.setHours(0, 0, 0, 0);
    const all = runsBetween(sched.cron, new Date(+d0 - 6e4), new Date(+d0 + 7 * 864e5), 20000);
    const cnt: Record<string, number> = {};
    for (const t of all) { const k = `${Math.floor((+t - +d0) / 864e5)}-${t.getHours()}`; cnt[k] = (cnt[k] ?? 0) + 1; }
    return { d0: +d0, cnt, total: all.length };
  });

  // live preview of what a clean-up job would delete
  $effect(() => {
    if (tpl !== "clean" || !f.folder.trim()) { cleanup = null; return; }
    const args = { folder: f.folder, pattern: f.pattern, days: f.days };
    const t = setTimeout(() => invoke<{ files: number; bytes: number }>("preview_cleanup", args).then(r => (cleanup = r), e => (cleanup = String(e))), 300);
    return () => clearTimeout(t);
  });
  const size = (b: number) => b > 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b > 1e6 ? `${(b / 1e6).toFixed(0)} MB` : `${Math.ceil(b / 1e3)} KB`;

  async function browse(key: "script" | "cwd" | "src" | "dest" | "folder", directory: boolean) {
    const p = await open({ directory, multiple: false, title: directory ? "Choose a folder" : "Choose a script" });
    if (typeof p === "string") f[key] = p;
  }

  const canNext = $derived(step === 0 ? !taskError : step === 1 ? !sched.error : true);
  function go(to: number) {
    if (to > step && ((step === 0 && taskError) || (to > 1 && (taskError || sched.error)))) return;
    step = to;
  }

  async function add() {
    saving = true;
    saveError = null;
    try {
      const line = await invoke<number>("add_job", { expr, command: finalCommand, name, track, keep, notify: track && notify });
      onadded(line, test);
    } catch (e) {
      saveError = String(e);
    } finally {
      saving = false;
    }
  }
  const STEPS = $derived([
    ["What to run", TPL.find(t => t.id === tpl)!.name],
    ["When", sched.error ? "Not set" : when.map(s => s.t).join("")],
    ["Name and output", track ? `Logs kept ${keep} days` : "No logs"],
    ["Review", ""],
  ]);
</script>

{#snippet whenText()}{#each when as s}{#if s.em}<em>{s.t}</em>{:else}{s.t}{/if}{/each}{/snippet}

<div class="builder">
  <nav class="steps" aria-label="Steps">
    {#each STEPS as [l, s], i}
      <button class="step" class:done={i < step} aria-current={i === step ? "step" : undefined} onclick={() => go(i)}>
        <span class="n">{i < step ? "✓" : i + 1}</span><span class="lbl"><span class="l">{l}</span><span class="s">{s}</span></span>
      </button>
    {/each}
    <button class="btn cancel" onclick={onclose}>Cancel</button>
  </nav>

  <div class="stage">
    {#if step === 0}
      <h2>What should this job do?</h2>
      <div class="tpls" role="group" aria-label="Task type">
        {#each TPL as t}
          <button class="tpl" aria-pressed={tpl === t.id} onclick={() => (tpl = t.id)}>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={t.icon} /></svg>
            <b>{t.name}</b><span>{t.d}</span>
          </button>
        {/each}
      </div>
      {#if tpl === "script"}
        <div class="field"><label for="b_script">Script</label>
          <div class="pathrow"><input id="b_script" class="input" bind:value={f.script} placeholder="~/scripts/backup.sh" /><button class="btn" onclick={() => browse("script", false)}>Browse…</button></div></div>
        <div class="field"><label for="b_cwd">Run it from this folder (optional)</label>
          <div class="pathrow"><input id="b_cwd" class="input" bind:value={f.cwd} placeholder="~/workspace/project" /><button class="btn" onclick={() => browse("cwd", true)}>Browse…</button></div></div>
        <p class="hint">The script must be executable (<code>chmod +x</code>).</p>
      {:else if tpl === "backup"}
        <div class="row2">
          <div class="field"><label for="b_src">Folder to back up</label>
            <div class="pathrow"><input id="b_src" class="input" bind:value={f.src} placeholder="~/workspace" /><button class="btn" onclick={() => browse("src", true)}>Browse…</button></div></div>
          <div class="field"><label for="b_dest">Copy it to</label>
            <div class="pathrow"><input id="b_dest" class="input" bind:value={f.dest} placeholder="/mnt/backup/workspace" /><button class="btn" onclick={() => browse("dest", true)}>Browse…</button></div></div>
        </div>
        <label class="toggle"><input type="checkbox" bind:checked={f.mirror} /><span><b>Keep an exact mirror</b><span>Files you delete from the source are also deleted from the copy.</span></span></label>
      {:else if tpl === "clean"}
        <div class="row2">
          <div class="field"><label for="b_folder">Folder</label>
            <div class="pathrow"><input id="b_folder" class="input" bind:value={f.folder} /><button class="btn" onclick={() => browse("folder", true)}>Browse…</button></div></div>
          <div class="field"><label for="b_pattern">Only files named (optional)</label><input id="b_pattern" class="input" bind:value={f.pattern} placeholder="*.log" /></div>
        </div>
        <div class="q"><span class="ql">Delete files not changed for</span>
          <div class="chips">{#each [7, 14, 30, 90] as d}<button class="chip" aria-pressed={f.days === d} onclick={() => (f.days = d)}>{d} days</button>{/each}</div>
          {#if typeof cleanup === "string"}<span class="err">{cleanup}</span>
          {:else if cleanup}<span class="hint">Right now this would delete <b>{cleanup.files} file{cleanup.files === 1 ? "" : "s"}</b>{cleanup.files ? ` (${size(cleanup.bytes)})` : ""}.</span>{/if}
        </div>
      {:else if tpl === "url"}
        <div class="field"><label for="b_url">Web address</label><input id="b_url" class="input" bind:value={f.url} /></div>
        <p class="hint">The run fails if the site does not answer within 30 seconds or returns an error page.</p>
      {:else}
        <div class="field"><label for="b_custom">Command</label><textarea id="b_custom" class="input" rows="3" bind:value={f.custom} placeholder="cd ~/project && ./deploy.sh"></textarea></div>
      {/if}
      <div class="field"><span class="flabel">Command</span><div class="cronline">{command || "…"}</div>
        {#if /%/.test(command)}<span class="hint">% signs will be escaped as \% so cron runs the command as written.</span>{/if}</div>
      {#if taskError && (tpl === "url" || command)}<div class="err">{taskError}</div>{/if}

    {:else if step === 1}
      <h2>When should it run?</h2>
      <div class="seg" role="group" aria-label="How often">
        {#each FREQ as [k, l]}<button aria-pressed={freq === k} onclick={() => (freq = k)}>{l}</button>{/each}
      </div>
      {#if freq === "minutes"}
        <div class="q"><span class="ql">Every</span><div class="chips">{#each [5, 10, 15, 20, 30] as n}<button class="chip" aria-pressed={every === n} onclick={() => (every = n)}>{n} minutes</button>{/each}</div></div>
      {:else if freq === "hourly"}
        <div class="q"><span class="ql">At how many minutes past the hour?</span><div class="chips">{#each [0, 5, 15, 30, 45] as n}<button class="chip" aria-pressed={minute === n} onclick={() => (minute = n)}>:{pad(n)}</button>{/each}</div></div>
      {:else if freq === "weekly"}
        <div class="q"><span class="ql">On which days?</span>
          <div class="days">{#each [1, 2, 3, 4, 5, 6, 0] as d}<button class="day" aria-pressed={days7.includes(d)} aria-label={DAYNAME[d]}
            onclick={() => (days7 = days7.includes(d) ? days7.filter(x => x !== d) : [...days7, d])}>{DOW_LABEL[d].slice(0, 2)}</button>{/each}</div>
          <div class="chips"><button class="chip" onclick={() => (days7 = [1, 2, 3, 4, 5])}>Weekdays</button><button class="chip" onclick={() => (days7 = [0, 6])}>Weekends</button><button class="chip" onclick={() => (days7 = [0, 1, 2, 3, 4, 5, 6])}>Every day</button></div></div>
      {:else if freq === "monthly"}
        <div class="q"><span class="ql">On which dates?</span>
          <div class="month">{#each Array.from({ length: 31 }, (_, i) => i + 1) as d}<button aria-pressed={dom.includes(d)} onclick={() => (dom = dom.includes(d) ? dom.filter(x => x !== d) : [...dom, d])}>{d}</button>{/each}</div>
          {#if dom.some(d => d > 28)}<span class="hint">Months without day {Math.max(...dom)} skip that run.</span>{/if}</div>
      {:else if freq === "advanced"}
        <div class="field"><label for="b_raw">Cron schedule (minute hour day month weekday)</label><input id="b_raw" class="input big" bind:value={raw} /></div>
      {/if}
      {#if freq === "daily" || freq === "weekly" || freq === "monthly"}
        <div class="q"><span class="ql">At what time?</span>
          <div class="chips">{#each TIMES as [t, l]}{@const [th, tm] = t.split(":").map(Number)}<button class="chip" aria-pressed={h === th && m === tm} onclick={() => { h = th; m = tm; }}>{l} · {t}</button>{/each}</div>
          <div class="time">
            <select bind:value={h} aria-label="Hour">{#each Array.from({ length: 24 }, (_, i) => i) as i}<option value={i}>{pad(i)}</option>{/each}</select><b>:</b>
            <select bind:value={m} aria-label="Minute">{#each Array.from({ length: 12 }, (_, i) => i * 5) as v}<option value={v}>{pad(v)}</option>{/each}</select>
          </div>
          {#if busyAt >= 3}
            <div class="clash">{busyAt} of your jobs already start at {pad(h)}:{pad(m)}.
              <button class="chip" onclick={() => (m = (m + 15) % 60)}>Use {pad(h)}:{pad((m + 15) % 60)} instead</button></div>
          {/if}
        </div>
      {/if}
      {#if sched.error}
        <div class="err">{sched.error}</div>
      {:else if week}
        <div class="q"><span class="ql">Next 7 days</span>
          <div class="week" aria-label="Runs over the next 7 days by hour">
            <span></span>
            {#each Array.from({ length: 7 }, (_, d) => new Date(week.d0 + d * 864e5)) as day, d}<span class="dh">{d === 0 ? "Today" : DOW_LABEL[day.getDay()]}<br /><span class="dn">{pad(day.getDate())}</span></span>{/each}
            {#each Array.from({ length: 24 }, (_, i) => i) as hr}
              <span class="hh">{hr % 3 === 0 ? pad(hr) : ""}</span>
              {#each Array.from({ length: 7 }, (_, d) => week.cnt[`${d}-${hr}`] ?? 0) as n}<span class="c" class:on={n === 1} class:many={n > 1} title={n ? `${n} run${n > 1 ? "s" : ""}` : ""}></span>{/each}
            {/each}
          </div>
          <span class="hint">{week.total} run{week.total === 1 ? "" : "s"} in the next 7 days.</span>
        </div>
      {/if}

    {:else if step === 2}
      <h2>Name it and choose what to keep</h2>
      <div class="field"><label for="b_name">Name</label><input id="b_name" class="input plain" bind:value={f.name} placeholder={defaultName} /></div>
      <label class="toggle"><input type="checkbox" bind:checked={track} /><span><b>Keep a log of every run</b><span>Saves output, exit code and duration for each run, shown in Runs and logs. Recommended.</span></span></label>
      {#if track}
        <div class="q"><span class="ql">Keep logs for</span><div class="chips">{#each [7, 30, 90] as d}<button class="chip" aria-pressed={keep === d} onclick={() => (keep = d)}>{d} days</button>{/each}</div></div>
        <label class="toggle"><input type="checkbox" bind:checked={notify} /><span><b>Notify me when a run fails</b><span>A desktop notification with the error line.</span></span></label>
      {/if}
      <label class="toggle"><input type="checkbox" bind:checked={test} /><span><b>Run it once now to test</b><span>Runs right after adding, so you see the output before the first scheduled run.</span></span></label>

    {:else}
      <h2>Check and add</h2>
      <p class="sentence big">{name} will run {@render whenText()}.</p>
      <dl class="kv">
        <dt>Runs</dt><dd class="mono">{finalCommand}</dd>
        <dt>First runs</dt><dd>{#each sched.cron ? nextRuns(sched.cron, 3) : [] as t}{fmt(t)} <span class="muted">({rel(t)})</span><br />{/each}</dd>
        <dt>Logs</dt><dd>{track ? `Every run, kept ${keep} days${notify ? ", with a notification on failure" : ""}` : "Not kept"}</dd>
        <dt>Test run</dt><dd>{test ? "Right after adding" : "No"}</dd>
      </dl>
      <details open><summary>What gets written to your crontab</summary><div class="cronline">{cronPreview}</div></details>
      <p class="hint">Your crontab is backed up before this line is added.</p>
      {#if saveError}<div class="err">{saveError}</div>{/if}
    {/if}

    <div class="nav">
      <button class="btn" disabled={step === 0} onclick={() => (step -= 1)}>Back</button>
      {#if step < 3}
        <button class="btn primary" disabled={!canNext} onclick={() => go(step + 1)}>Continue</button>
      {:else}
        <button class="btn primary" disabled={!!taskError || !!sched.error || saving} onclick={add}>{#if saving}<span class="spin"></span>{/if}Add job</button>
      {/if}
    </div>
  </div>

  <aside class="summary" aria-live="polite">
    <span class="eyebrow">Summary</span>
    <p class="sentence">{name} will run {#if sched.error}…{:else}{@render whenText()}{/if}.</p>
    <dl class="kv">
      <dt>Next run</dt><dd>{#if nextRun}{fmt(nextRun)}<br /><span class="muted">{rel(nextRun)}</span>{:else}—{/if}</dd>
      <dt>Task</dt><dd>{TPL.find(t => t.id === tpl)!.name}</dd>
      <dt>Logs</dt><dd>{track ? `Kept ${keep} days` : "Off"}</dd>
    </dl>
    <details><summary>Crontab line</summary><div class="cronline">{cronPreview}</div></details>
  </aside>
</div>

<style>
  .builder { display:grid; grid-template-columns:210px minmax(0,1fr) 320px; height:100%; min-height:0 }
  .steps { background:var(--surface-2); border-right:1px solid var(--line); padding:18px 12px; display:flex; flex-direction:column; gap:4px }
  .step { display:grid; grid-template-columns:26px minmax(0,1fr); gap:10px; align-items:center; text-align:left; border:0; background:none; padding:8px 10px; border-radius:8px }
  .n { width:26px; height:26px; border-radius:50%; display:grid; place-items:center; font-size:12px; font-weight:700; border:1.5px solid var(--line); color:var(--muted) }
  .lbl { min-width:0; display:flex; flex-direction:column }
  .l { font-weight:500 } .s { font-size:12px; color:var(--muted); white-space:nowrap; overflow:hidden; text-overflow:ellipsis }
  .step[aria-current="step"] { background:var(--surface) } .step[aria-current="step"] .n { border-color:var(--accent); color:var(--accent) }
  .step.done .n { background:var(--ok); border-color:var(--ok); color:var(--on-accent) }
  .cancel { margin-top:auto }
  .stage { padding:24px 28px; display:flex; flex-direction:column; gap:20px; min-width:0; overflow:auto }
  .stage h2 { font-size:22px; letter-spacing:-0.02em }
  .tpls { display:grid; grid-template-columns:repeat(auto-fill, minmax(165px,1fr)); gap:10px }
  .tpl { text-align:left; border:1.5px solid var(--line); background:var(--surface); border-radius:12px; padding:14px; display:flex; flex-direction:column; gap:7px; min-height:112px }
  .tpl:hover { border-color:color-mix(in srgb, var(--accent) 50%, var(--line)) }
  .tpl[aria-pressed="true"] { border-color:var(--accent); background:var(--accent-soft) }
  .tpl svg { width:24px; height:24px } .tpl b { font-weight:600 } .tpl span { font-size:12.5px; color:var(--muted) }
  .field { display:flex; flex-direction:column; gap:6px; min-width:0 }
  .field label, .flabel { font-size:12.5px; font-weight:500; color:var(--muted) }
  .input { font-size:13px } .input.plain { font-family:var(--font-ui); font-size:14px } .input.big { font-size:16px }
  .row2 { display:grid; grid-template-columns:repeat(2, minmax(0,1fr)); gap:12px }
  .pathrow { display:flex; gap:8px } .pathrow .input { flex:1; min-width:0 }
  .q { display:flex; flex-direction:column; gap:10px }
  .ql { font-weight:600 }
  .hint { font-size:12.5px; color:var(--muted) }
  .seg { display:flex; flex-wrap:wrap; gap:6px }
  .seg button { border:1.5px solid var(--line); background:var(--surface); border-radius:9px; padding:7px 14px; font-weight:500 }
  .seg button[aria-pressed="true"] { border-color:var(--accent); background:var(--accent-soft); color:var(--accent); font-weight:600 }
  .days { display:flex; gap:6px; flex-wrap:wrap }
  .day { width:44px; height:44px; border-radius:50%; border:1.5px solid var(--line); background:var(--surface); font-weight:600 }
  .day[aria-pressed="true"], .month button[aria-pressed="true"] { background:var(--accent); border-color:var(--accent); color:var(--on-accent) }
  .month { display:grid; grid-template-columns:repeat(7, 38px); gap:5px }
  .month button { height:34px; border-radius:7px; border:1px solid var(--line); background:var(--surface); font-variant-numeric:tabular-nums; font-size:13px }
  .time { display:flex; align-items:center; gap:6px }
  .time select { padding:6px 8px; border-radius:8px; border:1px solid var(--line); background:var(--surface); font-family:var(--font-mono); font-size:15px }
  .clash { font-size:12.5px; color:var(--warn); display:flex; gap:8px; align-items:center; flex-wrap:wrap }
  .toggle { display:flex; gap:12px; align-items:flex-start; padding:12px 14px; border:1px solid var(--line); border-radius:10px; cursor:pointer }
  .toggle input { margin-top:3px; accent-color:var(--accent); width:16px; height:16px; flex:none }
  .toggle > span { display:flex; flex-direction:column } .toggle b { font-weight:600 } .toggle span span { font-size:12.5px; color:var(--muted) }
  .week { display:grid; grid-template-columns:30px repeat(7, minmax(0,1fr)); gap:2px; max-width:560px; font-variant-numeric:tabular-nums }
  .hh { color:var(--faint); text-align:right; padding-right:4px; font-size:10px; line-height:9px; font-family:var(--font-mono) }
  .dh { text-align:center; color:var(--muted); font-weight:600; font-size:11px; padding-bottom:3px } .dn { font-weight:400 }
  .c { height:9px; border-radius:2px; background:var(--surface-3) }
  .c.on { background:var(--accent) } .c.many { background:color-mix(in srgb, var(--accent) 55%, var(--surface-3)) }
  .cronline { font-family:var(--font-mono); font-size:12px; background:var(--surface-2); border:1px solid var(--line); border-radius:8px; padding:10px; overflow-x:auto; white-space:pre }
  .summary .cronline { background:var(--surface) }
  .sentence { font-size:19px; line-height:1.35; font-weight:600; letter-spacing:-0.015em }
  .sentence.big { font-size:22px }
  .sentence :global(em) { font-style:normal; color:var(--accent) }
  details summary { cursor:pointer; font-size:12.5px; color:var(--muted); font-weight:500 }
  details[open] summary { margin-bottom:8px }
  .nav { display:flex; justify-content:space-between; gap:10px; margin-top:auto; padding-top:8px }
  .summary { border-left:1px solid var(--line); background:var(--surface-2); padding:20px; display:flex; flex-direction:column; gap:16px; min-width:0; overflow:auto }
  @media (max-width:1180px) { .builder { grid-template-columns:190px minmax(0,1fr) } .summary { display:none } }
</style>
