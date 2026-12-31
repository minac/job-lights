//! Drives the real readers over fixture folders laid out the way the apps write them,
//! then checks what every source hands the window and the copy prompt.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::Utc;
use job_lights::model::{Job, Light, Source, parse_ts};
use job_lights::{claude, config, demo, prompt};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

/// A fresh, empty folder for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("job-lights-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy(from: &str, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(Path::new(FIXTURES).join(from), to).unwrap();
}

/// What every row must satisfy, whatever its source.
fn check_rows(jobs: &[Job]) {
    assert!(!jobs.is_empty());
    for j in jobs {
        assert!(!j.name.trim().is_empty(), "a row without a name: {j:?}");
        assert!(!j.status.trim().is_empty(), "{} has no status", j.name);
        if j.light != Light::Grey {
            assert!(
                !j.reason.trim().is_empty(),
                "{} is coloured without a reason",
                j.name
            );
        }
        let p = prompt::build(j, Utc::now());
        assert!(p.contains(&format!("Job: {}", j.name)));
        assert!(p.contains(j.source.label()));
        assert!(p.contains("Only read."));
    }
}

#[test]
fn example_config_is_valid_and_job_names_are_unique() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/config.example.toml"))
        .unwrap();
    let cfg = config::parse(&text).unwrap();
    let mut seen = HashSet::new();
    for j in &cfg.launchd.jobs {
        assert_ne!(j.name, "");
        assert!(seen.insert(j.name.clone()), "duplicate rule {}", j.name);
    }
}

#[test]
fn desktop_tasks_from_a_session_folder() {
    let base = scratch("desktop");
    let dir = base.join("claude-code-sessions/account/org");
    copy("scheduled-tasks.json", &dir.join("scheduled-tasks.json"));
    copy("desktop-session.json", &dir.join("local_1234.json"));
    let jobs = claude::collect_desktop(&base);
    check_rows(&jobs);
    assert!(jobs.iter().all(|j| j.source == Source::ClaudeDesktop));
    let digest = jobs
        .iter()
        .find(|j| j.name == "Inbox digest (daily)")
        .expect("the task in the fixture");
    // The fixture task is disabled, so the run result shows only in the reason.
    assert_eq!(digest.status, "paused");
    assert!(
        digest
            .log_paths
            .iter()
            .any(|l| l.ends_with("local_1234.json"))
    );
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn empty_app_support_has_no_rows() {
    let base = scratch("desktop-empty");
    assert!(claude::collect_desktop(&base).is_empty());
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn cloud_tasks_from_a_transcript_folder() {
    let base = scratch("cloud");
    copy(
        "transcript.jsonl",
        &base.join("projects/some-project/session.jsonl"),
    );
    let mut scanner = claude::CloudScanner::default();
    let snap = scanner
        .scan(&base)
        .expect("a RemoteTrigger list in the fixture");
    assert!(
        snap.transcript
            .ends_with("projects/some-project/session.jsonl")
    );
    // The fixture's newest list is empty, so the section has no rows.
    let jobs = claude::cloud_jobs(&snap, parse_ts("2026-12-31T09:00:00Z").unwrap());
    assert!(jobs.is_empty());
    // A second scan with nothing changed returns the same snapshot from the cache.
    let again = scanner.scan(&base).unwrap();
    assert_eq!(again.ts, snap.ts);
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn a_transcript_that_grows_is_read_from_where_it_stopped() {
    let base = scratch("cloud-grow");
    let path = base.join("projects/p/session.jsonl");
    let full = std::fs::read_to_string(Path::new(FIXTURES).join("transcript.jsonl")).unwrap();
    let lines: Vec<&str> = full.lines().collect();
    // Split between the list call and its result, so the call is pending across reads.
    let call = lines
        .iter()
        .rposition(|l| l.contains("\"RemoteTrigger\"") && l.contains("\"tool_use\""))
        .unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{}\n", lines[..=call].join("\n"))).unwrap();
    let mut scanner = claude::CloudScanner::default();
    let first = scanner.scan(&base).map(|s| s.ts);
    std::fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();
    let snap = scanner
        .scan(&base)
        .expect("the result arrived in the new lines");
    assert_eq!(
        Some(snap.ts),
        claude::scan_transcript(&full).map(|(t, _)| t)
    );
    assert_ne!(first, Some(snap.ts));
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn no_transcripts_means_no_snapshot() {
    let base = scratch("cloud-empty");
    assert!(claude::CloudScanner::default().scan(&base).is_none());
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn demo_rows_are_real_jobs_with_every_light() {
    let jobs = demo::jobs(Utc::now());
    check_rows(&jobs);
    for l in [Light::Green, Light::Yellow, Light::Red, Light::Grey] {
        assert!(jobs.iter().any(|j| j.light == l), "no demo row is {l:?}");
    }
}
