use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Green,
    Yellow,
    Red,
    Grey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Launchd,
    ClaudeDesktop,
    ClaudeCloud,
    ChatGpt,
    Grok,
}

impl Source {
    /// Every source, in window order. A new variant fails to compile in `position` until
    /// it gets a place, and the check below fails until that place is in this list.
    pub const ALL: [Source; 5] = [
        Source::Launchd,
        Source::ClaudeDesktop,
        Source::ClaudeCloud,
        Source::ChatGpt,
        Source::Grok,
    ];

    #[must_use]
    pub const fn position(self) -> usize {
        match self {
            Source::Launchd => 0,
            Source::ClaudeDesktop => 1,
            Source::ClaudeCloud => 2,
            Source::ChatGpt => 3,
            Source::Grok => 4,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Source::Launchd => "launchd",
            Source::ClaudeDesktop => "Claude desktop (local scheduled tasks)",
            Source::ClaudeCloud => "Claude cloud (scheduled tasks)",
            Source::ChatGpt => "ChatGPT tasks",
            Source::Grok => "Grok tasks",
        }
    }
}

// Checked at compile time: ALL holds each position once, in order, so no source is
// listed twice or left out of the window.
#[expect(
    clippy::indexing_slicing,
    reason = "const code; an out-of-range index fails the build"
)]
const _: () = {
    let mut i = 0;
    while i < Source::ALL.len() {
        assert!(Source::ALL[i].position() == i);
        i += 1;
    }
};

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
    /// True for the one row a source returns when it found no scheduled jobs. The window
    /// hides these, so a source with nothing scheduled takes no space.
    pub placeholder: bool,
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
            placeholder: false,
        }
    }

    /// The row that says a source has no scheduled jobs, and why.
    pub fn placeholder(name: impl Into<String>, source: Source) -> Self {
        Job {
            placeholder: true,
            ..Job::new(name, source)
        }
    }

    pub fn set(&mut self, light: Light, status: &str, reason: impl Into<String>) {
        self.light = light;
        self.status = status.into();
        self.reason = reason.into();
    }
}

/// The rows the window shows for one source: real jobs only, in the order given.
#[must_use]
pub fn shown(jobs: &[Job], source: Source) -> Vec<&Job> {
    jobs.iter()
        .filter(|j| j.source == source && !j.placeholder)
        .collect()
}

#[must_use]
pub fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}
