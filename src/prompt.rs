use chrono::{DateTime, Utc};

use crate::model::{Job, Light};
use crate::timefmt;

fn light_word(l: Light) -> &'static str {
    match l {
        Light::Green => "green",
        Light::Yellow => "yellow",
        Light::Red => "red",
        Light::Grey => "grey",
    }
}

/// A self-contained prompt for Claude Code to investigate one job from its logs.
#[must_use]
pub fn build(job: &Job, now: DateTime<Utc>) -> String {
    let last = job
        .last_run
        .map_or("unknown".to_string(), |t| timefmt::both(t, now));
    let mut lines = vec![
        "Investigate one scheduled job on this Mac. Read its config and logs, then tell me whether the job works and why.".to_string(),
        "Only read. Don't start, stop, edit or re-run the job.".to_string(),
        String::new(),
        format!("Job: {}", job.name),
        format!("Source: {}", job.source.label()),
    ];
    lines.extend(job.config_path.iter().map(|c| format!("Config: {c}")));
    lines.push(format!("Last run: {last}"));
    lines.push(format!(
        "Last result in job-lights: {} ({})",
        light_word(job.light),
        job.status
    ));
    lines.push(format!("Reason: {}", job.reason));
    lines.push(format!("Checked at: {}", timefmt::both(now, now)));
    lines.extend(job.context.iter().cloned());
    lines.push(String::new());
    lines.push("Log paths:".to_string());
    if job.log_paths.is_empty() {
        lines.push("- none known".to_string());
    }
    lines.extend(job.log_paths.iter().map(|l| format!("- {l}")));
    if !job.ledger_lines.is_empty() {
        lines.push(String::new());
        lines.push("Ledger lines for this job (newest last):".to_string());
        lines.extend(job.ledger_lines.iter().cloned());
    }
    lines.push(String::new());
    lines.push(format!(
        "Answer in a few sentences: does the job work, what evidence shows it, and if it doesn't, the most likely cause and the fix. Give times in UTC and {}.",
        timefmt::zone().name()
    ));
    let mut p = lines.join("\n");
    p.push('\n');
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Source, parse_ts};

    #[test]
    fn prompt_has_every_part() {
        let mut j = Job::new("backup", Source::Launchd);
        j.set(Light::Green, "ok", "last run ok in the run ledger");
        j.config_path =
            Some("/Users/me/Library/LaunchAgents/com.example.backup-daily.plist".into());
        j.log_paths = vec!["/Users/me/Library/Logs/backup/backup-daily.out.log".into()];
        j.ledger_lines = vec![r#"{"job":"backup","result":"ok"}"#.into()];
        j.last_run = parse_ts("2026-12-31T08:07:37Z");
        let p = build(&j, parse_ts("2026-12-31T08:20:00Z").unwrap());
        for want in [
            "Job: backup",
            "Source: launchd",
            "Config: /Users/me/Library/LaunchAgents/com.example.backup-daily.plist",
            // The second clock follows the Mac's zone in tests, so only the UTC half is fixed.
            "Last run: 08:07Z (",
            "green (ok)",
            "- /Users/me/Library/Logs/backup/backup-daily.out.log",
            r#"{"job":"backup","result":"ok"}"#,
            "whether the job works and why",
        ] {
            assert!(p.contains(want), "missing {want}");
        }
    }
}
