<p align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="CronDeck logo" />
</p>

<h1 align="center">CronDeck</h1>

<p align="center">
  Every cron job and systemd timer on your Linux machine, on one screen.<br>
  See when each one runs, whether it worked, and what it printed.
</p>

<p align="center">
  <a href="https://crondeck.vercel.app"><b>Website</b></a> ·
  <a href="https://github.com/byabhisutar/crondeck/releases/latest"><b>Download</b></a> ·
  <a href="https://github.com/byabhisutar/crondeck/issues">Report a bug</a>
</p>

---

## Features

- **One list** of your crontab, `/etc/crontab`, `/etc/cron.d/*` and systemd timers (system and user).
- **Plain-English schedules:** `30 2 * * 1-5` → "At 02:30, Monday to Friday".
- **Run history:** exit code, duration and output of every run.
- **Log viewer** that jumps to the failing line and tells you if the error happened before.
- **Job builder:** create jobs in four steps, without writing cron syntax.
- **Failure notifications** on your desktop.
- **Safe edits:** your crontab is backed up before every change, and any backup can be restored.

## Install

```bash
curl -fsSL https://crondeck.vercel.app/install.sh | sh
```

On Debian, Ubuntu and Mint this adds the apt repository below; elsewhere it installs the AppImage.
([Read the script](docs/install.sh).)

**Or by hand on Ubuntu, Debian, Mint** (updates come with `apt upgrade`):

```bash
curl -fsSL https://byabhisutar.github.io/crondeck/apt/crondeck.gpg | sudo tee /usr/share/keyrings/crondeck.gpg >/dev/null
echo "deb [arch=amd64 signed-by=/usr/share/keyrings/crondeck.gpg] https://byabhisutar.github.io/crondeck/apt stable main" | sudo tee /etc/apt/sources.list.d/crondeck.list
sudo apt update && sudo apt install crondeck
```

**Any distro:** download the [AppImage](https://github.com/byabhisutar/crondeck/releases/latest), then `chmod +x CronDeck_*.AppImage && ./CronDeck_*.AppImage`.
A plain [`.deb`](https://github.com/byabhisutar/crondeck/releases/latest) is on the releases page too.

Needs `cron` and/or systemd. `notify-send` is optional, for notifications.

## How tracking works

A tracked job runs through a small helper that records each run, then exits with the job's own code,
so cron behaves exactly as before:

```cron
0 2 * * * $HOME/.local/bin/crondeck-run back-up --notify --keep 30 -- 'rsync -a ~/work /mnt/backup'
```

Runs are stored in `~/.local/share/crondeck/`. Nothing leaves your machine.

## Build from source

Needs Node.js 20+, Rust, and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/byabhisutar/crondeck.git && cd crondeck
npm install
npm run tauri dev     # run it
npm run tauri build   # make .deb and AppImage
npm test && (cd src-tauri && cargo test)
```

Built with Tauri 2, Rust and SvelteKit (Svelte 5).

## License

[MIT](LICENSE) © 2026 Abhishek Sutar
