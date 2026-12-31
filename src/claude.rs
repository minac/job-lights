//! Claude scheduled tasks.
//!
//! Desktop (local) tasks: the Claude app keeps them in scheduled-tasks.json files under
//! <app support dir>/{claude-code-sessions,local-agent-mode-sessions}/<account>/<org>/. Each run is a session record (local_*.json) in the same folder whose
//! scheduledTaskId names the task; its postTurnSummary says how the run ended.
//!
//! Cloud tasks have no documented API that a local app can call. The only local trace is
//! the output of RemoteTrigger "list" calls in Claude Code transcripts, so the window
//! shows the newest of those snapshots and says how old it is.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::config;
use crate::model::{Job, Light, Source, json_str, parse_ts};
use crate::timefmt;

/// The Claude Code config folder: the config file's value, else $CLAUDE_CONFIG_DIR, else ~/.claude.
#[must_use]
pub fn config_dir(cfg: &config::Claude) -> PathBuf {
    resolve_config_dir(
        cfg.config_dir.as_deref(),
        std::env::var("CLAUDE_CONFIG_DIR").ok().as_deref(),
    )
}

fn resolve_config_dir(from_file: Option<&str>, from_env: Option<&str>) -> PathBuf {
    from_file
        .or(from_env.filter(|e| !e.is_empty()))
        .map_or_else(|| config::home().join(".claude"), config::expand)
}

#[derive(Debug, Clone)]
pub struct DesktopTask {
    pub id: String,
    pub name: String,
    pub cron: String,
    pub enabled: bool,
    pub file_path: String,
    pub last_run_at: Option<DateTime<Utc>>,
}

pub fn parse_tasks(text: &str) -> Vec<DesktopTask> {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let s = |t: &Value, k: &str| json_str(t.get(k));
    v.get("scheduledTasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|t| DesktopTask {
            id: s(t, "id"),
            name: name_or_id(s(t, "displayName"), s(t, "id")),
            cron: s(t, "cronExpression"),
            enabled: t.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            file_path: s(t, "filePath"),
            last_run_at: parse_ts(&s(t, "lastRunAt")),
        })
        .collect()
}

fn name_or_id(name: String, id: String) -> String {
    if name.is_empty() { id } else { name }
}

#[derive(Debug, Clone)]
pub struct SessionRun {
    pub task_id: String,
    pub created_at: DateTime<Utc>,
    pub category: String,
    pub detail: String,
    pub summary: String,
    pub cli_session_id: String,
    pub path: String,
}

#[must_use]
pub fn parse_session(text: &str, path: &str) -> Option<SessionRun> {
    let v: Value = serde_json::from_str(text).ok()?;
    let task_id = v.get("scheduledTaskId")?.as_str()?.to_string();
    let created_at = DateTime::from_timestamp_millis(v.get("createdAt")?.as_i64()?)?;
    let s = |ptr: &str| json_str(v.pointer(ptr));
    Some(SessionRun {
        task_id,
        created_at,
        category: s("/postTurnSummary/status_category"),
        detail: s("/postTurnSummary/status_detail"),
        summary: s("/turnWrapUp/description"),
        cli_session_id: s("/cliSessionId"),
        path: path.to_string(),
    })
}

#[must_use]
pub fn desktop_job(task: &DesktopTask, run: Option<&SessionRun>) -> Job {
    let mut job = Job::new(task.name.clone(), Source::ClaudeDesktop);
    job.last_run = task.last_run_at.or(run.map(|r| r.created_at));
    job.config_path = Some(task.file_path.clone());
    job.context.push(format!("Task id: {}", task.id));
    job.context.push(format!("Schedule (cron): {}", task.cron));
    job.context
        .push(format!("Enabled in the Claude app: {}", task.enabled));
    let ended = match run {
        Some(r) => {
            job.log_paths.push(r.path.clone());
            if !r.cli_session_id.is_empty() {
                job.context.push(format!(
                    "Claude Code session id of the last run: {}",
                    r.cli_session_id
                ));
            }
            if r.summary.is_empty() {
                format!("last run {}: {}", r.category, r.detail)
            } else {
                format!("last run {}: {} ({})", r.category, r.detail, r.summary)
            }
        }
        None => "no run record found".to_string(),
    };
    let log = config::home().join("Library/Logs/Claude/main.log");
    job.log_paths.push(format!(
        "{} (lines tagged [CCDScheduledTasks])",
        log.display()
    ));
    if !task.enabled {
        job.set(
            Light::Grey,
            "paused",
            format!("paused in the Claude app; {ended}"),
        );
        return job;
    }
    let (light, word) = match run.map(|r| r.category.as_str()) {
        Some("completed") => (Light::Green, "ok"),
        Some("blocked") => (Light::Yellow, "blocked"),
        Some("failed" | "error") => (Light::Red, "failed"),
        _ => (Light::Grey, "unknown"),
    };
    job.set(light, word, ended);
    job
}

