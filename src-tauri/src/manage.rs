//! Phase 2: changes to the user's own crontab.
//! Every write re-reads the crontab, checks the target line is unchanged, backs up, then installs
//! with `crontab -`, which rejects a bad file without touching the installed one.

use serde::Serialize;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const PAUSED: &str = "#crondeck:paused ";
/// Comment line CronDeck writes above a job it created: `# crondeck: name="Back up workspace"`.
pub const NAME_TAG: &str = "# crondeck: ";
const RUNNER: &str = "$HOME/.local/bin/crondeck-run";
const RUNNER_SRC: &str = include_str!("crondeck-run.sh");
const RUN_LOG_CAP: u64 = 512 * 1024;
const KEEP_BACKUPS: usize = 50;
const RUN_TIMEOUT: Duration = Duration::from_secs(600);
const RUN_OUTPUT_CAP: usize = 64 * 1024;
const CHANGED: &str = "CHANGED: Your crontab was changed outside CronDeck after it was loaded. The list has been reloaded. Make the change again.";

/// Current crontab text; empty when the user has none.
pub fn read_crontab() -> Result<String, String> {
    let out = Command::new("crontab").arg("-l").output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if err.contains("no crontab") { Ok(String::new()) } else { Err(err.trim().to_string()) }
}

fn install(text: &str) -> Result<(), String> {
    let mut child = Command::new("crontab")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child.stdin.take().expect("piped stdin").write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("Cron rejected the change, nothing was saved. {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn backup_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"))
        .join("crondeck/backups")
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Backup file names, newest first. Names are `<epoch ms>--<reason with + for spaces>.txt`.
fn backup_names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(backup_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".txt") && n.contains("--"))
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a)); // fixed-width ms prefix, so text order is time order
    names
}

fn backup(text: &str, why: &str) -> Result<(), String> {
    let dir = backup_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create the backup folder: {e}"))?;
    let slug: String = why
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('+'),
            c if c.is_ascii_alphanumeric() || "-_.".contains(c) => Some(c),
            _ => None,
        })
        .collect();
    fs::write(dir.join(format!("{}--{slug}.txt", now_ms())), text).map_err(|e| format!("Could not write the backup: {e}"))?;
    for old in backup_names().iter().skip(KEEP_BACKUPS) {
        let _ = fs::remove_file(dir.join(old));
    }
    Ok(())
}

/// Read, change, back up, install. `change` gets the crontab as lines.
fn edit(why: &str, change: impl FnOnce(&mut Vec<String>) -> Result<(), String>) -> Result<(), String> {
    let current = read_crontab()?;
    let mut lines: Vec<String> = current.lines().map(String::from).collect();
    change(&mut lines)?;
    backup(&current, why)?;
    let mut text = lines.join("\n");
    text.push('\n'); // cron ignores a last line without a newline
    install(&text)
}

/// Index of `line` (1-based) if it still reads exactly `expected`.
fn locate(lines: &[String], line: usize, expected: &str) -> Result<usize, String> {
    line.checked_sub(1)
        .filter(|&i| lines.get(i).map(String::as_str) == Some(expected))
        .ok_or_else(|| CHANGED.to_string())
}

fn pause_line(line: &str, paused: bool) -> String {
    match (paused, line.strip_prefix(PAUSED)) {
        (true, None) => format!("{PAUSED}{line}"),
        (false, Some(rest)) => rest.to_string(),
        _ => line.to_string(),
    }
}

