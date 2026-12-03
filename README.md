<p align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="CronDeck logo" />
</p>

<h1 align="center">CronDeck</h1>

<p align="center">
  A desktop app for Linux that shows every cron job and systemd timer on your machine in one place:
  when each one runs, whether it worked, and what it printed.
</p>

---

## Why

Cron is reliable but hard to see into. Jobs live in several files, the schedule syntax is hard to read,
and when a job fails you usually find out days later from a log file that mixes every run together.
CronDeck reads everything that is already on your system and puts it on one screen. It adds a guided
way to create jobs and a proper log viewer for each run.

## Features

### See everything
- **Every source in one list:**
  - Your crontab (`crontab -l`), plus `/etc/crontab` and `/etc/cron.d/*`.
  - systemd timers, both system and `--user`.
- **Plain-English schedules:** `30 2 * * 1-5` shows as "At 02:30, Monday to Friday", with the next runs listed.
- **Today timeline:** every run planned for today on a single 24-hour strip.
- **Last result:**
  - systemd timers show the exit status from `systemctl show`.
  - Cron jobs show their recent starts from the journal (`journalctl -t CRON`).
- **Log file detection:** if a job's command sends output to a file (`>> file.log`), CronDeck finds that file and shows its tail.

### Manage your crontab
- **Edit** a job's schedule or command, with presets and a live preview of what the new schedule means.
- **Pause and resume** a job without deleting it. The line is commented out with a `#crondeck:paused` marker.
- **Delete** a job, including its name comment.
- **Run now:** runs the job straight away in a shell like cron's, with a 10-minute timeout, and shows its output and exit code.
- **Backups:** your crontab is saved to `~/.local/share/crondeck/backups/` before every change. The last 50 are kept, and any of them can be restored from the Backups screen.
- **Safe writes:** before saving, CronDeck checks that the line hasn't changed since you opened it. Changes are installed with `crontab -`, which rejects a broken file rather than half-writing it.

### Create a job without learning cron
A four-step builder: **What, When, Output, Review**.

1. **What to run:** start from a template, or write a custom command.
   - *Run a script.*
   - *Back up a folder*, which uses `rsync`.
   - *Clean up old files.* This shows a live count of the files it would delete right now.
   - *Call a URL*, which uses `curl`.
   - *Custom command.*

   File and folder fields have a **Browse** button that opens the system file picker.
2. **When:** choose every N minutes, hourly, daily, weekly, monthly, or write your own expression.
   - Pick days and times with buttons.
   - A 7-day grid shows exactly when the job will fire.
   - A hint warns you if many jobs already start in the same minute.
3. **Output:**
   - Give the job a name.
   - Keep a log of each run, and choose how many days to keep it.
   - Get a desktop notification when a run fails.
   - Optionally run the job once as a test.
4. **Review:** the job as a sentence, its first few runs, and the exact crontab lines that will be written.

Paths with spaces are quoted, and `%` signs are escaped, so cron runs the command exactly as you typed it.

### Runs and logs for each job
- **Tracked jobs** keep each run separately, with its output, exit code and duration.
  - Stats: success rate, average duration, and time since the last failure.
  - A strip of the last 30 runs, where height shows duration and red marks failures.
  - A run list that shows the error line of each failed run.
- **Log viewer:**
  - An error card at the top, with **Go to error**, and "Same error in N of the last M runs".
  - Timestamp and level columns, with line numbers.
  - Folded Python tracebacks.
  - Search with highlighting, and a **Problems** filter.
  - Wrap and Copy.
- **Track an existing job** in one click. CronDeck shows the exact change to the crontab line before applying it, and the job keeps writing to its own log file as before.

## How run tracking works

Tracked jobs run through a small POSIX shell helper, `~/.local/bin/crondeck-run`, which CronDeck installs
when it starts. A tracked crontab line looks like this:

```cron
# crondeck: name="Back up workspace"
0 2 * * * $HOME/.local/bin/crondeck-run back-up-workspace --notify --keep 30 -- 'rsync -a ~/workspace /mnt/backup'
```

For each run the helper:

- writes the job's output to `~/.local/share/crondeck/runs/<job>/<start-ms>.log`;
- writes the start time, end time and exit code to a `.json` file next to it;
- if the job has its own log file (`--log FILE`), copies only the new lines from that file;
- if `--notify` is set and the run fails, sends a desktop notification with `notify-send`;
- deletes runs older than `--keep` days;
- exits with the job's own exit code, so cron and mail behave as before.

