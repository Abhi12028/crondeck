<script lang="ts">
  import { tick } from "svelte";
  import { classify, errorRow, isProblem, type Row } from "$lib/logs";

  let { text, loading = false, error = null, failed = false, context = "", footer = "" }: {
    text: string | null; loading?: boolean; error?: string | null;
    failed?: boolean; // show the error card for this log
    context?: string; // e.g. "Same error in 4 of the last 30 runs"
    footer?: string;
  } = $props();

  let q = $state("");
  let problemsOnly = $state(false);
  let wrap = $state(false);
  let traceOpen = $state(false);
  let copied = $state(false);
  let logEl: HTMLDivElement | undefined = $state();

  const rows = $derived(text == null ? [] : classify(text));
  const hasTs = $derived(rows.some(r => r.ts));
  const problems = $derived(rows.filter(isProblem).length);
  const err = $derived(failed ? errorRow(rows) : undefined);
  const needle = $derived(q.trim().toLowerCase());
  const matches = $derived(needle ? rows.filter(r => r.tx.toLowerCase().includes(needle)).length : 0);
  const shown = $derived(problemsOnly ? rows.filter(isProblem) : rows);
  const traceLines = $derived(shown.filter(r => r.kind === "trace").length);
  const firstTrace = $derived(shown.find(r => r.kind === "trace"));

  // new log, fresh view
  $effect(() => { text; traceOpen = false; logEl?.scrollTo(0, 0); });

  function parts(tx: string): { t: string; hit: boolean }[] {
    if (!needle) return [{ t: tx, hit: false }];
    const out = [], low = tx.toLowerCase();
    let i = 0, j: number;
    while ((j = low.indexOf(needle, i)) !== -1) {
      if (j > i) out.push({ t: tx.slice(i, j), hit: false });
      out.push({ t: tx.slice(j, j + needle.length), hit: true });
      i = j + needle.length;
    }
    if (i < tx.length) out.push({ t: tx.slice(i), hit: false });
    return out;
  }

  async function gotoError() {
    traceOpen = true;
    problemsOnly = false;
    await tick();
    logEl?.querySelector(".is-err")?.scrollIntoView({ block: "center", behavior: "smooth" });
  }

  async function copy() {
    const t = shown.map(r => (r.ts ? `${r.ts} ${r.lv ? r.lv + " " : ""}` : "") + r.tx).join("\n");
    try { await navigator.clipboard.writeText(t); copied = true; setTimeout(() => (copied = false), 1500); } catch { /* clipboard blocked */ }
  }
</script>

