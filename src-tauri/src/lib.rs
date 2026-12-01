use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::process::Command;

mod manage;

/// One scheduled job from any source. Only "user" jobs are editable (see manage.rs).
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    id: String,
    source: &'static str, // "user" | "system" | "timer"
    file: String,
    user: String,
    name: String,
    command: String,
    expr: Option<String>,  // cron schedule; next runs are computed in the UI
    spec: Option<String>,  // systemd schedule text
    starts: Vec<i64>,      // recent start times, ms since epoch, oldest first
    next: Option<i64>,     // timers: next elapse
    today: Vec<i64>,       // timers: calendar elapses for today
    result: Option<String>, // timers: systemd Result= of the last run
    exit_code: Option<i32>,
    log_file: Option<String>,
    line: Option<usize>, // user crontab: 1-based line number, for edits
    raw: Option<String>, // user crontab: the exact line, so edits can detect outside changes
    paused: bool,
    cron_command: String, // the command exactly as cron runs it (wrapper included)
    tracking: Option<manage::Tracking>, // set when the job runs through crondeck-run
}

fn run(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn is_env(line: &str) -> bool {
    let Some((key, _)) = line.split_once('=') else { return false };
    let key = key.trim();
    !key.is_empty()
        && !key.starts_with(|c: char| c.is_ascii_digit())
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Splits a crontab line into (schedule, user, command). System files carry a user column.
fn parse_cron_line(line: &str, system: bool) -> Option<(String, Option<String>, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || is_env(line) {
        return None;
    }
    let fields = if line.starts_with('@') { 1 } else { 5 } + system as usize;
    let mut rest = line;
    let mut sched = Vec::new();
    for _ in 0..fields {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        sched.push(&rest[..end]);
        rest = &rest[end..];
    }
    let user = if system { Some(sched.pop()?.to_string()) } else { None };
    let cmd = rest.trim();
    (!cmd.is_empty()).then(|| (sched.join(" "), user, cmd.to_string()))
}

/// Human handle for a command: the last path-like token before any redirect, minus script extension.
fn job_name(cmd: &str) -> String {
    let mut name = None;
    for t in cmd.split_whitespace() {
        if t.contains('>') {
            break;
        }
        let t = t.trim_end_matches([';', ')', '"', '\'']);
        if let Some((_, base)) = t.rsplit_once('/') {
            if !base.is_empty() {
                name = Some(base);
            }
        }
    }
    let name = name.unwrap_or_else(|| cmd.split_whitespace().next().unwrap_or(cmd));
    match name.rsplit_once('.') {
        Some((stem, "sh" | "py" | "pl" | "rb" | "js")) if !stem.is_empty() => stem.to_string(),
        _ => name.to_string(),
    }
}

/// First file the command's stdout is redirected to, if any (`>> /path/log`).
fn log_file(cmd: &str) -> Option<String> {
    let toks: Vec<&str> = cmd.split_whitespace().collect();
    for (i, t) in toks.iter().enumerate() {
        let t = t.trim_start_matches('1');
        let Some(p) = t.strip_prefix(">>").or_else(|| t.strip_prefix('>')) else { continue };
        let p = if p.is_empty() { toks.get(i + 1).copied()? } else { p };
        let p = match p.strip_prefix("~/") {
            Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
            None => p.to_string(),
        };
        if p.starts_with('/') && p != "/dev/null" {
            return Some(p);
        }
    }
    None
}

/// (user, command) -> start times, from cron's "CMD (...)" journal lines over the last 7 days.
fn journal_starts() -> HashMap<(String, String), Vec<i64>> {
    let out = run("journalctl", &["-t", "CRON", "--since=-7d", "-o", "short-unix", "--no-pager"]);
    let mut map: HashMap<(String, String), Vec<i64>> = HashMap::new();
    for line in out.lines() {
        let Some((ts, rest)) = line.split_once(' ') else { continue };
        let Some((_, msg)) = rest.split_once("]: ") else { continue };
        let Some((user, cmd)) = msg.strip_prefix('(').and_then(|m| m.split_once(") CMD (")) else { continue };
        let cmd = cmd.strip_suffix(')').unwrap_or(cmd);
        let Ok(secs) = ts.parse::<f64>() else { continue };
        map.entry((user.into(), cmd.into())).or_default().push((secs * 1000.0) as i64);
    }
    map
}

fn cron_jobs(text: &str, file: &str, system: bool, me: &str, starts: &HashMap<(String, String), Vec<i64>>) -> Vec<Job> {
    let file_base = file.rsplit('/').next().unwrap_or(file);
    let lines: Vec<&str> = text.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, &raw)| {
            let paused_rest = (!system).then(|| raw.strip_prefix(manage::PAUSED)).flatten();
            let (expr, user, cron_command) = parse_cron_line(paused_rest.unwrap_or(raw), system)?;
            let user = user.unwrap_or_else(|| me.to_string());
            let mut s = starts.get(&(user.clone(), cron_command.clone())).cloned().unwrap_or_default();
            s.sort_unstable();
            let tracking = (!system).then(|| manage::parse_tracking(&cron_command)).flatten();
            let command = tracking.as_ref().map_or_else(|| cron_command.clone(), |t| t.inner.clone());
            let title = i
                .checked_sub(1)
                .and_then(|p| lines[p].strip_prefix(manage::NAME_TAG)?.strip_prefix("name=\"")?.strip_suffix('"'))
                .filter(|_| !system);
            // ponytail: cron.d files are named after their package, which beats a guessed name
            let name = match title {
                Some(t) => t.to_string(),
                None if system && file != "/etc/crontab" => file_base.to_string(),
                None => job_name(&command),
            };
            Some(Job {
                id: format!("{file}:{}", i + 1),
                source: if system { "system" } else { "user" },
                file: file.to_string(),
                log_file: tracking.as_ref().and_then(|t| t.log.clone()).or_else(|| log_file(&command)),
                cron_command,
                tracking,
                expr: Some(expr),
                starts: s,
                line: (!system).then_some(i + 1),
                raw: (!system).then(|| raw.to_string()),
                paused: paused_rest.is_some(),
                user,
                name,
                command,
                ..Default::default()
            })
        })
        .collect()
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// "Tue 2026-12-01 07:40:00 UTC" -> ms since epoch.
fn parse_utc(s: &str) -> Option<i64> {
    let mut it = s.split_whitespace().skip(1);
    let d: Vec<i64> = it.next()?.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let t: Vec<i64> = it.next()?.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    Some((days_from_civil(d[0], d[1], d[2]) * 86_400 + t[0] * 3600 + t[1] * 60 + t[2]) * 1000)
}

/// Calendar elapses for the day starting at `day_start` (local midnight, ms).
// ponytail: capped at 300 elapses a day; a per-minute timer shows only its first 5 hours
fn calendar_today(specs: &[String], day_start: i64) -> Vec<i64> {
    if specs.is_empty() {
        return vec![];
    }
    let base = format!("--base-time=@{}", day_start / 1000 - 1);
    let mut args = vec!["calendar", "--iterations=300", base.as_str()];
    args.extend(specs.iter().map(String::as_str));
    let out = run("systemd-analyze", &args);
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    let mut v: Vec<i64> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("Next elapse:") || l.starts_with("Iteration #"))
        .filter_map(|(i, l)| {
            // non-UTC machines print the UTC form on the following line
            let src = lines.get(i + 1).filter(|n| n.starts_with("(in UTC):")).unwrap_or(l);
            parse_utc(src.split_once(": ")?.1)
        })
        .filter(|&ms| ms < day_start + 86_400_000)
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// `systemctl show` for many units -> Id -> list of (key, value).
fn show(scope: &[&str], units: &[&str], props: &str) -> HashMap<String, Vec<(String, String)>> {
    if units.is_empty() {
        return HashMap::new();
    }
    let mut args = scope.to_vec();
    args.extend(["show", "-p", props]);
    args.extend(units);
    run("systemctl", &args)
        .split("\n\n")
        .filter_map(|block| {
            let kv: Vec<(String, String)> = block
                .lines()
                .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
                .collect();
            let id = kv.iter().find(|(k, _)| k == "Id")?.1.clone();
            Some((id, kv))
        })
        .collect()
}

fn prop<'a>(kv: Option<&'a Vec<(String, String)>>, key: &str) -> Option<&'a str> {
    kv?.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

