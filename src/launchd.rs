//! launchd jobs: the plists in the agents folder, `launchctl list`, and the optional
//! extras from the config file: a run ledger, "missed" rules, outcome logs and
//! heartbeat logs.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, Duration, Timelike, Utc};
use serde::Deserialize;
use serde_json::Value;

use crate::config::{self, HeartbeatLog, JobRule, Missed, OutcomeLog};
use crate::model::{Job, Light, Source, json_str, parse_ts};
use crate::timefmt::{self, Zone};

pub struct Agent {
    pub label: String,
    pub args: Vec<String>,
    pub keep_alive: bool,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
}

#[must_use]
pub fn parse_agent(bytes: &[u8]) -> Option<Agent> {
    let v = plist::Value::from_reader(std::io::Cursor::new(bytes)).ok()?;
    let d = v.as_dictionary()?;
    let label = d.get("Label")?.as_string()?.to_string();
    let args = d
        .get("ProgramArguments")
        .and_then(|a| a.as_array())
        .map_or_default(|a| {
            a.iter()
                .filter_map(|x| x.as_string().map(String::from))
                .collect()
        });
    let keep_alive = match d.get("KeepAlive") {
        Some(plist::Value::Boolean(b)) => *b,
        Some(plist::Value::Dictionary(_)) => true,
        _ => false,
    };
    let s = |k: &str| d.get(k).and_then(|x| x.as_string()).map(String::from);
    Some(Agent {
        label,
        args,
        keep_alive,
        stdout: s("StandardOutPath"),
        stderr: s("StandardErrorPath"),
    })
}

/// The ledger name is the argument after the wrapper program, which can differ from the label.
#[must_use]
pub fn ledger_name(args: &[String], wrapper: &str) -> Option<String> {
    let suffix = format!("/{wrapper}");
    let i = args
        .iter()
        .position(|a| a == wrapper || a.ends_with(&suffix))?;
    args.get(i + 1).cloned()
}

/// True when the config shows this label: not excluded, and included when there is an include list.
#[must_use]
pub fn included(label: &str, cfg: &config::Launchd) -> bool {
    let starts = |ps: &[String]| ps.iter().any(|p| label.starts_with(p.as_str()));
    !starts(&cfg.exclude_prefixes)
        && (cfg.include_prefixes.is_empty() || starts(&cfg.include_prefixes))
}

/// The label without the include prefix that matches it.
#[must_use]
pub fn short_label<'a>(label: &'a str, include: &[String]) -> &'a str {
    include
        .iter()
        .find_map(|p| label.strip_prefix(p.as_str()))
        .unwrap_or(label)
}

fn find_rule<'a>(
    rules: &'a [JobRule],
    label: &str,
    ledger: Option<&str>,
    short: &str,
) -> Option<&'a JobRule> {
    rules
        .iter()
        .find(|r| r.name == label || r.name == short || Some(r.name.as_str()) == ledger)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchStatus {
    pub pid: Option<u32>,
    pub exit: Option<i32>,
}

#[must_use]
pub fn parse_launchctl_list(text: &str) -> HashMap<String, LaunchStatus> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let mut p = l.split('\t');
            let pid = p.next()?;
            let exit = p.next()?;
            let label = p.next()?;
            Some((
                label.to_string(),
                LaunchStatus {
                    pid: pid.parse().ok(),
                    exit: exit.parse().ok(),
                },
            ))
        })
        .collect()
}

#[derive(Deserialize, Clone, Debug)]
pub struct Run {
    pub job: String,
    pub start: String,
    pub result: String,
    #[serde(default)]
    pub reason: String,
}

impl Run {
    /// The fields the app knows, for the copy prompt. Other fields in the ledger line
    /// stay out, because a wrapper may log payloads there.
    #[must_use]
    pub fn summary(&self) -> String {
        match self.reason.as_str() {
            "" => format!("{} {} {}", self.start, self.job, self.result),
            r => format!("{} {} {}: {r}", self.start, self.job, self.result),
        }
    }
}

