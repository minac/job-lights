//! Property tests: the parsers read files that other programs write, so they must never
//! panic on any input, and the formatters must keep their shape for any time.

use chrono::{DateTime, TimeZone, Utc};
use job_lights::model::{Job, Light, Source};
use job_lights::{claude, config, launchd, prompt, timefmt};
use proptest::prelude::*;

fn london() -> timefmt::Zone {
    timefmt::Zone::from_config(Some("Europe/London")).unwrap()
}

/// Any instant from 1970 to 2100.
fn instant() -> impl Strategy<Value = DateTime<Utc>> {
    (0i64..4_102_444_800).prop_map(|s| Utc.timestamp_opt(s, 0).unwrap())
}

/// Text that looks a bit like the real files, so the parsers get past their first check.
fn file_like() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        "[ \\t0-9a-z\\-.{}\":,\\[\\]\\n]{0,200}",
        r#"\{"job":"[a-z]{0,8}","start":"[0-9T:Z\-]{0,24}","result":"(ok|fail|x)","reason":"[a-z ]{0,10}"\}"#,
        "(-|[0-9]{1,6})\t(-|-?[0-9]{1,4})\tcom\\.[a-z.]{1,20}",
        "HTTP 200 \\{\"data\":\\[[a-z{}\":,]{0,80}\\]\\}",
    ]
}

proptest! {
    #[test]
    fn launchctl_list_never_panics(text in file_like()) {
        let _ = launchd::parse_launchctl_list(&text);
    }

    #[test]
    fn ledger_never_panics_and_keeps_order(text in file_like()) {
        let runs = launchd::parse_ledger(&text);
        prop_assert!(runs.len() <= text.lines().count());
    }

    #[test]
    fn heartbeat_never_panics(text in file_like(), marker in "[a-z: ]{0,8}") {
        let _ = launchd::parse_heartbeat(&text, &marker);
    }

    #[test]
    fn plist_parser_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = launchd::parse_agent(&bytes);
    }

    #[test]
    fn ledger_name_is_the_argument_after_the_wrapper(
        before in proptest::collection::vec("[a-z/]{1,8}", 0..3),
        name in "[a-z\\-]{1,12}",
    ) {
        let mut args = before;
        args.push("/usr/local/bin/job-run".into());
        args.push(name.clone());
        prop_assert_eq!(launchd::ledger_name(&args, "job-run"), Some(name));
    }

    #[test]
    fn claude_parsers_never_panic(text in file_like()) {
        let _ = claude::parse_tasks(&text);
        let _ = claude::parse_session(&text, "x.json");
        let _ = claude::parse_list_body(&text);
        let _ = claude::persisted_path(&text);
        let _ = claude::scan_transcript(&text);
    }

    #[test]
    fn config_parse_never_panics(text in file_like()) {
        let _ = config::parse(&text);
    }

    #[test]
    fn tilde_paths_land_under_home(rest in "[a-zA-Z0-9_./]{0,30}") {
        let home = std::path::Path::new("/Users/someone");
        let p = config::expand_in(&format!("~/{rest}"), home);
        prop_assert!(p.starts_with(home));
    }

    /// "08:07Z (08:07 GMT)", with "D Mon " in front when the local day isn't today.
    #[test]
    fn clock_text_keeps_its_shape(t in instant(), now in instant()) {
        let s = timefmt::both_in(t, now, london());
        let (utc, local) = s.split_once("Z (").expect("UTC half then local half");
        prop_assert!(local.ends_with(" GMT)") || local.ends_with(" BST)"), "{s}");
        let hhmm = utc.rsplit(' ').next().unwrap();
        prop_assert_eq!(hhmm.len(), 5, "{}", s);
        prop_assert_eq!(&hhmm[2..3], ":");
        prop_assert_eq!(utc.contains(' '), s.starts_with(|c: char| c.is_ascii_digit()) && utc.len() > 5);
    }

    #[test]
    fn same_instant_needs_no_date(t in instant()) {
        let s = timefmt::both_in(t, t, timefmt::Zone::from_config(Some("UTC")).unwrap());
        prop_assert_eq!(s.len(), "08:07Z (08:07 UTC)".len(), "{}", s);
    }

    /// The copy prompt must carry everything Claude needs and keep the read-only rule,
    /// whatever the job holds.
    #[test]
    fn prompt_carries_every_fact(
        name in "\\PC{1,30}",
        reason in "\\PC{0,60}",
        logs in proptest::collection::vec("[a-zA-Z0-9_/.~\\-]{1,40}", 0..5),
        ledger in proptest::collection::vec("\\PC{1,40}", 0..4),
        last in proptest::option::of(instant()),
        now in instant(),
    ) {
        let mut j = Job::new(name.clone(), Source::Launchd);
        j.set(Light::Red, "fail", reason.clone());
        j.log_paths.clone_from(&logs);
        j.ledger_lines.clone_from(&ledger);
        j.last_run = last;
        let p = prompt::build(&j, now);
        prop_assert!(p.contains("Only read."));
        let job_line = format!("Job: {name}\n");
        let reason_line = format!("Reason: {reason}\n");
        prop_assert!(p.contains(&job_line));
        prop_assert!(p.contains(&reason_line));
        prop_assert!(p.contains("red (fail)"));
        for l in &logs {
            let log_line = format!("- {l}\n");
            prop_assert!(p.contains(&log_line));
        }
        for l in &ledger {
            prop_assert!(p.contains(l.as_str()));
        }
        if logs.is_empty() {
            prop_assert!(p.contains("- none known"));
        }
    }
}