fn session_dirs(base: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for kind in ["claude-code-sessions", "local-agent-mode-sessions"] {
        for account in read_dirs(&base.join(kind)) {
            out.extend(read_dirs(&account));
        }
    }
    out
}

fn read_dirs(p: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

#[must_use]
pub fn collect_desktop(app_support_dir: &Path) -> Vec<Job> {
    let mut tasks: HashMap<String, DesktopTask> = HashMap::new();
    let mut runs: HashMap<String, SessionRun> = HashMap::new();
    for dir in session_dirs(app_support_dir) {
        let Ok(text) = std::fs::read_to_string(dir.join("scheduled-tasks.json")) else {
            continue;
        };
        let found = parse_tasks(&text);
        if found.is_empty() {
            continue;
        }
        for t in found {
            let keep = tasks
                .get(&t.id)
                .is_none_or(|old| old.last_run_at < t.last_run_at);
            if keep {
                tasks.insert(t.id.clone(), t);
            }
        }
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = entry.path();
            let n = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let is_json = p
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"));
            if !(n.starts_with("local_") && is_json) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&p) else {
                continue;
            };
            if memchr::memmem::find(&bytes, b"\"scheduledTaskId\"").is_none() {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            if let Some(r) = parse_session(&text, &p.display().to_string()) {
                let newer = runs
                    .get(&r.task_id)
                    .is_none_or(|old| old.created_at < r.created_at);
                if newer {
                    runs.insert(r.task_id.clone(), r);
                }
            }
        }
    }
    let mut jobs: Vec<Job> = tasks
        .values()
        .map(|t| desktop_job(t, runs.get(&t.id)))
        .collect();
    jobs.sort_by(|a, b| a.name.cmp(&b.name));
    jobs
}

/// The newest RemoteTrigger "list" result found in local transcripts.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub ts: DateTime<Utc>,
    pub transcript: String,
    pub output_file: Option<String>,
    pub triggers: Vec<Value>,
}

/// Body of a RemoteTrigger result: "HTTP 200 {json}".
#[must_use]
pub fn parse_list_body(body: &str) -> Option<Vec<Value>> {
    let start = body.find('{')?;
    let mut v: Value = serde_json::from_str(body[start..].trim()).ok()?;
    match v.get_mut("data")?.take() {
        Value::Array(a) => Some(a),
        _ => None,
    }
}

/// Large results live in a separate file: "<persisted-output> ... saved to: <path>\n".
#[must_use]
pub fn persisted_path(body: &str) -> Option<String> {
    if !body.trim_start().starts_with("<persisted-output>") {
        return None;
    }
    let start = body.find("saved to: ")? + "saved to: ".len();
    let rest = &body[start..];
    let line = rest.split('\n').next()?.trim();
    Some(line.split("  ").next()?.trim().to_string())
}

/// Finds the newest RemoteTrigger list result in one transcript (JSONL).
/// Returns its timestamp and raw result text.
#[must_use]
pub fn scan_transcript(text: &str) -> Option<(DateTime<Utc>, String)> {
    let mut scan = TranscriptScan::default();
    scan.feed(text);
    scan.newest
}

/// What one transcript has shown so far. Transcripts only grow, so a later refresh feeds
/// just the new lines; `pending` carries list calls whose result hasn't been seen yet.
#[derive(Default)]
struct TranscriptScan {
    pending: Vec<String>,
    newest: Option<(DateTime<Utc>, String)>,
}

