//! Per-person settings. Everything specific to one person's jobs lives in a TOML file,
//! not in the code. The file is `$JOB_LIGHTS_CONFIG`, or else
//! `~/.config/job-lights/config.toml`. A missing file means the defaults: every user
//! LaunchAgent with only `launchctl list` data, plus the Claude, ChatGPT and Grok rows.
//! `config.example.toml` documents every key.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// IANA name of the second clock shown next to UTC, e.g. "Europe/London".
    /// Unset means the Mac's own time zone.
    pub timezone: Option<String>,
    pub refresh_seconds: u64,
    pub launchd: Launchd,
    pub claude: Claude,
    pub chatgpt: ChatGpt,
    pub grok: Grok,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            timezone: None,
            refresh_seconds: 60,
            launchd: Launchd::default(),
            claude: Claude::default(),
            chatgpt: ChatGpt::default(),
            grok: Grok::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Launchd {
    pub enabled: bool,
    pub agents_dir: String,
    /// Only plists whose label starts with one of these. Empty means every plist.
    pub include_prefixes: Vec<String>,
    /// Never show labels that start with one of these.
    pub exclude_prefixes: Vec<String>,
    /// A run ledger written by a wrapper script, one JSON object per line.
    pub ledger: Option<Ledger>,
    /// Extra knowledge about single jobs. Jobs without a rule still show up.
    pub jobs: Vec<JobRule>,
}

impl Default for Launchd {
    fn default() -> Self {
        Launchd {
            enabled: true,
            agents_dir: "~/Library/LaunchAgents".into(),
            include_prefixes: Vec::new(),
            exclude_prefixes: vec!["com.apple.".into()],
            ledger: None,
            jobs: Vec::new(),
        }
    }
}

/// Ledger lines look like {"job":"x","start":"<rfc3339>","result":"ok"|"fail","reason":"..."}.
/// The job name is the ProgramArguments entry right after the wrapper program.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ledger {
    pub path: String,
    pub wrapper: String,
}