/// Edit the line at `line` (when given) or append a new job.
#[tauri::command]
pub fn save_job(line: Option<usize>, expected: Option<String>, expr: String, command: String) -> Result<(), String> {
    let (expr, command) = (expr.trim(), command.trim());
    if expr.is_empty() || command.is_empty() {
        return Err("Enter both a schedule and a command.".into());
    }
    if [expr, command].iter().any(|s| s.contains(['\n', '\r'])) {
        return Err("The schedule and the command must each be on one line.".into());
    }
    let name = crate::job_name(command);
    match (line, expected) {
        (Some(line), Some(expected)) => edit(&format!("Before editing {name}"), |lines| {
            let i = locate(lines, line, &expected)?;
            let prefix = if expected.starts_with(PAUSED) { PAUSED } else { "" };
            // the UI edits the inner command of a tracked job; keep the wrapper around it
            let old = crate::parse_cron_line(expected.trim_start_matches(PAUSED), false).map(|(_, _, c)| c);
            let cmd = match old.as_deref().and_then(parse_tracking) {
                Some(t) => tracked_command(&Tracking { inner: command.to_string(), ..t }),
                None => command.to_string(),
            };
            lines[i] = format!("{prefix}{expr} {cmd}");
            Ok(())
        }),
        _ => edit(&format!("Before adding {name}"), |lines| {
            lines.push(format!("{expr} {command}"));
            Ok(())
        }),
    }
}

#[tauri::command]
pub fn set_paused(line: usize, expected: String, paused: bool) -> Result<(), String> {
    let name = crate::job_name(expected.trim_start_matches(PAUSED));
    edit(&format!("Before {} {name}", if paused { "pausing" } else { "resuming" }), |lines| {
        let i = locate(lines, line, &expected)?;
        lines[i] = pause_line(&lines[i], paused);
        Ok(())
    })
}

#[tauri::command]
pub fn delete_job(line: usize, expected: String) -> Result<(), String> {
    let name = crate::job_name(expected.trim_start_matches(PAUSED));
    edit(&format!("Before deleting {name}"), |lines| {
        let i = locate(lines, line, &expected)?;
        lines.remove(i);
        if i > 0 && lines[i - 1].starts_with(NAME_TAG) {
            lines.remove(i - 1);
        }
        Ok(())
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    name: String,
    time: i64,
    why: String,
    text: String,
}

#[tauri::command]
pub fn list_backups() -> Vec<Backup> {
    let dir = backup_dir();
    backup_names()
        .into_iter()
        .filter_map(|name| {
            let (ms, why) = name.trim_end_matches(".txt").split_once("--")?;
            Some(Backup {
                time: ms.parse().ok()?,
                why: why.replace('+', " "),
                text: fs::read_to_string(dir.join(&name)).ok()?,
                name,
            })
        })
        .collect()
}

#[tauri::command]
pub fn restore_backup(name: String) -> Result<(), String> {
    if name.contains('/') || !backup_names().contains(&name) {
        return Err("That backup no longer exists.".into());
    }
    let text = fs::read_to_string(backup_dir().join(&name)).map_err(|e| e.to_string())?;
    edit("Before restoring a backup", |lines| {
        *lines = text.lines().map(String::from).collect();
        Ok(())
    })
}

/// What cron actually hands to the shell: text before the first unescaped `%`, with `\%` as `%`.
fn cron_command(cmd: &str) -> String {
    let mut out = String::new();
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'%') => {
                out.push('%');
                chars.next();
            }
            '%' => break,
            _ => out.push(c),
        }
    }
    out
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    code: Option<i32>,
    output: String,
    ms: u64,
    timed_out: bool,
}

/// Run a job's command now, as cron would (`/bin/sh -c` from $HOME), capturing combined output.
#[tauri::command]
pub async fn run_job(command: String) -> Result<RunResult, String> {
    tauri::async_runtime::spawn_blocking(move || run_blocking(&command)).await.map_err(|e| e.to_string())?
}