fn timer_jobs(user_scope: bool, me: &str, day_start: i64) -> Vec<Job> {
    let scope: &[&str] = if user_scope { &["--user"] } else { &[] };
    let mut args = scope.to_vec();
    args.extend(["list-timers", "--all", "-o", "json", "--no-pager"]);
    let list: Vec<serde_json::Value> = serde_json::from_str(&run("systemctl", &args)).unwrap_or_default();
    let units: Vec<&str> = list.iter().filter_map(|t| t["unit"].as_str()).collect();
    let services: Vec<&str> = list.iter().filter_map(|t| t["activates"].as_str()).collect();
    let tprops = show(scope, &units, "Id,TimersCalendar,TimersMonotonic,FragmentPath");
    let sprops = show(scope, &services, "Id,Result,ExecMainStatus,User");
    let usec_to_ms = |v: &serde_json::Value| v.as_i64().filter(|&x| x > 0).map(|x| x / 1000);

    list.iter()
        .filter_map(|t| {
            let unit = t["unit"].as_str()?;
            let svc = t["activates"].as_str().unwrap_or_default();
            let tp = tprops.get(unit);
            let sp = sprops.get(svc);
            let mut calendars = vec![];
            let mut spec = vec![];
            for (k, v) in tp.into_iter().flatten() {
                // value looks like "{ OnCalendar=*-*-* 07..23:30:00 ; next_elapse=... }"
                let Some(inner) = v.strip_prefix("{ ").and_then(|v| v.split(" ;").next()) else { continue };
                if k == "TimersCalendar" {
                    calendars.push(inner.trim_start_matches("OnCalendar=").to_string());
                }
                spec.push(inner.replace("USec=", "Sec="));
            }
            let last = usec_to_ms(&t["last"]);
            Some(Job {
                id: format!("timer:{}:{unit}", if user_scope { "user" } else { "system" }),
                source: "timer",
                file: prop(tp, "FragmentPath").unwrap_or_default().to_string(),
                user: prop(sp, "User").map(str::to_string).unwrap_or_else(|| if user_scope { me.into() } else { "root".into() }),
                name: unit.trim_end_matches(".timer").to_string(),
                command: svc.to_string(),
                spec: Some(spec.join("  ·  ")),
                starts: last.into_iter().collect(),
                next: usec_to_ms(&t["next"]),
                today: calendar_today(&calendars, day_start),
                result: last.and(prop(sp, "Result").map(str::to_string)),
                exit_code: last.and(prop(sp, "ExecMainStatus").and_then(|v| v.parse().ok())),
                ..Default::default()
            })
        })
        .collect()
}