#[must_use]
pub fn parse_ledger(text: &str) -> Vec<Run> {
    text.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// A config value in hours. Values too large for a duration mean "never".
fn hours(n: i64) -> Duration {
    Duration::try_hours(n).unwrap_or(Duration::MAX)
}

/// The command for the copy prompt, with the value of any argument whose name looks
/// like a secret replaced by "<hidden>".
#[must_use]
pub fn command_line(args: &[String]) -> String {
    let secret = |a: &str| {
        let a = a.to_ascii_lowercase();
        a.starts_with('-')
            && [
                "token",
                "key",
                "secret",
                "password",
                "passwd",
                "auth",
                "credential",
            ]
            .iter()
            .any(|w| a.contains(w))
    };
    let mut out = Vec::with_capacity(args.len());
    let mut hide_next = false;
    for a in args {
        if hide_next {
            out.push("<hidden>".to_string());
            hide_next = false;
        } else if let Some((name, _)) = a.split_once('=').filter(|(n, _)| secret(n)) {
            out.push(format!("{name}=<hidden>"));
        } else {
            hide_next = secret(a);
            out.push(a.clone());
        }
    }
    out.join(" ")
}

/// The outcome word for a line that has no outcome field. It counts as yellow.
const UNKNOWN: &str = "unknown";

/// A job can exit 0 even when one of its sources only half worked. Look at the latest
/// line of each source inside the window: an outcome in `red` is red, one in `yellow`
/// is yellow. Returns the light, the status word and the reason.
#[must_use]
pub fn outcome_health(
    text: &str,
    o: &OutcomeLog,
    now: DateTime<Utc>,
) -> Option<(Light, String, String)> {
    struct Line {
        outcome: String,
        detail: String,
        at: DateTime<Utc>,
    }
    let mut latest: BTreeMap<String, Line> = BTreeMap::new();
    for l in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else {
            continue;
        };
        let field = |k: &str| json_str(v.get(k));
        let Some(at) = parse_ts(&field(&o.time_field)) else {
            continue;
        };
        if now - at > hours(o.window_hours) {
            continue;
        }
        let source = field(&o.source_field);
        if latest.get(&source).is_some_and(|prev| prev.at > at) {
            continue;
        }
        let outcome = field(&o.outcome_field);
        let line = Line {
            outcome: if outcome.is_empty() {
                UNKNOWN.to_string()
            } else {
                outcome
            },
            detail: field(&o.detail_field),
            at,
        };
        latest.insert(source, line);
    }
    if latest.is_empty() {
        return None;
    }
    let pick = |words: &[String]| -> (Option<String>, Vec<String>) {
        let hits: Vec<(&String, &Line)> = latest
            .iter()
            .filter(|(_, l)| words.contains(&l.outcome))
            .collect();
        let first = hits.first().map(|(_, l)| l.outcome.clone());
        let text = hits
            .iter()
            .map(|(s, l)| match l.detail.as_str() {
                "" => format!("{s} {}", l.outcome),
                d => format!("{s} {} ({d})", l.outcome),
            })
            .collect();
        (first, text)
    };
    let (red_word, red) = pick(&o.red);
    let yellow_words: Vec<String> = o.yellow.iter().cloned().chain([UNKNOWN.into()]).collect();
    let (yellow_word, yellow) = pick(&yellow_words);
    Some(match (red_word, yellow_word) {
        (Some(w), _) => (Light::Red, w, red.join("; ")),
        (None, Some(w)) => (Light::Yellow, w, yellow.join("; ")),
        _ => (
            Light::Green,
            "ok".into(),
            "every source ok on its latest run".into(),
        ),
    })
}

pub struct WatchCtx<'a> {
    pub now: DateTime<Utc>,
    pub zone: Zone,
    pub last_start: Option<DateTime<Utc>>,
    /// When the job was installed (the plist's mtime), used when the ledger has no run yet.
    pub installed: Option<DateTime<Utc>>,
    pub marker_exists: &'a dyn Fn(&Path) -> bool,
}

/// Fills {prev_iso_week} and {prev_month} with the period key.
fn fill(template: &str, key: &str) -> String {
    template
        .replace("{prev_iso_week}", key)
        .replace("{prev_month}", key)
}

/// The "missed" rule of one job. Days and hours are local to the configured zone.
#[must_use]
pub fn missed(rule: &Missed, c: &WatchCtx) -> Option<String> {
    let local = c.zone.naive(c.now);
    let dow = local.weekday().number_from_monday();
    let hour = local.hour();

    if let Some(max) = rule.max_age_hours {
        let age = match c.last_start.or(c.installed) {
            Some(t) => (c.now - t).num_hours(),
            None => i64::MAX,
        };
        let in_days = rule.weekdays.is_empty() || rule.weekdays.contains(&dow);
        let in_hours = rule
            .hours
            .is_none_or(|[from, to]| (from..=to).contains(&hour));
        if in_days && in_hours && age >= max {
            let why = rule
                .message
                .clone()
                .unwrap_or(format!("No run in the last {max} hours."));
            return Some(why);
        }
    }

    let template = rule.marker.as_deref()?;
    let (key, due) = if template.contains("{prev_iso_week}") {
        let monday = local.date() - Duration::days(i64::from(dow) - 1);
        let key = (monday - Duration::days(7)).format("%G-W%V").to_string();
        let day = rule.due_weekday.unwrap_or(1);
        (key, (dow == day && hour >= rule.due_hour) || dow > day)
    } else if template.contains("{prev_month}") {
        let first = local.date().with_day(1)?;
        let key = (first - Duration::days(1)).format("%Y-%m").to_string();
        let day = rule.due_day.unwrap_or(1);
        (
            key,
            local.day() > day || (local.day() == day && hour >= rule.due_hour),
        )
    } else {
        (String::new(), true)
    };
    let owed = rule.since.as_deref().is_none_or(|s| key.as_str() >= s);
    let path = config::expand(&fill(template, &key));
    if !due || !owed || (c.marker_exists)(&path) {
        return None;
    }
    Some(match &rule.message {
        Some(m) => fill(m, &key),
        None => format!(
            "Nothing delivered for {key}: {} is missing.",
            path.display()
        ),
    })
}

#[derive(Debug, Default, PartialEq)]
pub struct WatchRun {
    pub ts: Option<DateTime<Utc>>,
    pub problems: u32,
    pub lines: Vec<String>,
}