fn run_blocking(command: &str) -> Result<RunResult, String> {
    let start = Instant::now();
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("exec 2>&1\n{}", cron_command(command)))
        .current_dir(std::env::var("HOME").unwrap_or_else(|_| "/".into()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0) // so a timeout can kill everything the job started
        .spawn()
        .map_err(|e| format!("Could not start the command: {e}"))?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    // ponytail: buffers all output before trimming to the cap; fine unless a job prints GBs in 10 min
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let timed_out = loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break false;
        }
        if start.elapsed() > RUN_TIMEOUT {
            let _ = Command::new("kill").args(["-KILL", &format!("-{}", child.id())]).status();
            break true;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let code = child.wait().map_err(|e| e.to_string())?.code();
    let buf = reader.join().unwrap_or_default();
    Ok(RunResult {
        code,
        output: String::from_utf8_lossy(&buf[buf.len().saturating_sub(RUN_OUTPUT_CAP)..]).into_owned(),
        ms: start.elapsed().as_millis() as u64,
        timed_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_handling() {
        assert_eq!(cron_command(r"tar czf /b/$(date +\%F).tgz ~/w"), "tar czf /b/$(date +%F).tgz ~/w");
        assert_eq!(cron_command("mail -s hi me%body text"), "mail -s hi me");
    }

    #[test]
    fn pause_round_trip() {
        let line = "0 4 * * * /x/job.sh >> /l 2>&1";
        let paused = pause_line(line, true);
        assert_eq!(paused, format!("{PAUSED}{line}"));
        assert_eq!(pause_line(&paused, true), paused);
        assert_eq!(pause_line(&paused, false), line);
    }

    #[test]
    fn locate_rejects_changed_lines() {
        let lines = vec!["# c".to_string(), "0 * * * * a".to_string()];
        assert_eq!(locate(&lines, 2, "0 * * * * a"), Ok(1));
        assert!(locate(&lines, 2, "0 * * * * b").unwrap_err().starts_with("CHANGED"));
        assert!(locate(&lines, 0, "# c").is_err());
        assert!(locate(&lines, 9, "x").is_err());
    }

    #[test]
    fn run_captures_output_and_exit_code() {
        let r = run_blocking("echo out; echo err >&2; exit 3").unwrap();
        assert_eq!((r.code, r.output.as_str(), r.timed_out), (Some(3), "out\nerr\n", false));
    }
}

// ---------------------------------------------------------------------------
// Tracking: jobs run through ~/.local/bin/crondeck-run, which keeps one log per run.

fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/".into())
}

/// Install or update the runner script. Written to a temp file and renamed, so a run in progress keeps the old copy.
pub fn ensure_runner() -> Result<(), String> {
    let path = PathBuf::from(home()).join(".local/bin/crondeck-run");
    if fs::read_to_string(&path).ok().as_deref() == Some(RUNNER_SRC) {
        return Ok(());
    }
    let dir = path.parent().expect("has parent");
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(".crondeck-run.tmp");
    fs::write(&tmp, RUNNER_SRC).map_err(|e| e.to_string())?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Where the runner writes. Cron's environment has no XDG_DATA_HOME, so neither do we.
fn runs_dir(slug: &str) -> Result<PathBuf, String> {
    if slug.is_empty() || !slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err("Invalid job id.".into());
    }
    Ok(PathBuf::from(home()).join(".local/share/crondeck/runs").join(slug))
}

pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Minimal POSIX word splitting: whitespace, '…', "…", and backslash escapes.
fn split_words(s: &str) -> Option<Vec<String>> {
    let (mut words, mut cur, mut has) = (Vec::new(), String::new(), false);
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '\'' => {
                has = true;
                loop {
                    match it.next()? {
                        '\'' => break,
                        c => cur.push(c),
                    }
                }
            }
            '"' => {
                has = true;
                loop {
                    match it.next()? {
                        '"' => break,
                        '\\' => cur.push(it.next()?),
                        c => cur.push(c),
                    }
                }
            }
            '\\' => {
                has = true;
                cur.push(it.next()?);
            }
            c if c.is_whitespace() => {
                if has {
                    words.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                has = true;
                cur.push(c);
            }
        }
    }
    if has {
        words.push(cur);
    }
    Some(words)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tracking {
    pub slug: String,
    pub notify: bool,
    pub keep: u32,
    pub log: Option<String>,
    #[serde(skip)]
    pub inner: String,
}

/// Reads `$HOME/.local/bin/crondeck-run <slug> [flags] -- '<cmd>'`.
pub fn parse_tracking(cmd: &str) -> Option<Tracking> {
    let w = split_words(cmd)?;
    if !w.first()?.ends_with("/crondeck-run") {
        return None;
    }
    let mut t = Tracking { slug: w.get(1)?.clone(), notify: false, keep: 30, log: None, inner: String::new() };
    let mut i = 2;
    while i < w.len() {
        match w[i].as_str() {
            "--notify" => {
                t.notify = true;
                i += 1;
            }
            "--keep" => {
                t.keep = w.get(i + 1)?.parse().ok()?;
                i += 2;
            }
            "--log" => {
                t.log = Some(w.get(i + 1)?.clone());
                i += 2;
            }
            "--" => {
                t.inner = w.get(i + 1)?.clone();
                return (w.len() == i + 2).then_some(t);
            }
            _ => return None,
        }
    }
    None
}

pub fn tracked_command(t: &Tracking) -> String {
    let mut s = format!("{RUNNER} {}", t.slug);
    if t.notify {
        s += " --notify";
    }
    s += &format!(" --keep {}", t.keep);
    if let Some(log) = &t.log {
        s += &format!(" --log {}", quote(log));
    }
    format!("{s} -- {}", quote(&t.inner))
}

fn slugify(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    let s: String = s.chars().take(40).collect();
    if s.is_empty() { "job".into() } else { s.trim_end_matches('-').to_string() }
}

/// A slug no other line in the crontab uses.
fn unique_slug(lines: &[String], base: &str) -> String {
    let used: Vec<String> = lines
        .iter()
        .filter_map(|l| crate::parse_cron_line(l.trim_start_matches(PAUSED), false))
        .filter_map(|(_, _, c)| parse_tracking(&c).map(|t| t.slug))
        .collect();
    let mut slug = base.to_string();
    let mut n = 2;
    while used.contains(&slug) {
        slug = format!("{base}-{n}");
        n += 1;
    }
    slug
}

fn check_one_line(parts: &[&str]) -> Result<(), String> {
    if parts.iter().any(|s| s.contains(['\n', '\r'])) {
        return Err("Each value must be on one line.".into());
    }
    Ok(())
}

/// Add a job from the builder. Returns its 1-based line number.
#[tauri::command]
pub fn add_job(expr: String, command: String, name: String, track: bool, keep: u32, notify: bool) -> Result<usize, String> {
    let (expr, command, name) = (expr.trim(), command.trim(), name.trim().replace('"', ""));
    if expr.is_empty() || command.is_empty() {
        return Err("Enter both a schedule and a command.".into());
    }
    check_one_line(&[expr, command, &name])?;
    let mut added = 0;
    edit(&format!("Before adding {name}"), |lines| {
        let cmd = if track {
            let slug = unique_slug(lines, &slugify(&name));
            tracked_command(&Tracking { slug, notify, keep, log: None, inner: command.to_string() })
        } else {
            command.to_string()
        };
        lines.push(format!("{NAME_TAG}name=\"{name}\""));
        lines.push(format!("{expr} {cmd}"));
        added = lines.len();
        Ok(())
    })?;
    Ok(added)
}

/// Wrap an existing job with the runner. Its own `>> file` output keeps working (see `--log`).
#[tauri::command]
pub fn track_job(line: usize, expected: String, notify: bool, keep: u32) -> Result<(), String> {
    let (expr, _, cmd) = crate::parse_cron_line(expected.trim_start_matches(PAUSED), false).ok_or(CHANGED)?;
    if parse_tracking(&cmd).is_some() {
        return Err("This job is already tracked.".into());
    }
    let name = crate::job_name(&cmd);
    edit(&format!("Before tracking {name}"), |lines| {
        let i = locate(lines, line, &expected)?;
        let slug = unique_slug(lines, &slugify(&name));
        let wrapped = tracked_command(&Tracking { slug, notify, keep, log: crate::log_file(&cmd), inner: cmd.clone() });
        let prefix = if expected.starts_with(PAUSED) { PAUSED } else { "" };
        lines[i] = format!("{prefix}{expr} {wrapped}");
        Ok(())
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    start: i64,
    end: Option<i64>,  // None while still running
    code: Option<i32>,
}

/// Recorded runs for a tracked job, newest first.
#[tauri::command]
pub fn list_runs(slug: String) -> Result<Vec<RunInfo>, String> {
    let dir = runs_dir(&slug)?;
    let mut runs: Vec<RunInfo> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok()?.strip_suffix(".log")?.parse::<i64>().ok())
        .map(|start| {
            let meta: Option<serde_json::Value> =
                fs::read_to_string(dir.join(format!("{start}.json"))).ok().and_then(|t| serde_json::from_str(&t).ok());
            RunInfo {
                start,
                end: meta.as_ref().and_then(|m| m["end"].as_i64()),
                code: meta.as_ref().and_then(|m| m["code"].as_i64()).map(|c| c as i32),
            }
        })
        .collect();
    runs.sort_unstable_by(|a, b| b.start.cmp(&a.start));
    runs.truncate(300);
    Ok(runs)
}

/// The log of one run (last 512 KB).
#[tauri::command]
pub fn read_run(slug: String, start: i64) -> Result<String, String> {
    read_tail(&runs_dir(&slug)?.join(format!("{start}.log")), RUN_LOG_CAP)
}

/// A whole log file for the viewer (last 512 KB).
#[tauri::command]
pub fn read_log(path: String) -> Result<String, String> {
    read_tail(std::path::Path::new(&path), RUN_LOG_CAP)
}

fn read_tail(path: &std::path::Path, cap: u64) -> Result<String, String> {
    use std::io::{Seek, SeekFrom};
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(cap))).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    // drop a partial first line when we started mid-file
    Ok(if len > cap { text.split_once('\n').map(|x| x.1.to_string()).unwrap_or(text) } else { text })
}