{#snippet line(r: Row)}
  <div class="ln {r.kind}" class:nots={!hasTs} class:is-err={r === err}>
    <span class="no">{r.no}</span>
    {#if hasTs}<span class="ts">{r.ts}</span><span class="lv">{r.lv}</span>{/if}
    <span class="tx">{#each parts(r.tx) as p}{#if p.hit}<mark>{p.t}</mark>{:else}{p.t}{/if}{/each}</span>
  </div>
{/snippet}

<div class="viewer">
  {#if err}
    <div class="errcard">
      <span class="msg">{err.tx}</span>
      <span class="ctx"><span>Line {err.no}</span>{#if context}<span>{context}</span>{/if}<button class="btn sm" onclick={gotoError}>Go to error</button></span>
    </div>
  {/if}

  <div class="toolbar">
    <input class="search" type="search" placeholder="Search this log" aria-label="Search this log" bind:value={q} />
    {#if needle}<span class="small muted">{matches} {matches === 1 ? "match" : "matches"}</span>{/if}
    <button class="tg" aria-pressed={problemsOnly} onclick={() => (problemsOnly = !problemsOnly)}>Problems<span class="ct">{problems}</span></button>
    <button class="tg" aria-pressed={wrap} onclick={() => (wrap = !wrap)}>Wrap</button>
    <button class="tg" onclick={copy} disabled={!shown.length}>{copied ? "Copied" : "Copy"}</button>
  </div>

  <div class="log" class:wrap bind:this={logEl}>
    {#if loading}
      <div class="empty"><span class="spin"></span>Reading the log…</div>
    {:else if error}
      <div class="empty">Can't read this log: {error}</div>
    {:else if !rows.length || (rows.length === 1 && !rows[0].tx)}
      <div class="empty">This run printed nothing.</div>
    {:else if !shown.length}
      <div class="empty">No problems in this log.</div>
    {:else}
      {#each shown as r (r.no)}
        {#if r === firstTrace}
          <div class="ln trace" class:nots={!hasTs}>
            <span class="no">{r.no}</span>{#if hasTs}<span></span><span></span>{/if}
            <span class="tx"><button class="fold" onclick={() => (traceOpen = !traceOpen)}>{traceOpen ? "▾" : "▸"} Traceback · {traceLines} lines{traceOpen ? "" : " (show)"}</button></span>
          </div>
        {/if}
        {#if r.kind !== "trace" || traceOpen}{@render line(r)}{/if}
      {/each}
    {/if}
  </div>
  {#if footer}<div class="vfoot"><span class="mono">{footer}</span><span>{rows.length} lines</span></div>{/if}
</div>

<style>
  .viewer { display:flex; flex-direction:column; gap:10px; min-height:0; flex:1 }
  .errcard { border-radius:10px; padding:12px 14px; background:var(--err-row); display:flex; flex-direction:column; gap:6px }
  .errcard .msg { font-family:var(--font-mono); font-size:13px; font-weight:600; color:var(--fail); overflow-wrap:anywhere }
  .errcard .ctx { font-size:12.5px; color:var(--muted); display:flex; gap:12px; flex-wrap:wrap; align-items:center }
  .toolbar { display:flex; gap:8px; align-items:center; flex-wrap:wrap }
  .search { flex:1; min-width:160px; padding:5px 10px; border-radius:8px; border:1px solid var(--line); background:var(--surface); color:var(--fg); font:inherit; font-size:13px }
  .tg { border:1px solid var(--line); background:var(--surface); border-radius:8px; padding:4px 11px; font-size:13px; font-weight:500 }
  .tg[aria-pressed="true"] { background:var(--fg); border-color:var(--fg); color:var(--bg) }
  .tg:disabled { opacity:.5; cursor:not-allowed }
  .ct { font-variant-numeric:tabular-nums; opacity:.7; margin-left:5px }
  .log { flex:1; min-height:220px; overflow:auto; background:var(--log-bg); border:1px solid var(--line); border-radius:10px;
    font-family:var(--font-mono); font-size:12.5px; line-height:1.65; padding:8px 0 }
  .ln { display:grid; grid-template-columns:44px 70px 54px minmax(0,1fr); gap:0 10px; padding-right:16px }
  .ln.nots { grid-template-columns:44px minmax(0,1fr) }
  .no { text-align:right; color:var(--faint); user-select:none; font-variant-numeric:tabular-nums }
  .ts { color:var(--faint); font-variant-numeric:tabular-nums }
  .lv { font-weight:600; font-size:11px; letter-spacing:.04em; padding-top:1px }
  .tx { white-space:pre; overflow:hidden; text-overflow:ellipsis }
  .log.wrap .tx { white-space:pre-wrap; overflow-wrap:anywhere }
  .ln.error { background:var(--err-row) } .ln.error .lv, .ln.error .tx { color:var(--fail) }
  .ln.warn { background:var(--warn-row) } .ln.warn .lv { color:var(--warn) }
  .ln.info .lv { color:var(--muted) }
  .ln.debug .lv, .ln.debug .tx { color:var(--faint) }
  .ln.trace .tx { color:color-mix(in srgb, var(--fail) 75%, var(--fg)) }
  .fold { border:0; background:none; padding:0; color:var(--fail); font:inherit; font-weight:600 }
  mark { background:var(--mark); color:inherit; border-radius:2px }
  .vfoot { font-size:12px; color:var(--muted); display:flex; justify-content:space-between; gap:10px; flex-wrap:wrap }
  .vfoot .mono { overflow-wrap:anywhere }
  .empty { padding:30px 16px; color:var(--muted); text-align:center; font-family:var(--font-ui) }
</style>