impl TranscriptScan {
    fn feed(&mut self, text: &str) {
        for line in text.lines() {
            let has_call = line.contains("\"RemoteTrigger\"");
            let maybe_result = !self.pending.is_empty() && line.contains("\"tool_result\"");
            if !has_call && !maybe_result {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let ts = parse_ts(&json_str(v.get("timestamp")));
            let content = v.pointer("/message/content").and_then(Value::as_array);
            for c in content.into_iter().flatten() {
                self.take_block(c, ts);
            }
        }
    }

    fn take_block(&mut self, c: &Value, ts: Option<DateTime<Utc>>) {
        let field = |ptr: &str| json_str(c.pointer(ptr));
        match field("/type").as_str() {
            "tool_use" if field("/name") == "RemoteTrigger" && field("/input/action") == "list" => {
                self.pending.push(field("/id"));
            }
            "tool_result" => {
                let id = field("/tool_use_id");
                let Some(pos) = self.pending.iter().position(|p| *p == id) else {
                    return;
                };
                self.pending.remove(pos);
                let body = match c.get("content") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter_map(|x| x.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => String::new(),
                };
                if let Some(t) = ts
                    && self.newest.as_ref().is_none_or(|(old, _)| *old < t)
                {
                    self.newest = Some((t, body));
                }
            }
            _ => {}
        }
    }
}

/// One transcript as last seen: its mtime and size, how far it has been read (always
/// the end of a whole line), and what that part held.
struct ScannedFile {
    modified: SystemTime,
    len: u64,
    read_to: u64,
    scan: TranscriptScan,
}

impl ScannedFile {
    /// Reads the bytes after `read_to` up to the last newline and feeds them in. A file
    /// that got shorter was replaced, so it is read again from the start.
    fn update(&mut self, path: &Path, modified: SystemTime, len: u64) {
        if len < self.read_to {
            self.read_to = 0;
            self.scan = TranscriptScan::default();
        }
        self.modified = modified;
        self.len = len;
        let mut bytes = Vec::new();
        let read = std::fs::File::open(path).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.read_to))?;
            f.read_to_end(&mut bytes)
        });
        if read.is_err() {
            return;
        }
        let Some(end) = memchr::memrchr(b'\n', &bytes) else {
            return;
        };
        let (whole, _) = bytes.split_at(end + 1);
        self.read_to += whole.len() as u64;
        let worth_parsing = !self.scan.pending.is_empty()
            || memchr::memmem::find(whole, b"\"RemoteTrigger\"").is_some();
        if worth_parsing {
            self.scan.feed(&String::from_utf8_lossy(whole));
        }
    }
}

/// Keeps per-file results so a refresh only re-reads transcripts that changed.
#[derive(Default)]
pub struct CloudScanner {
    files: HashMap<PathBuf, ScannedFile>,
}

impl CloudScanner {
    pub fn scan(&mut self, config_dir: &Path) -> Option<Snapshot> {
        let mut seen = HashSet::new();
        for project in read_dirs(&config_dir.join("projects")) {
            for entry in std::fs::read_dir(&project).into_iter().flatten().flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let Ok((modified, len)) =
                    entry.metadata().and_then(|m| Ok((m.modified()?, m.len())))
                else {
                    continue;
                };
                let file = self.files.entry(p.clone()).or_insert_with(|| ScannedFile {
                    modified,
                    len: 0,
                    read_to: 0,
                    scan: TranscriptScan::default(),
                });
                if file.len != len || file.modified != modified || file.read_to == 0 {
                    file.update(&p, modified, len);
                }
                seen.insert(p);
            }
        }
        self.files.retain(|p, _| seen.contains(p));
        let (path, (ts, body)) = self
            .files
            .iter()
            .filter_map(|(p, f)| f.scan.newest.as_ref().map(|n| (p, n)))
            .max_by_key(|(_, (ts, _))| *ts)?;
        let output_file = persisted_path(body);
        let full = match &output_file {
            Some(f) => std::fs::read_to_string(f).ok()?,
            None => body.clone(),
        };
        Some(Snapshot {
            ts: *ts,
            transcript: path.display().to_string(),
            output_file,
            triggers: parse_list_body(&full)?,
        })
    }
}