#[derive(Serialize)]
pub struct CleanupPreview {
    files: u64,
    bytes: u64,
}

/// What a "clean up old files" job would delete right now.
#[tauri::command]
pub fn preview_cleanup(folder: String, pattern: String, days: u32) -> Result<CleanupPreview, String> {
    let folder = match folder.trim().strip_prefix("~") {
        Some(rest) => format!("{}{rest}", home()),
        None => folder.trim().to_string(),
    };
    if !std::path::Path::new(&folder).is_dir() {
        return Err(format!("{folder} is not a folder."));
    }
    let pattern = if pattern.trim().is_empty() { "*".to_string() } else { pattern.trim().to_string() };
    let out = Command::new("find")
        .args([folder.as_str(), "-type", "f", "-name", &pattern, "-mtime", &format!("+{days}"), "-printf", "%s\n"])
        .output()
        .map_err(|e| e.to_string())?;
    let sizes: Vec<u64> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.parse().ok()).collect();
    Ok(CleanupPreview { files: sizes.len() as u64, bytes: sizes.iter().sum() })
}

#[cfg(test)]
mod tracking_tests {
    use super::*;

    #[test]
    fn wrap_round_trip() {
        let t = Tracking { slug: "back-up".into(), notify: true, keep: 14, log: Some("/l/x.log".into()),
            inner: r#"cd ~/p && tar czf "b-$(date +\%F).tgz" . >> /l/x.log 2>&1; echo 'it''s'"#.into() };
        let line = tracked_command(&t);
        assert!(line.starts_with("$HOME/.local/bin/crondeck-run back-up --notify --keep 14 --log '/l/x.log' -- '"));
        assert_eq!(parse_tracking(&line), Some(t));
        let plain = Tracking { slug: "a".into(), notify: false, keep: 30, log: None, inner: "echo hi".into() };
        assert_eq!(parse_tracking(&tracked_command(&plain)), Some(plain));
        assert_eq!(parse_tracking("/x/job.sh >> /l 2>&1"), None);
    }

    #[test]
    fn wrapped_command_runs_through_the_shell() {
        // the inner command must reach the runner as ONE argument, operators included
        let t = Tracking { slug: "s".into(), notify: false, keep: 30, log: None, inner: "echo a && echo 'b c' | tr b B".into() };
        let words = split_words(&tracked_command(&t)).unwrap();
        assert_eq!(words.last().unwrap(), "echo a && echo 'b c' | tr b B");
    }

    /// Whole write path against a fake `crontab` (first on PATH) and a temp HOME. Never touches the real crontab.
    #[test]
    fn end_to_end_with_fake_crontab() {
        let tmp = std::env::temp_dir().join(format!("crondeck-e2e-{}", std::process::id()));
        let bin = tmp.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let tab = tmp.join("crontab.txt");
        fs::write(bin.join("crontab"), r#"#!/bin/sh
f="$FAKE_CRONTAB"
case "$1" in
  -l) [ -f "$f" ] && cat "$f" || { echo "no crontab for tester" >&2; exit 1; } ;;
  -) cat > "$f.new"; if grep -q '^61 ' "$f.new"; then echo '"-":0: bad minute' >&2; exit 1; fi; mv "$f.new" "$f" ;;
esac
"#).unwrap();
        fs::set_permissions(bin.join("crontab"), fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()));
        std::env::set_var("HOME", &tmp);
        std::env::set_var("XDG_DATA_HOME", tmp.join(".local/share"));
        std::env::set_var("FAKE_CRONTAB", &tab);
        fs::write(&tab, "# keep me\nPATH=/usr/bin:/bin\n0 * * * * /x/plain.sh >> /tmp/plain.log 2>&1\n").unwrap();
        ensure_runner().unwrap();

