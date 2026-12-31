//! Made-up rows for screenshots and for trying the window without any jobs.
//! `JOB_LIGHTS_DEMO=1` shows these instead of reading the Mac.

use chrono::{DateTime, Duration, Utc};

use crate::model::{Job, Light, Source};

fn job(
    name: &str,
    source: Source,
    light: Light,
    status: &str,
    reason: &str,
    ago: Option<Duration>,
    now: DateTime<Utc>,
) -> Job {
    let mut j = Job::new(name, source);
    j.set(light, status, reason);
    j.last_run = ago.map(|d| now - d);
    j.config_path = Some(format!("~/Library/LaunchAgents/com.example.{name}.plist"));
    j.log_paths = vec![format!("~/Library/Logs/{name}.log")];
    j
}

#[must_use]
#[expect(clippy::too_many_lines, reason = "a flat table of made-up rows")]
pub fn jobs(now: DateTime<Utc>) -> Vec<Job> {
    let m = Duration::minutes;
    let h = Duration::hours;
    let mut out = vec![
        job(
            "remote-control",
            Source::Launchd,
            Light::Green,
            "running",
            "KeepAlive service, PID 4182",
            None,
            now,
        ),
        job(
            "backup",
            Source::Launchd,
            Light::Green,
            "ok",
            "last run ok in the job-run ledger",
            Some(m(23)),
            now,
        ),
        job(
            "job-watch",
            Source::Launchd,
            Light::Green,
            "ok",
            "0 problems on the last check",
            Some(m(9)),
            now,
        ),
        job(
            "inbox-sync",
            Source::Launchd,
            Light::Yellow,
            "partial",
            "source partial: calendar (read incomplete, cursor not moved)",
            Some(m(41)),
            now,
        ),
        job(
            "weekly-report",
            Source::Launchd,
            Light::Red,
            "missed",
            "No marker for last week's report since Thursday 12:00.",
            Some(Duration::days(8) + m(13)),
            now,
        ),
        job(
            "monthly-review",
            Source::Launchd,
            Light::Green,
            "ok",
            "last run ok in the job-run ledger",
            Some(h(5) + m(31)),
            now,
        ),
        job(
            "photo-import",
            Source::Launchd,
            Light::Red,
            "fail",
            "exit 1: destination volume not mounted",
            Some(h(2) + m(4)),
            now,
        ),
        job(
            "Tidy downloads (weekly)",
            Source::ClaudeDesktop,
            Light::Green,
            "ok",
            "last run completed: 14 files sorted",
            Some(Duration::days(2) + h(3) + m(5)),
            now,
        ),
        job(
            "Draft standup notes",
            Source::ClaudeDesktop,
            Light::Grey,
            "paused",
            "paused in the Claude app; last run completed",
            Some(Duration::days(6) + m(52)),
            now,
        ),
        job(
            "daily-digest",
            Source::ClaudeCloud,
            Light::Green,
            "ok",
            "last run succeeded (local snapshot from 1 hour ago)",
            Some(h(3) + m(16)),
            now,
        ),
        job(
            "hourly-check",
            Source::ClaudeCloud,
            Light::Yellow,
            "abandoned",
            "last run abandoned (local snapshot from 1 hour ago)",
            Some(m(49)),
            now,
        ),
        job(
            "ChatGPT tasks",
            Source::ChatGpt,
            Light::Grey,
            "no data",
            "no local data: the ChatGPT app's task cache folder is empty, and OpenAI has no public Tasks API",
            None,
            now,
        ),
        job(
            "Grok tasks",
            Source::Grok,
            Light::Grey,
            "no data",
            "no local data: Grok keeps tasks and their run history in the cloud, and xAI documents no API to list them",
            None,
            now,
        ),
    ];
    for j in &mut out {
        if j.source != Source::Launchd {
            j.config_path = None;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_has_every_light() {
        let js = jobs(Utc::now());
        for l in [Light::Green, Light::Yellow, Light::Red, Light::Grey] {
            assert!(js.iter().any(|j| j.light == l));
        }
    }
}