/// The last "<ts> <marker>N problem(s)" line of a heartbeat log, with the problem lines
/// logged by the same run.
#[must_use]
pub fn parse_heartbeat(text: &str, marker: &str) -> WatchRun {
    let mut last = WatchRun::default();
    let mut batch = Vec::new();
    for l in text.lines() {
        let Some((ts, rest)) = l.split_once(' ') else {
            continue;
        };
        if let Some(n) = rest.strip_prefix(marker) {
            last = WatchRun {
                ts: parse_ts(ts),
                problems: n
                    .split(' ')
                    .next()
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(0),
                lines: std::mem::take(&mut batch),
            };
        } else {
            batch.push(l.to_string());
        }
    }
    last
}

fn heartbeat_check(job: &mut Job, h: &HeartbeatLog, now: DateTime<Utc>) {
    let path = config::expand(&h.path);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let w = parse_heartbeat(&text, &h.summary_marker);
    job.last_run = w.ts;
    match w.ts {
        None => job.set(
            Light::Grey,
            "no data",
            format!("{} has no summary line yet", path.display()),
        ),
        Some(t) if now - t > hours(h.max_age_hours) => job.set(
            Light::Red,
            "missed",
            format!(
                "no check in {} h; the last was {}",
                h.max_age_hours,
                timefmt::both(t, now)
            ),
        ),
        Some(_) if w.problems > 0 => job.set(
            Light::Yellow,
            "problems",
            format!("{} problem(s): {}", w.problems, w.lines.join(" | ")),
        ),
        Some(_) => job.set(Light::Green, "ok", "0 problems on the last check"),
    }
    job.ledger_lines = w.lines;
}

/// `*` matches any run of characters.
fn wildcard(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let [first, mids @ .., last] = parts.as_slice() else {
        return pattern == name;
    };
    // Prefix first, then suffix from what is left, so the two can't overlap.
    let Some(mut rest) = name.strip_prefix(first).and_then(|r| r.strip_suffix(last)) else {
        return false;
    };
    for mid in mids {
        match rest.split_once(mid) {
            Some((_, after)) => rest = after,
            None => return false,
        }
    }
    true
}

/// Expands `~` and a `*` in the file name. A pattern that matches nothing gives nothing.
fn expand_log(pattern: &str) -> Vec<String> {
    let p = config::expand(pattern);
    let name = p
        .file_name()
        .map_or_default(|n| n.to_string_lossy().to_string());
    if !name.contains('*') {
        return vec![p.display().to_string()];
    }
    let dir = p.parent().map_or_default(Path::to_path_buf);
    let mut v: Vec<String> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| wildcard(&name, &e.file_name().to_string_lossy()))
        .map(|e| e.path().display().to_string())
        .collect();
    v.sort();
    v
}

fn mtime(p: &Path) -> Option<DateTime<Utc>> {
    std::fs::metadata(p)
        .ok()?
        .modified()
        .ok()
        .map(DateTime::<Utc>::from)
}

/// Shared state for every row.
pub struct State<'a> {
    pub now: DateTime<Utc>,
    pub zone: Zone,
    pub cfg: &'a config::Launchd,
    pub launchctl: &'a HashMap<String, LaunchStatus>,
    pub ledger: &'a [Run],
    pub marker_exists: &'a dyn Fn(&Path) -> bool,
}

impl State<'_> {
    fn ledger_cfg(&self) -> Option<&config::Ledger> {
        self.cfg.ledger.as_ref().filter(|l| !l.path.is_empty())
    }
}