        // add a tracked job from the builder
        let line = add_job("*/5 * * * *".into(), "echo 'hello from cron'; echo bad >&2; exit 3".into(), "Say hello".into(), true, 14, false).unwrap();
        let text = fs::read_to_string(&tab).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(line, 5);
        assert_eq!(lines[3], "# crondeck: name=\"Say hello\"");
        assert!(lines[4].starts_with("*/5 * * * * $HOME/.local/bin/crondeck-run say-hello --keep 14 -- '"));
        assert!(text.starts_with("# keep me\nPATH=/usr/bin:/bin\n0 * * * * /x/plain.sh"), "other lines untouched");

        // cron would run the line through sh: do the same, then read the recorded run
        let (_, _, cron_cmd) = crate::parse_cron_line(lines[4], false).unwrap();
        let r = run_blocking(&cron_cmd).unwrap();
        assert_eq!(r.code, Some(3));
        let runs = list_runs("say-hello".into()).unwrap();
        assert_eq!((runs.len(), runs[0].code), (1, Some(3)));
        assert_eq!(read_run("say-hello".into(), runs[0].start).unwrap(), "hello from cron\nbad\n");

        // track the existing job: wrapper added, its own log file kept via --log
        track_job(3, lines[2].to_string(), true, 30).unwrap();
        let tracked = fs::read_to_string(&tab).unwrap().lines().nth(2).unwrap().to_string();
        assert_eq!(tracked, "0 * * * * $HOME/.local/bin/crondeck-run plain --notify --keep 30 --log '/tmp/plain.log' -- '/x/plain.sh >> /tmp/plain.log 2>&1'");