Untracked jobs are left exactly as they are.

## Install

Download the latest version from [GitHub Releases](https://github.com/byabhisutar/crondeck/releases/latest).

- **Ubuntu, Debian, Mint, Pop!_OS:** download [`CronDeck_0.1.0_amd64.deb`](https://github.com/byabhisutar/crondeck/releases/download/v0.1.0/CronDeck_0.1.0_amd64.deb), then:

  ```bash
  sudo apt install ./CronDeck_0.1.0_amd64.deb
  ```

- **Any other distro:** download [`CronDeck_0.1.0_amd64.AppImage`](https://github.com/byabhisutar/crondeck/releases/download/v0.1.0/CronDeck_0.1.0_amd64.AppImage), then:

  ```bash
  chmod +x CronDeck_0.1.0_amd64.AppImage
  ./CronDeck_0.1.0_amd64.AppImage
  ```

To build it yourself, see [Getting started](#getting-started).

## Requirements

- Linux with `cron` (or `cronie`) and/or systemd.
- The tools CronDeck calls: `crontab`, `systemctl`, `systemd-analyze`, `journalctl`.
- Optional: `notify-send` (libnotify) for failure notifications.

To build:

- **Node.js** 20 or newer (developed on 24).
- **Rust** stable (developed on 1.97).
- **Tauri 2 system libraries.** On Debian or Ubuntu:

  ```bash
  sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file \
    libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
  ```

  For other distributions, see the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

## Getting started

```bash
git clone git@github.com:byabhisutar/crondeck.git
cd crondeck
npm install
npm run tauri dev      # run the app with hot reload
```

Build an installable bundle (.deb, .rpm and AppImage end up in `src-tauri/target/release/bundle/`):

```bash
npm run tauri build
```

## Tests

```bash
npm test                          # schedule parser, log classifier, quoting helpers
npm run check                     # svelte-check and TypeScript
cd src-tauri && cargo test        # crontab parsing, pause/wrap round trips, run capture
```

The Rust tests include an end-to-end test that puts a fake `crontab` command on `PATH` with a
temporary `HOME`. Running the test suite never touches your real crontab.

## Project layout

```
src/
  routes/+page.svelte    main window: job list, details, editor, backups
  lib/Builder.svelte     the four-step job builder
  lib/RunsView.svelte    run history for one job and the "Track this job" panel
  lib/LogViewer.svelte   log viewer: error card, search, Problems filter, tracebacks
  lib/cron.ts            cron expression parser, next runs, plain-English description
  lib/logs.ts            sorts log lines into timestamp, level and problem rows
  lib/types.ts           shared types, shell quoting, % escaping
  app.css                design tokens (light and dark) and shared styles
src-tauri/
  src/lib.rs             reads crontabs, timers and the journal (load_jobs)
  src/manage.rs          writes: edit, pause, delete, run now, backups, tracking
  src/crondeck-run.sh    the run-tracking helper, built into the app binary
tests/                   Node tests for the TypeScript helpers
```

**Stack:**
- Tauri 2 with a Rust backend.
- SvelteKit with Svelte 5 and TypeScript, built as a static site.
- Plain CSS, no UI framework.

## Data and files

| Path | What it holds |
|---|---|
| `~/.local/share/crondeck/backups/` | A copy of your crontab before each change (last 50) |
| `~/.local/share/crondeck/runs/<job>/` | Output and result of each tracked run |
| `~/.local/bin/crondeck-run` | The run-tracking helper |

To remove CronDeck completely:

1. Untrack your jobs, or restore a backup from before you tracked them.
2. Delete the three paths in the table above.

## Limitations

- **System crontabs are read-only.** `/etc/crontab`, `/etc/cron.d/*` and systemd timers can be viewed, but not edited yet. Editing them needs root (planned through `pkexec`).
- **Cron run history is limited.** For untracked cron jobs, CronDeck can only see start times in the journal. Exit codes are only known for tracked jobs and systemd timers.

## Roadmap

- Edit system crontabs with `pkexec`.
- A "Stop tracking" action.
- A tray icon showing failure counts.

## License

[MIT](LICENSE) © 2026 Abhishek Sutar