#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one ordered list of light rules reads better than several helpers"
)]
pub fn job_for(
    agent: &Agent,
    plist_path: &str,
    installed: Option<DateTime<Utc>>,
    s: &State,
) -> Job {
    let ledger_cfg = s.ledger_cfg();
    let ledger = ledger_cfg.and_then(|l| ledger_name(&agent.args, &l.wrapper));
    let short = short_label(&agent.label, &s.cfg.include_prefixes);
    let rule = find_rule(&s.cfg.jobs, &agent.label, ledger.as_deref(), short);
    let name = rule
        .and_then(|r| r.display_name.clone())
        .or(ledger.clone())
        .unwrap_or(short.to_string());

    let mut job = Job::new(name, Source::Launchd);
    job.config_path = Some(plist_path.to_string());
    job.context.push(format!("launchd label: {}", agent.label));
    job.context
        .push(format!("Command: {}", command_line(&agent.args)));
    let status = s.launchctl.get(&agent.label).copied();
    match status {
        Some(st) => job.context.push(format!(
            "launchctl list: PID {}, last exit status {}",
            st.pid.map_or("-".into(), |p| p.to_string()),
            st.exit.map_or("-".into(), |e| e.to_string())
        )),
        None => job.context.push("launchctl list: label not loaded".into()),
    }
    job.log_paths.extend(agent.stdout.iter().cloned());
    job.log_paths.extend(agent.stderr.iter().cloned());
    if let Some(r) = rule {
        job.log_paths
            .extend(r.logs.iter().flat_map(|l| expand_log(l)));
        job.log_paths.extend(
            r.outcome_log
                .iter()
                .map(|o| config::expand(&o.path).display().to_string()),
        );
        job.log_paths.extend(
            r.heartbeat_log
                .iter()
                .map(|h| config::expand(&h.path).display().to_string()),
        );
    }
    if let (Some(l), Some(_)) = (ledger_cfg, &ledger) {
        job.log_paths
            .push(config::expand(&l.path).display().to_string());
    }

    let Some(status) = status else {
        job.set(
            Light::Red,
            "not loaded",
            "launchctl list doesn't show this label",
        );
        return job;
    };

    if agent.keep_alive {
        match status.pid {
            Some(pid) => job.set(
                Light::Green,
                "running",
                format!("KeepAlive service, PID {pid}"),
            ),
            None => job.set(Light::Red, "down", "KeepAlive service has no PID"),
        }
        return job;
    }

    if let Some(h) = rule.and_then(|r| r.heartbeat_log.as_ref()) {
        heartbeat_check(&mut job, h, s.now);
        return job;
    }

    let Some(lname) = ledger else {
        let no_ledger = match ledger_cfg {
            Some(l) => format!("not run through {}", l.wrapper),
            None => "no run ledger".to_string(),
        };
        match status.exit {
            Some(0) => job.set(Light::Grey, "no data", format!("{no_ledger}; last exit 0")),
            Some(e) => job.set(Light::Red, "failed", format!("last exit status {e}")),
            None => job.set(
                Light::Grey,
                "no data",
                format!("{no_ledger} and no exit status"),
            ),
        }
        return job;
    };

    let runs: Vec<&Run> = s.ledger.iter().filter(|r| r.job == lname).collect();
    job.ledger_lines = runs
        .iter()
        .rev()
        .take(10)
        .rev()
        .map(|r| r.summary())
        .collect();
    // The newest start, not the last line: two runs can finish out of order.
    let last = runs.iter().copied().max_by_key(|r| parse_ts(&r.start));
    job.last_run = last.and_then(|r| parse_ts(&r.start));

    let ctx = WatchCtx {
        now: s.now,
        zone: s.zone,
        last_start: job.last_run,
        installed,
        marker_exists: s.marker_exists,
    };
    let outcome_log = rule.and_then(|r| r.outcome_log.as_ref());
    if let Some(r) = last.filter(|r| r.result == "fail") {
        let why = if r.reason.is_empty() {
            "run failed"
        } else {
            &r.reason
        };
        job.set(Light::Red, "failed", why.to_string());
    } else if let Some(e) = status.exit.filter(|e| *e != 0) {
        // The wrapper passes the job's exit code to launchd, so this run failed even
        // if it never wrote a ledger line.
        job.set(
            Light::Red,
            "failed",
            format!("last exit status {e}; the run ledger has no line for that run"),
        );
    } else if let Some(why) = rule
        .and_then(|r| r.missed.as_ref())
        .and_then(|m| missed(m, &ctx))
    {
        job.set(Light::Red, "missed", why);
    } else if let Some(r) = last.filter(|r| r.result != "ok") {
        job.set(
            Light::Yellow,
            &r.result,
            format!("last run ended \"{}\" in the run ledger", r.result),
        );
    } else if let (Some(o), Some(_)) = (outcome_log, last) {
        let path = config::expand(&o.path);
        match std::fs::read_to_string(&path) {
            Err(e) => job.set(
                Light::Yellow,
                "no outcomes",
                format!("last run ok, but {} can't be read: {e}", path.display()),
            ),
            Ok(text) => match outcome_health(&text, o, s.now) {
                Some((light, word, why)) => job.set(light, &word, why),
                None => job.set(
                    Light::Green,
                    "ok",
                    format!("last run ok; no outcome lines in {} h", o.window_hours),
                ),
            },
        }
    } else if last.is_some() {
        job.set(Light::Green, "ok", "last run ok in the run ledger");
    } else {
        job.set(Light::Grey, "no data", "no run in the run ledger yet");
    }
    job
}

