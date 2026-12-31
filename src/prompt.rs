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
    let mut p = String::new();
    p.push_str("Investigate one scheduled job on this Mac. Read its config and logs, then tell me whether the job works and why.\n");
    p.push_str("Only read. Don't start, stop, edit or re-run the job.\n\n");
    p.push_str(&format!("Job: {}\n", job.name));
    p.push_str(&format!("Source: {}\n", job.source.label()));
    if let Some(c) = &job.config_path {
        p.push_str(&format!("Config: {c}\n"));
    }
    let last = job
        .last_run
        .map_or("unknown".to_string(), |t| timefmt::both(t, now));
    p.push_str(&format!("Last run: {last}\n"));
    p.push_str(&format!(
        "Last result in job-lights: {} ({})\n",
        light_word(job.light),
        job.status
    ));
    p.push_str(&format!("Reason: {}\n", job.reason));
    p.push_str(&format!("Checked at: {}\n", timefmt::both(now, now)));
    for c in &job.context {
        p.push_str(&format!("{c}\n"));
    }
    p.push_str("\nLog paths:\n");
    if job.log_paths.is_empty() {
        p.push_str("- none known\n");
    }
    for l in &job.log_paths {
        p.push_str(&format!("- {l}\n"));
    }
    if !job.ledger_lines.is_empty() {
        p.push_str("\nLedger lines for this job (newest last):\n");
        for l in &job.ledger_lines {
            p.push_str(&format!("{l}\n"));
        }
    }
    p.push_str(&format!(
        "\nAnswer in a few sentences: does the job work, what evidence shows it, and if it doesn't, the most likely cause and the fix. Give times in UTC and {}.\n",
        timefmt::zone().name()
    ));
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