        // editing a tracked job keeps the wrapper around the new command
        save_job(Some(3), Some(tracked.clone()), "15 * * * *".into(), "/x/plain.sh --fast".into()).unwrap();
        let edited = fs::read_to_string(&tab).unwrap().lines().nth(2).unwrap().to_string();
        assert!(edited.starts_with("15 * * * * $HOME/.local/bin/crondeck-run plain --notify") && edited.ends_with("-- '/x/plain.sh --fast'"));

        // a stale line is refused; a schedule cron rejects changes nothing
        assert!(save_job(Some(3), Some(tracked), "0 * * * *".into(), "x".into()).unwrap_err().starts_with("CHANGED"));
        let before = fs::read_to_string(&tab).unwrap();
        assert!(save_job(None, None, "61 * * * *".into(), "echo x".into()).unwrap_err().contains("bad minute"));
        assert_eq!(fs::read_to_string(&tab).unwrap(), before);

        // delete removes the job and its name comment
        delete_job(5, before.lines().nth(4).unwrap().to_string()).unwrap();
        assert_eq!(fs::read_to_string(&tab).unwrap().lines().count(), 3);
        assert!(list_backups().len() >= 4, "a backup before every change");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn slugs() {
        assert_eq!(slugify("Back up workspace!"), "back-up-workspace");
        assert_eq!(slugify("***"), "job");
        let lines = vec![format!("0 * * * * {}", tracked_command(&Tracking { slug: "x".into(), notify: false, keep: 30, log: None, inner: "true".into() }))];
        assert_eq!(unique_slug(&lines, "x"), "x-2");
        assert_eq!(unique_slug(&lines, "y"), "y");
    }
}
