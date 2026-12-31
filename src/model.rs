use chrono::{DateTime, Utc};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Green,
    Yellow,
    Red,
    Grey,
}

/// Where a job comes from. The window shows one section per source, in declaration
/// order, and skips a source with no jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Launchd,
    ClaudeDesktop,
    ClaudeCloud,
}

impl Source {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Source::Launchd => "launchd",
            Source::ClaudeDesktop => "Claude desktop (local scheduled tasks)",
            Source::ClaudeCloud => "Claude cloud (scheduled tasks)",
        }
    }
}

/// One row in the window. Everything the copy prompt needs travels with it.
#[derive(Clone, Debug)]
pub struct Job {
    pub name: String,
    pub source: Source,
    pub light: Light,
    /// A short word next to the light: "ok", "partial", "missed", "paused".
    pub status: String,
    pub reason: String,
    pub last_run: Option<DateTime<Utc>>,
    pub config_path: Option<String>,
    pub log_paths: Vec<String>,
    pub ledger_lines: Vec<String>,
    /// More facts for the prompt (command line, schedule, session ids).
    pub context: Vec<String>,
}

impl Job {
    pub fn new(name: impl Into<String>, source: Source) -> Self {
        Job {
            name: name.into(),
            source,
            light: Light::Grey,
            status: "unknown".into(),
            reason: String::new(),
            last_run: None,
            config_path: None,
            log_paths: Vec::new(),
            ledger_lines: Vec::new(),
            context: Vec::new(),
        }
    }

    pub fn set(&mut self, light: Light, status: &str, reason: impl Into<String>) {
        self.light = light;
        self.status = status.into();
        self.reason = reason.into();
    }
}

/// A JSON string value, or "" when it is missing or not a string.
#[must_use]
pub fn json_str(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_string()
}

#[must_use]
pub fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}