#[must_use]
pub fn collect(cfg: &config::Launchd, now: DateTime<Utc>, zone: Zone) -> Vec<Job> {
    let agents_dir = config::expand(&cfg.agents_dir);
    let mut plists: Vec<PathBuf> = std::fs::read_dir(&agents_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "plist"))
        .collect();
    plists.sort();

    let launchctl_out = std::process::Command::new("/bin/launchctl")
        .arg("list")
        .output()
        .map_or_default(|o| String::from_utf8_lossy(&o.stdout).to_string());
    let launchctl = parse_launchctl_list(&launchctl_out);
    let ledger = cfg
        .ledger
        .as_ref()
        .filter(|l| !l.path.is_empty())
        .map_or_default(|l| {
            parse_ledger(&std::fs::read_to_string(config::expand(&l.path)).unwrap_or_default())
        });
    let exists = |p: &Path| p.exists();
    let state = State {
        now,
        zone,
        cfg,
        launchctl: &launchctl,
        ledger: &ledger,
        marker_exists: &exists,
    };

    plists
        .iter()
        .filter_map(|p| {
            let agent = parse_agent(&std::fs::read(p).ok()?)?;
            if !included(&agent.label, cfg) {
                return None;
            }
            Some(job_for(&agent, &p.display().to_string(), mtime(p), &state))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKUP: &[u8] = include_bytes!("../tests/fixtures/backup-daily.plist");
    const REMOTE: &[u8] = include_bytes!("../tests/fixtures/remote-control.plist");
    const LEDGER: &str = include_str!("../tests/fixtures/runs.jsonl");
    const AUDIT: &str = include_str!("../tests/fixtures/audit.jsonl");
    const LAUNCHCTL: &str = include_str!("../tests/fixtures/launchctl-list.txt");
    const WATCH: &str = include_str!("../tests/fixtures/watch.log");

    fn ts(s: &str) -> DateTime<Utc> {
        parse_ts(s).unwrap()
    }

    fn london() -> Zone {
        Zone::from_config(Some("Europe/London")).unwrap()
    }

    fn fixture(name: &str) -> String {
        format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// The config that reproduces the rules the app had before they moved to the file.
    fn rules() -> config::Launchd {
        let text = format!(
            r#"
            [launchd]
            include_prefixes = ["com.example."]
            ledger = {{ path = "/nonexistent/runs.jsonl", wrapper = "job-run" }}

            [[launchd.jobs]]
            name = "backup"
            logs = ["/nonexistent/backup/*.log", "~/notes.txt"]
            missed = {{ max_age_hours = 26 }}

            [[launchd.jobs]]
            name = "inbox-sync"
            display_name = "Inbox sync"
            missed = {{ max_age_hours = 2, weekdays = [1, 2, 3, 4, 5], hours = [10, 19] }}
            outcome_log = {{ path = "{audit}" }}

            [[launchd.jobs]]
            name = "weekly-report"
            missed = {{ marker = "/m/weekly-report/.sent-{{prev_iso_week}}", due_weekday = 4, due_hour = 12 }}

            [[launchd.jobs]]
            name = "monthly-review"
            missed = {{ marker = "/m/monthly-review/.sent-{{prev_month}}", due_day = 8, since = "2026-12", message = "The review for {{prev_month}} wasn't delivered." }}

            [[launchd.jobs]]
            name = "job-watch"
            heartbeat_log = {{ path = "{watch}" }}
            "#,
            audit = fixture("audit.jsonl"),
            watch = fixture("watch.log"),
        );
        config::parse(&text).unwrap().launchd
    }

    fn rule(name: &str) -> Missed {
        rules()
            .jobs
            .into_iter()
            .find(|j| j.name == name)
            .unwrap()
            .missed
            .unwrap()
    }

    #[test]
    fn plist_and_ledger_name() {
        let a = parse_agent(BACKUP).unwrap();
        assert_eq!(a.label, "com.example.backup-daily");
        assert_eq!(ledger_name(&a.args, "job-run").as_deref(), Some("backup"));
        assert_eq!(ledger_name(&a.args, "other-wrapper"), None);
        assert!(!a.keep_alive);
        assert!(a.stdout.unwrap().ends_with("backup-daily.out.log"));
        let r = parse_agent(REMOTE).unwrap();
        assert!(r.keep_alive);
        assert_eq!(ledger_name(&r.args, "job-run"), None);
    }

    #[test]
    fn label_filters() {
        let defaults = config::Launchd::default();
        assert!(included("com.example.backup", &defaults));
        assert!(included("org.other.thing", &defaults));
        assert!(!included("com.apple.knowledgeconstructiond", &defaults));
        let only = rules();
        assert!(included("com.example.backup", &only));
        assert!(!included("org.other.thing", &only));
        assert_eq!(
            short_label("com.example.backup", &only.include_prefixes),
            "backup"
        );
        assert_eq!(
            short_label("org.other.thing", &only.include_prefixes),
            "org.other.thing"
        );
    }

    #[test]
    fn launchctl_list() {
        let m = parse_launchctl_list(LAUNCHCTL);
        assert_eq!(m["com.example.remote-control"].pid, Some(57026));
        assert_eq!(m["com.example.backup-daily"].pid, None);
        assert_eq!(m["com.example.backup-daily"].exit, Some(0));
        assert_eq!(m["com.apple.knowledgeconstructiond"].exit, Some(-9));
    }

    #[test]
    fn ledger_lines() {
        let runs = parse_ledger(LEDGER);
        assert_eq!(runs.len(), 6);
        assert_eq!(runs.last().unwrap().job, "inbox-sync");
        assert!(
            runs.iter()
                .any(|r| r.result == "fail" && r.reason == "exit 1")
        );
    }

    fn outcome_rule() -> OutcomeLog {
        OutcomeLog::default()
    }

    #[test]
    fn outcome_partial_is_yellow() {
        let (light, word, why) =
            outcome_health(AUDIT, &outcome_rule(), ts("2026-12-31T08:20:00Z")).unwrap();
        assert_eq!((light, word.as_str()), (Light::Yellow, "partial"));
        assert!(
            why.contains("inbox partial (read incomplete, cursor not moved)"),
            "{why}"
        );
        // calendar went partial, then ok: its latest run counts, so it isn't listed.
        assert!(!why.contains("calendar"));
    }

    #[test]
    fn outcome_old_lines_ignored() {
        assert_eq!(
            outcome_health(AUDIT, &outcome_rule(), ts("2027-01-05T08:00:00Z")),
            None
        );
    }

    #[test]
    fn outcome_failed_is_red() {
        let line = r#"{"ts": "2026-12-31T09:00:00Z", "run": "mail-x", "system": "mail", "outcome": "failed", "detail": "token expired"}"#;
        let (light, word, why) =
            outcome_health(line, &outcome_rule(), ts("2026-12-31T09:10:00Z")).unwrap();
        assert_eq!((light, word.as_str()), (Light::Red, "failed"));
        assert_eq!(why, "mail failed (token expired)");
    }

    #[test]
    fn outcome_fields_and_words_from_config() {
        let o = OutcomeLog {
            time_field: "at".into(),
            source_field: "feed".into(),
            outcome_field: "state".into(),
            detail_field: "note".into(),
            window_hours: 1,
            yellow: vec!["slow".into()],
            red: vec!["broken".into(), "gone".into()],
            ..OutcomeLog::default()
        };
        let text = "{\"at\":\"2026-12-31T09:00:00Z\",\"feed\":\"a\",\"state\":\"slow\"}\n{\"at\":\"2026-12-31T09:05:00Z\",\"feed\":\"b\",\"state\":\"ok\"}";
        let (light, word, why) = outcome_health(text, &o, ts("2026-12-31T09:10:00Z")).unwrap();
        assert_eq!(
            (light, word.as_str(), why.as_str()),
            (Light::Yellow, "slow", "a slow")
        );
        // Two hours later both lines are outside the one-hour window.
        assert_eq!(outcome_health(text, &o, ts("2026-12-31T11:10:00Z")), None);
    }

    fn ctx<'a>(now: &str, last: Option<&str>, exists: &'a dyn Fn(&Path) -> bool) -> WatchCtx<'a> {
        WatchCtx {
            now: ts(now),
            zone: london(),
            last_start: last.map(ts),
            installed: None,
            marker_exists: exists,
        }
    }

    #[test]
    fn age_rule_after_26_hours() {
        let none = |_: &Path| false;
        let r = rule("backup");
        let why = missed(
            &r,
            &ctx("2026-12-31T10:00:00Z", Some("2026-12-30T07:59:00Z"), &none),
        )
        .unwrap();
        assert_eq!(why, "No run in the last 26 hours.");
        assert!(
            missed(
                &r,
                &ctx("2026-12-31T10:00:00Z", Some("2026-12-30T08:07:00Z"), &none)
            )
            .is_none()
        );
        assert!(
            missed(
                &r,
                &ctx("2026-12-31T10:00:00Z", Some("2026-12-31T08:07:00Z"), &none)
            )
            .is_none()
        );
    }

    #[test]
    fn age_rule_without_any_run_counts_from_install() {
        let none = |_: &Path| false;
        let r = rule("backup");
        let mut c = ctx("2026-12-31T10:00:00Z", None, &none);
        assert!(missed(&r, &c).is_some());
        c.installed = Some(ts("2026-12-31T09:00:00Z"));
        assert!(missed(&r, &c).is_none());
    }

    #[test]
    fn age_rule_only_in_working_hours() {
        let none = |_: &Path| false;
        let r = rule("inbox-sync");
        // Thu 31 Dec, 11:00 GMT, last run 3 hours ago.
        assert!(
            missed(
                &r,
                &ctx("2026-12-31T11:00:00Z", Some("2026-12-31T08:00:00Z"), &none)
            )
            .is_some()
        );
        // Same gap at 21:00 GMT is fine.
        assert!(
            missed(
                &r,
                &ctx("2026-12-31T21:00:00Z", Some("2026-12-31T18:00:00Z"), &none)
            )
            .is_none()
        );
        // Saturday is fine.
        assert!(
            missed(
                &r,
                &ctx("2027-01-02T11:00:00Z", Some("2027-01-02T06:00:00Z"), &none)
            )
            .is_none()
        );
    }

    #[test]
    fn age_rule_hours_use_the_configured_zone() {
        let none = |_: &Path| false;
        let r = rule("inbox-sync");
        // 23:30Z is 23:30 Thursday in London (outside 10-19) and 18:30 Thursday in New York (inside).
        let mut c = ctx("2026-12-31T23:30:00Z", Some("2026-12-31T18:00:00Z"), &none);
        assert!(missed(&r, &c).is_none());
        c.zone = Zone::from_config(Some("America/New_York")).unwrap();
        assert!(missed(&r, &c).is_some());
    }

    #[test]
    fn weekly_marker_for_last_week() {
        // Thu 31 Dec 2026 12:00 GMT: the week owed is 2026-W52 (Mon 21 Dec).
        let r = rule("weekly-report");
        let w52 = |p: &Path| p == Path::new("/m/weekly-report/.sent-2026-W52");
        let none = |_: &Path| false;
        assert!(missed(&r, &ctx("2026-12-31T12:00:00Z", None, &w52)).is_none());
        let why = missed(&r, &ctx("2026-12-31T12:00:00Z", None, &none)).unwrap();
        assert!(why.contains("2026-W52"), "{why}");
        // Thursday morning is still inside the window.
        assert!(missed(&r, &ctx("2026-12-31T08:00:00Z", None, &none)).is_none());
        // Friday is past the due time.
        assert!(missed(&r, &ctx("2027-01-01T08:00:00Z", None, &none)).is_some());
    }

    #[test]
    fn monthly_marker_from_the_8th() {
        let r = rule("monthly-review");
        let none = |_: &Path| false;
        let dec = |p: &Path| p == Path::new("/m/monthly-review/.sent-2026-12");
        assert!(missed(&r, &ctx("2027-01-07T12:00:00Z", None, &none)).is_none());
        let why = missed(&r, &ctx("2027-01-08T12:00:00Z", None, &none)).unwrap();
        assert_eq!(why, "The review for 2026-12 wasn't delivered.");
        assert!(missed(&r, &ctx("2027-01-08T12:00:00Z", None, &dec)).is_none());
        // Nov 2026 is before `since`, so 31 Dec owes nothing.
        assert!(missed(&r, &ctx("2026-12-31T12:00:00Z", None, &none)).is_none());
    }

    #[test]
    fn heartbeat_last_run() {
        let w = parse_heartbeat(WATCH, "watch: ");
        assert_eq!(w.ts, Some(ts("2026-12-31T08:20:05Z")));
        assert_eq!(w.problems, 1);
        assert_eq!(w.lines.len(), 1);
        assert!(w.lines[0].contains("claude-auth"));
        assert_eq!(parse_heartbeat(WATCH, "check: "), WatchRun::default());
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*.log", "a.log"));
        assert!(wildcard("backup-*.log", "backup-1.log"));
        assert!(wildcard("a*b*c", "a-x-b-y-c"));
        assert!(!wildcard("*.log", "a.txt"));
        assert!(!wildcard("ab*ba", "aba"));
        assert!(wildcard("plain", "plain"));
    }

    fn agent(label: &str, ledger: &str) -> Agent {
        Agent {
            label: label.into(),
            args: vec!["/x/job-run".into(), ledger.into()],
            keep_alive: false,
            stdout: None,
            stderr: None,
        }
    }

    #[test]
    fn rows_get_the_right_light() {
        let cfg = rules();
        let lc = parse_launchctl_list(LAUNCHCTL);
        let ledger = parse_ledger(LEDGER);
        let all = |_: &Path| true;
        let s = State {
            now: ts("2026-12-31T08:20:00Z"),
            zone: london(),
            cfg: &cfg,
            launchctl: &lc,
            ledger: &ledger,
            marker_exists: &all,
        };

        let backup = job_for(&parse_agent(BACKUP).unwrap(), "b.plist", None, &s);
        assert_eq!(
            (backup.name.as_str(), backup.light),
            ("backup", Light::Green)
        );
        assert_eq!(backup.ledger_lines.len(), 1);
        assert!(backup.log_paths.iter().any(|p| p.ends_with("/notes.txt")));
        assert!(
            backup
                .log_paths
                .contains(&"/nonexistent/runs.jsonl".to_string())
        );

        let remote = job_for(&parse_agent(REMOTE).unwrap(), "r.plist", None, &s);
        assert_eq!(remote.name, "remote-control");
        assert_eq!(
            (remote.light, remote.status.as_str()),
            (Light::Green, "running")
        );

        let inbox = job_for(
            &agent("com.example.inbox-sync", "inbox-sync"),
            "i.plist",
            None,
            &s,
        );
        assert_eq!(
            (inbox.name.as_str(), inbox.light),
            ("Inbox sync", Light::Yellow)
        );
        assert!(inbox.log_paths.contains(&fixture("audit.jsonl")));

        let monthly = job_for(
            &agent("com.example.monthly-review", "monthly-review"),
            "m.plist",
            None,
            &s,
        );
        assert_eq!(
            (monthly.light, monthly.reason.as_str()),
            (Light::Red, "exit 1")
        );

        let watch = Agent {
            args: vec!["/x/job-watch.sh".into()],
            ..agent("com.example.job-watch", "")
        };
        let w = job_for(&watch, "w.plist", None, &s);
        assert_eq!(
            (w.name.as_str(), w.light, w.status.as_str()),
            ("job-watch", Light::Yellow, "problems")
        );
        assert_eq!(w.last_run, Some(ts("2026-12-31T08:20:05Z")));
    }

    #[test]
    fn rows_without_a_config() {
        let cfg = config::Launchd::default();
        let lc = parse_launchctl_list(LAUNCHCTL);
        let none = |_: &Path| false;
        let s = State {
            now: ts("2026-12-31T08:20:00Z"),
            zone: london(),
            cfg: &cfg,
            launchctl: &lc,
            ledger: &[],
            marker_exists: &none,
        };
        let backup = job_for(&parse_agent(BACKUP).unwrap(), "b.plist", None, &s);
        assert_eq!(backup.name, "com.example.backup-daily");
        assert_eq!(
            (backup.light, backup.reason.as_str()),
            (Light::Grey, "no run ledger; last exit 0")
        );
        let gone = job_for(&agent("com.example.gone", "gone"), "g.plist", None, &s);
        assert_eq!(
            (gone.light, gone.status.as_str()),
            (Light::Red, "not loaded")
        );
    }

    #[test]
    fn keepalive_without_pid_is_red() {
        let cfg = rules();
        let mut lc = HashMap::new();
        lc.insert(
            "com.example.remote-control".to_string(),
            LaunchStatus {
                pid: None,
                exit: Some(1),
            },
        );
        let none = |_: &Path| false;
        let s = State {
            now: ts("2026-12-31T08:20:00Z"),
            zone: london(),
            cfg: &cfg,
            launchctl: &lc,
            ledger: &[],
            marker_exists: &none,
        };
        let remote = job_for(&parse_agent(REMOTE).unwrap(), "r.plist", None, &s);
        assert_eq!(remote.light, Light::Red);
    }

    /// One backup row from the given launchctl status and ledger text.
    fn backup_row(exit: Option<i32>, ledger: &str, cfg: &config::Launchd) -> Job {
        let mut lc = parse_launchctl_list(LAUNCHCTL);
        lc.insert(
            "com.example.backup-daily".into(),
            LaunchStatus { pid: None, exit },
        );
        let runs = parse_ledger(ledger);
        let all = |_: &Path| true;
        let s = State {
            now: ts("2026-12-31T09:30:00Z"),
            zone: london(),
            cfg,
            launchctl: &lc,
            ledger: &runs,
            marker_exists: &all,
        };
        job_for(&parse_agent(BACKUP).unwrap(), "b.plist", None, &s)
    }

    const BACKUP_OK: &str =
        r#"{"job":"backup","start":"2026-12-31T08:00:00Z","result":"ok","reason":""}"#;

    #[test]
    fn nonzero_exit_beats_an_older_ok_in_the_ledger() {
        // The wrapper exited 126 before it could write a ledger line.
        let b = backup_row(Some(126), BACKUP_OK, &rules());
        assert_eq!((b.light, b.status.as_str()), (Light::Red, "failed"));
        assert!(b.reason.contains("126"), "{}", b.reason);
    }

    #[test]
    fn the_newest_start_wins_not_the_last_line() {
        let ledger = format!(
            "{}\n{BACKUP_OK}",
            r#"{"job":"backup","start":"2026-12-31T09:00:00Z","result":"fail","reason":"exit 3"}"#
        );
        let b = backup_row(Some(0), &ledger, &rules());
        assert_eq!((b.light, b.reason.as_str()), (Light::Red, "exit 3"));
    }

    #[test]
    fn an_unknown_ledger_result_is_not_green() {
        let line =
            r#"{"job":"backup","start":"2026-12-31T08:00:00Z","result":"skipped","reason":""}"#;
        let b = backup_row(Some(0), line, &rules());
        assert_eq!((b.light, b.status.as_str()), (Light::Yellow, "skipped"));
    }

    #[test]
    fn ledger_lines_carry_only_the_known_fields() {
        let line = r#"{"job":"backup","start":"2026-12-31T08:00:00Z","result":"ok","reason":"","payload":"customer secret"}"#;
        let b = backup_row(Some(0), line, &rules());
        assert_eq!(b.ledger_lines.len(), 1);
        assert!(
            !b.ledger_lines[0].contains("secret"),
            "{:?}",
            b.ledger_lines
        );
        assert!(b.ledger_lines[0].contains("2026-12-31T08:00:00Z"));
    }

    #[test]
    fn secret_arguments_are_hidden_in_the_command() {
        let args: Vec<String> = [
            "/x/run",
            "--token",
            "abc123",
            "--api-key=xyz",
            "-v",
            "file.txt",
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        let shown = command_line(&args);
        assert!(
            !shown.contains("abc123") && !shown.contains("xyz"),
            "{shown}"
        );
        assert_eq!(
            shown,
            "/x/run --token <hidden> --api-key=<hidden> -v file.txt"
        );
    }

    #[test]
    fn an_outcome_line_without_an_outcome_is_yellow() {
        let line = r#"{"ts": "2026-12-31T09:00:00Z", "system": "mail"}"#;
        let (light, word, why) =
            outcome_health(line, &outcome_rule(), ts("2026-12-31T09:10:00Z")).unwrap();
        assert_eq!((light, word.as_str()), (Light::Yellow, "unknown"));
        assert!(why.contains("mail"), "{why}");
    }

    #[test]
    fn an_unreadable_outcome_log_is_yellow() {
        let mut cfg = rules();
        let ledger =
            r#"{"job":"inbox-sync","start":"2026-12-31T08:00:00Z","result":"ok","reason":""}"#;
        for j in &mut cfg.jobs {
            if j.name == "inbox-sync" {
                j.outcome_log = Some(OutcomeLog {
                    path: "/nonexistent/audit.jsonl".into(),
                    ..OutcomeLog::default()
                });
            }
        }
        let lc = parse_launchctl_list(LAUNCHCTL);
        let runs = parse_ledger(ledger);
        let all = |_: &Path| true;
        let s = State {
            now: ts("2026-12-31T08:20:00Z"),
            zone: london(),
            cfg: &cfg,
            launchctl: &lc,
            ledger: &runs,
            marker_exists: &all,
        };
        let inbox = job_for(
            &agent("com.example.inbox-sync", "inbox-sync"),
            "i.plist",
            None,
            &s,
        );
        assert_eq!(inbox.light, Light::Yellow, "{}", inbox.reason);
    }

    #[test]
    fn huge_hour_limits_do_not_panic() {
        let o = OutcomeLog {
            window_hours: i64::MAX,
            ..OutcomeLog::default()
        };
        assert!(outcome_health(AUDIT, &o, ts("2026-12-31T08:20:00Z")).is_some());
        let h = HeartbeatLog {
            path: fixture("watch.log"),
            max_age_hours: i64::MAX,
            ..HeartbeatLog::default()
        };
        let mut j = Job::new("w", Source::Launchd);
        heartbeat_check(&mut j, &h, ts("2026-12-31T08:30:00Z"));
        assert_ne!(j.status, "missed");
    }
}