/// Every job on this machine. `day_start` is local midnight in ms (the UI owns the timezone).
#[tauri::command]
fn load_jobs(day_start: i64) -> Vec<Job> {
    let me = std::env::var("USER").unwrap_or_default();
    let starts = journal_starts();
    let mut jobs = cron_jobs(&manage::read_crontab().unwrap_or_default(), "crontab -l", false, &me, &starts);
    jobs.extend(cron_jobs(&fs::read_to_string("/etc/crontab").unwrap_or_default(), "/etc/crontab", true, &me, &starts));
    let mut cron_d: Vec<_> = fs::read_dir("/etc/cron.d").into_iter().flatten().flatten().map(|e| e.path()).collect();
    cron_d.sort();
    for path in cron_d {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(".");
        // cron skips files whose names contain dots or end in ~
        if name.contains('.') || name.ends_with('~') {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        jobs.extend(cron_jobs(&text, &path.to_string_lossy(), true, &me, &starts));
    }
    jobs.extend(timer_jobs(false, &me, day_start));
    jobs.extend(timer_jobs(true, &me, day_start));
    jobs
}

/// Last 40 lines of a log file, reading at most the final 16 KB.
#[tauri::command]
fn log_tail(path: String) -> Result<String, String> {
    let mut f = fs::File::open(&path).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(16 * 1024))).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<&str> = text.lines().collect();
    Ok(lines[lines.len().saturating_sub(40)..].join("\n"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run_app() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|_| {
            if let Err(e) = manage::ensure_runner() {
                eprintln!("crondeck: could not install ~/.local/bin/crondeck-run: {e}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_jobs,
            log_tail,
            manage::save_job,
            manage::set_paused,
            manage::delete_job,
            manage::run_job,
            manage::list_backups,
            manage::restore_backup,
            manage::add_job,
            manage::track_job,
            manage::list_runs,
            manage::read_run,
            manage::read_log,
            manage::preview_cleanup
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_crontab_lines() {
        assert_eq!(parse_cron_line("SHELL=/bin/sh", true), None);
        assert_eq!(parse_cron_line("# 0 * * * * x", false), None);
        assert_eq!(
            parse_cron_line("17 *\t* * *\troot\tcd / && run-parts --report /etc/cron.hourly", true),
            Some(("17 * * * *".into(), Some("root".into()), "cd / && run-parts --report /etc/cron.hourly".into()))
        );
        assert_eq!(parse_cron_line("@reboot  ~/bin/start.sh", false), Some(("@reboot".into(), None, "~/bin/start.sh".into())));
        let (e, _, c) = parse_cron_line("5 20 * * 1-5 DISPLAY=:0 /x/y.py >> /l.log 2>&1", false).unwrap();
        assert_eq!((e.as_str(), c.as_str()), ("5 20 * * 1-5", "DISPLAY=:0 /x/y.py >> /l.log 2>&1"));
    }

    #[test]
    fn names_and_logs() {
        assert_eq!(job_name("/home/u/scripts/price_alerts.sh >> /var/log/p.log 2>&1"), "price_alerts");
        assert_eq!(job_name("test -x /usr/sbin/anacron || { cd / && run-parts --report /etc/cron.daily; }"), "cron.daily");
        assert_eq!(job_name("DISPLAY=:0 DBUS=unix:path=/run/user/$(id -u)/bus /w/cluckify-timesheet.py >> /c.log"), "cluckify-timesheet");
        assert_eq!(log_file("/a.sh >> /var/log/a.log 2>&1").as_deref(), Some("/var/log/a.log"));
        assert_eq!(log_file("/a.sh >/dev/null 2>&1"), None);
        assert_eq!(log_file("/a.sh 1>/tmp/x.log"), Some("/tmp/x.log".into()));
    }

    #[test]
    fn reads_named_tracked_paused_jobs() {
        let t = manage::Tracking { slug: "back-up".into(), notify: false, keep: 30, log: None, inner: "rsync -a ~/w/ /b/".into() };
        let text = format!("# crondeck: name=\"Back up workspace\"\n#crondeck:paused 0 2 * * * {}\n0 * * * * /x/plain.sh\n", manage::tracked_command(&t));
        let jobs = cron_jobs(&text, "crontab -l", false, "me", &HashMap::new());
        assert_eq!(jobs.len(), 2);
        let (a, b) = (&jobs[0], &jobs[1]);
        assert_eq!((a.name.as_str(), a.command.as_str(), a.paused, a.line), ("Back up workspace", "rsync -a ~/w/ /b/", true, Some(2)));
        assert_eq!(a.tracking.as_ref().map(|t| t.slug.as_str()), Some("back-up"));
        assert!(a.cron_command.contains("crondeck-run back-up"));
        assert_eq!((b.name.as_str(), b.tracking.is_none(), b.line), ("plain", true, Some(3)));
    }

    #[test]
    fn parses_utc_timestamps() {
        assert_eq!(parse_utc("Tue 2026-12-01 07:40:00 UTC"), Some(1_796_110_800_000));
        assert_eq!(parse_utc("Thu 1970-01-01 00:00:00 UTC"), Some(0));
    }
}