#[must_use]
pub fn cloud_jobs(snap: &Snapshot, now: DateTime<Utc>) -> Vec<Job> {
    let when = timefmt::both(snap.ts, now);
    snap.triggers
        .iter()
        .map(|t| {
            let s = |p: &str| json_str(t.pointer(p));
            let mut job = Job::new(name_or_id(s("/name"), s("/id")), Source::ClaudeCloud);
            job.context.push(format!("Trigger id: {}", s("/id")));
            job.context
                .push(format!("Schedule (cron): {}", s("/cron_expression")));
            job.context.push(format!("Snapshot taken: {when}"));
            let session = s("/last_run/session_id");
            if let Some(rest) = session.strip_prefix("cse_") {
                job.context.push(format!(
                    "Last run session: https://claude.ai/code/session_{rest}"
                ));
            }
            job.log_paths.push(snap.transcript.clone());
            job.log_paths.extend(snap.output_file.iter().cloned());
            job.last_run =
                parse_ts(&s("/last_run/finished_at")).or(parse_ts(&s("/last_run/fired_at")));
            let status = s("/last_run/status")
                .replace("ROUTINE_RUN_STATUS_", "")
                .to_lowercase();
            let reason =
                format!("last run {status}; snapshot from {when}, live state not readable locally");
            let enabled = t.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            if enabled {
                let (light, word) = match status.as_str() {
                    "succeeded" => (Light::Green, "ok"),
                    "failed" => (Light::Red, "failed"),
                    "abandoned" | "cancelled" | "canceled" | "timed_out" => {
                        (Light::Yellow, status.as_str())
                    }
                    _ => (Light::Grey, "unknown"),
                };
                job.set(light, word, reason);
            } else {
                job.set(Light::Grey, "paused", format!("paused; {reason}"));
            }
            job
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASKS: &str = include_str!("../tests/fixtures/scheduled-tasks.json");
    const SESSION: &str = include_str!("../tests/fixtures/desktop-session.json");
    const TRANSCRIPT: &str = include_str!("../tests/fixtures/transcript.jsonl");

    fn now() -> DateTime<Utc> {
        parse_ts("2026-12-31T08:20:00Z").unwrap()
    }

    #[test]
    fn desktop_tasks_parse() {
        let t = parse_tasks(TASKS);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].id, "inbox-digest-daily");
        assert_eq!(t[0].name, "Inbox digest (daily)");
        assert!(!t[0].enabled);
        assert_eq!(t[0].last_run_at, parse_ts("2026-12-30T09:50:07.597Z"));
        assert!(parse_tasks(r#"{"scheduledTasks":[]}"#).is_empty());
    }

    #[test]
    fn paused_task_is_grey_with_last_run_detail() {
        let t = &parse_tasks(TASKS)[0];
        let r = parse_session(SESSION, "s.json").unwrap();
        assert_eq!(r.category, "blocked");
        let j = desktop_job(t, Some(&r));
        assert_eq!((j.light, j.status.as_str()), (Light::Grey, "paused"));
        assert!(j.reason.contains("blocked"));
    }

    #[test]
    fn enabled_task_lights() {
        let mut t = parse_tasks(TASKS)[0].clone();
        t.enabled = true;
        let mut r = parse_session(SESSION, "s.json").unwrap();
        assert_eq!(desktop_job(&t, Some(&r)).light, Light::Yellow);
        r.category = "completed".into();
        assert_eq!(desktop_job(&t, Some(&r)).light, Light::Green);
        r.category = "failed".into();
        assert_eq!(desktop_job(&t, Some(&r)).light, Light::Red);
        assert_eq!(desktop_job(&t, None).light, Light::Grey);
    }

    #[test]
    fn transcript_newest_list_wins() {
        let (ts, body) = scan_transcript(TRANSCRIPT).unwrap();
        assert_eq!(ts, parse_ts("2026-12-30T16:12:14.575Z").unwrap());
        assert_eq!(parse_list_body(&body).unwrap().len(), 0);
    }

    #[test]
    fn persisted_output_path() {
        let body = "<persisted-output>\nOutput too large (218.3KB). Full output saved to: /Users/me/x/tool-results/toolu_1.txt\n\nPreview (first 2KB): HTTP 200 {";
        assert_eq!(
            persisted_path(body).as_deref(),
            Some("/Users/me/x/tool-results/toolu_1.txt")
        );
        assert_eq!(persisted_path("HTTP 200 {}"), None);
    }

    fn snap(body: &str) -> Snapshot {
        Snapshot {
            ts: parse_ts("2026-12-30T11:40:04Z").unwrap(),
            transcript: "t.jsonl".into(),
            output_file: None,
            triggers: parse_list_body(body).unwrap(),
        }
    }

    #[test]
    fn cloud_rows() {
        let body = include_str!("../tests/fixtures/remote-trigger-list.txt");
        let jobs = cloud_jobs(&snap(body), now());
        assert_eq!(jobs.len(), 3);
        let by = |n: &str| jobs.iter().find(|j| j.name == n).unwrap();
        assert_eq!(by("weekly-cleanup").status, "paused");
        assert_eq!(by("daily-digest").light, Light::Green);
        assert_eq!(
            by("daily-digest").last_run,
            parse_ts("2026-12-14T06:50:52.687485Z")
        );
        assert_eq!(by("hourly-check").light, Light::Yellow);
    }

    #[test]
    fn config_dir_order() {
        let home = config::home();
        assert_eq!(
            resolve_config_dir(Some("/a"), Some("/b")),
            PathBuf::from("/a")
        );
        assert_eq!(resolve_config_dir(Some("~/c"), None), home.join("c"));
        assert_eq!(resolve_config_dir(None, Some("/b")), PathBuf::from("/b"));
        assert_eq!(resolve_config_dir(None, Some("")), home.join(".claude"));
        assert_eq!(resolve_config_dir(None, None), home.join(".claude"));
    }

    #[test]
    fn empty_snapshot_has_no_rows() {
        let jobs = cloud_jobs(&snap(r#"HTTP 200 {"data":[],"has_more":false}"#), now());
        assert!(jobs.is_empty());
    }
}