impl Default for Ledger {
    fn default() -> Self {
        Ledger {
            path: String::new(),
            wrapper: "job-run".into(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JobRule {
    /// Matches the ledger name, the full label, or the label without its include prefix.
    pub name: String,
    pub display_name: Option<String>,
    /// More log files for the copy prompt. `~` and `*` work.
    pub logs: Vec<String>,
    pub missed: Option<Missed>,
    pub outcome_log: Option<OutcomeLog>,
    pub heartbeat_log: Option<HeartbeatLog>,
}

/// When a job counts as missed (red). Two kinds, which can be combined:
/// an age rule (no run in `max_age_hours`, checked only inside `weekdays` and `hours`)
/// and a marker rule (a file named after the previous period must exist once the
/// period is due).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Missed {
    pub max_age_hours: Option<i64>,
    /// 1 is Monday. Empty means every day.
    pub weekdays: Vec<u32>,
    /// Inclusive local hours, e.g. [10, 19].
    pub hours: Option<[u32; 2]>,
    /// Path template with {prev_iso_week} (e.g. 2026-W52) or {prev_month} (e.g. 2026-12).
    pub marker: Option<String>,
    /// Weekly marker: owed from this weekday (1 is Monday) at `due_hour` to the end of the week.
    pub due_weekday: Option<u32>,
    pub due_hour: u32,
    /// Monthly marker: owed from this day of the month.
    pub due_day: Option<u32>,
    /// First period owed, compared as text with the period key ("2026-12", "2026-W52").
    pub since: Option<String>,
    /// Replaces the default reason. A marker rule fills the same placeholders as `marker`.
    pub message: Option<String>,
}

/// A JSONL file where a job writes one outcome per source per run. The latest line of
/// each source inside the window decides the light.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutcomeLog {
    pub path: String,
    pub time_field: String,
    pub source_field: String,
    pub outcome_field: String,
    pub detail_field: String,
    pub window_hours: i64,
    pub yellow: Vec<String>,
    pub red: Vec<String>,
}

impl Default for OutcomeLog {
    fn default() -> Self {
        OutcomeLog {
            path: String::new(),
            time_field: "ts".into(),
            source_field: "system".into(),
            outcome_field: "outcome".into(),
            detail_field: "detail".into(),
            window_hours: 24,
            yellow: vec!["partial".into()],
            red: vec!["failed".into()],
        }
    }
}

/// A watchdog log with lines "<rfc3339> <summary_marker><N> problem(s)". Lines between
/// two summaries are the problems of the later run.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HeartbeatLog {
    pub path: String,
    pub summary_marker: String,
    pub max_age_hours: i64,
}

impl Default for HeartbeatLog {
    fn default() -> Self {
        HeartbeatLog {
            path: String::new(),
            summary_marker: "watch: ".into(),
            max_age_hours: 2,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Claude {
    /// Claude desktop app local scheduled tasks.
    pub desktop: bool,
    /// Claude cloud scheduled tasks, from RemoteTrigger output in local transcripts.
    pub cloud_snapshots: bool,
    /// Claude Code config folder. Unset means $CLAUDE_CONFIG_DIR, else ~/.claude.
    pub config_dir: Option<String>,
    pub app_support_dir: String,
}

impl Default for Claude {
    fn default() -> Self {
        Claude {
            desktop: true,
            cloud_snapshots: true,
            config_dir: None,
            app_support_dir: "~/Library/Application Support/Claude".into(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChatGpt {
    pub enabled: bool,
}

impl Default for ChatGpt {
    fn default() -> Self {
        ChatGpt { enabled: true }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grok {
    pub enabled: bool,
}

impl Default for Grok {
    fn default() -> Self {
        Grok { enabled: true }
    }
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Expands a leading `~` to `home`.
#[must_use]
pub fn expand_in(p: &str, home: &Path) -> PathBuf {
    if p == "~" {
        home.to_path_buf()
    } else if let Some(rest) = p.strip_prefix("~/") {
        // `join` replaces the base when its argument is absolute, so "~//x" would be "/x".
        home.join(rest.trim_start_matches('/'))
    } else {
        PathBuf::from(p)
    }
}

#[must_use]
pub fn expand(p: &str) -> PathBuf {
    expand_in(p, &home())
}

pub fn path() -> PathBuf {
    std::env::var_os("JOB_LIGHTS_CONFIG").map_or_else(
        || home().join(".config/job-lights/config.toml"),
        PathBuf::from,
    )
}

/// Parses a config file's text.
///
/// # Errors
///
/// Returns the TOML error text for bad syntax, a wrong type or an unknown key.
pub fn parse(text: &str) -> Result<Config, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

/// The config and, when the file exists but can't be used, why. A broken file falls
/// back to the defaults so the window still opens.
#[must_use]
pub fn load() -> (Config, Option<String>) {
    let p = path();
    match std::fs::read_to_string(&p) {
        Err(_) => (Config::default(), None),
        Ok(text) => match parse(&text) {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(format!("{}: {e}", p.display()))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_defaults() {
        let c = parse("").unwrap();
        assert_eq!(c.refresh_seconds, 60);
        assert!(c.launchd.enabled);
        assert_eq!(c.launchd.exclude_prefixes, vec!["com.apple."]);
        assert!(c.claude.desktop && c.claude.cloud_snapshots && c.chatgpt.enabled);
        assert!(c.grok.enabled);
    }

    #[test]
    fn example_file_parses() {
        let c = parse(include_str!("../config.example.toml")).unwrap();
        assert!(!c.launchd.jobs.is_empty());
        assert!(c.launchd.ledger.is_some());
    }

    #[test]
    fn job_rule_defaults() {
        let c = parse(
            r#"
            [[launchd.jobs]]
            name = "backup"
            outcome_log = { path = "~/x.jsonl" }
            heartbeat_log = { path = "~/w.log" }
            missed = { max_age_hours = 26 }
            "#,
        )
        .unwrap();
        let j = &c.launchd.jobs[0];
        let o = j.outcome_log.as_ref().unwrap();
        assert_eq!((o.source_field.as_str(), o.window_hours), ("system", 24));
        assert_eq!(j.heartbeat_log.as_ref().unwrap().summary_marker, "watch: ");
        assert_eq!(j.missed.as_ref().unwrap().max_age_hours, Some(26));
    }

    #[test]
    fn unknown_keys_are_errors() {
        assert!(parse("refresh_secs = 5").is_err());
    }

    #[test]
    fn tilde_expansion() {
        let h = Path::new("/Users/me");
        assert_eq!(expand_in("~/a/b", h), PathBuf::from("/Users/me/a/b"));
        assert_eq!(expand_in("/abs", h), PathBuf::from("/abs"));
    }
}
