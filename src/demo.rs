//! Made-up rows for screenshots and for trying the window without any jobs.
//! `JOB_LIGHTS_DEMO=1` shows these instead of reading the Mac.

use chrono::{DateTime, Duration, Utc};

use crate::model::{Job, Light, Source};

/// Name, source, light, status, reason, and minutes since the last run.
type Row = (
    &'static str,
    Source,
    Light,
    &'static str,
    &'static str,
    Option<i64>,
);

const ROWS: &[Row] = &[
    (
        "remote-control",
        Source::Launchd,
        Light::Green,
        "running",
        "KeepAlive service, PID 4182",
        None,
    ),
    (
        "backup",
        Source::Launchd,
        Light::Green,
        "ok",
        "last run ok in the job-run ledger",
        Some(23),
    ),
    (
        "job-watch",
        Source::Launchd,
        Light::Green,
        "ok",
        "0 problems on the last check",
        Some(9),
    ),
    (
        "inbox-sync",
        Source::Launchd,
        Light::Yellow,
        "partial",
        "source partial: calendar (read incomplete, cursor not moved)",
        Some(41),
    ),
    (
        "weekly-report",
        Source::Launchd,
        Light::Red,
        "missed",
        "No marker for last week's report since Thursday 12:00.",
        Some(8 * 24 * 60 + 13),
    ),
    (
        "monthly-review",
        Source::Launchd,
        Light::Green,
        "ok",
        "last run ok in the job-run ledger",
        Some(5 * 60 + 31),
    ),
    (
        "photo-import",
        Source::Launchd,
        Light::Red,
        "fail",
        "exit 1: destination volume not mounted",
        Some(2 * 60 + 4),
    ),
    (
        "Tidy downloads (weekly)",
        Source::ClaudeDesktop,
        Light::Green,
        "ok",
        "last run completed: 14 files sorted",
        Some((2 * 24 + 3) * 60 + 5),
    ),
    (
        "Draft standup notes",
        Source::ClaudeDesktop,
        Light::Grey,
        "paused",
        "paused in the Claude app; last run completed",
        Some(6 * 24 * 60 + 52),
    ),
    (
        "daily-digest",
        Source::ClaudeCloud,
        Light::Green,
        "ok",
        "last run succeeded (local snapshot from 1 hour ago)",
        Some(3 * 60 + 16),
    ),
    (
        "hourly-check",
        Source::ClaudeCloud,
        Light::Yellow,
        "abandoned",
        "last run abandoned (local snapshot from 1 hour ago)",
        Some(49),
    ),
];

#[must_use]
pub fn jobs(now: DateTime<Utc>) -> Vec<Job> {
    ROWS.iter()
        .map(|&(name, source, light, status, reason, minutes)| {
            let mut j = Job::new(name, source);
            j.set(light, status, reason);
            j.last_run = minutes.map(|m| now - Duration::minutes(m));
            if source == Source::Launchd {
                j.config_path = Some(format!("~/Library/LaunchAgents/com.example.{name}.plist"));
            }
            j.log_paths = vec![format!("~/Library/Logs/{name}.log")];
            j
        })
        .collect()
}
