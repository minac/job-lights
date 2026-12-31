//! Grok Tasks and Grok Bot routines. Both run in xAI's cloud. xAI documents no API that
//! lists them or their runs, and the job lights don't scrape grok.com or read cookies.
//! The Grok Bot desktop app keeps no task or routine list on disk (its local state is UI
//! slices, chat transcripts and hashed-name blobs), so this module only checks whether
//! the app is installed and shows one grey row.

use std::path::Path;

use crate::model::{Job, Light, Source};

const APP: &str = "Grok Bot.app";
const DATA_DIR: &str = "Library/Application Support/Grok Bot";

pub fn job_from_probe(app_installed: bool, data_dir: Option<&str>) -> Job {
    let mut job = Job::placeholder("Grok tasks", Source::Grok);
    let reason = if app_installed || data_dir.is_some() {
        "no local data: Grok Bot keeps routines and their run history in the cloud, and xAI documents no API to list Grok Tasks or routines"
    } else {
        "no local data: no Grok Bot app on this Mac, and xAI documents no API to list Grok Tasks"
    };
    job.set(Light::Grey, "no data", reason);
    job.log_paths.extend(data_dir.map(String::from));
    job.context.extend([
        "Where the runs are: in the Grok Bot app, open a Bot's details, Details tab, Routines. On the phone, a routine's Run history shows Running, Succeeded or Failed with the reason. Grok Tasks on grok.com save each run as a conversation.".to_string(),
        "Don't open the app's Cookies, sand-secrets.json or chat transcript files, and don't call grok.com endpoints.".to_string(),
    ]);
    job
}

fn probe(home: &Path, system_apps: &Path) -> Job {
    let app_installed =
        system_apps.join(APP).exists() || home.join("Applications").join(APP).exists();
    let data = home.join(DATA_DIR);
    let data_dir = data.is_dir().then(|| data.display().to_string());
    job_from_probe(app_installed, data_dir.as_deref())
}

#[must_use]
pub fn collect(home: &Path) -> Job {
    probe(home, Path::new("/Applications"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_home() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grok-home")
    }

    #[test]
    fn always_grey() {
        for (app, dir) in [(false, None), (true, None), (true, Some("/x"))] {
            let j = job_from_probe(app, dir);
            assert_eq!((j.light, j.source), (Light::Grey, Source::Grok));
        }
        assert!(
            job_from_probe(false, None)
                .reason
                .contains("no Grok Bot app")
        );
        assert!(job_from_probe(true, None).reason.contains("in the cloud"));
    }

    #[test]
    fn data_folder_goes_to_the_prompt() {
        let home = fixture_home();
        let j = probe(&home, &home.join("no-apps"));
        let want = home.join(DATA_DIR).display().to_string();
        assert_eq!(j.log_paths, vec![want]);
        assert!(j.reason.contains("in the cloud"));
        assert!(j.context.iter().any(|c| c.contains("Run history")));
    }

    #[test]
    fn nothing_installed() {
        let empty = fixture_home().join("no-apps");
        let j = probe(&empty, &empty);
        assert_eq!(j.log_paths, [] as [std::string::String; 0]);
        assert!(j.reason.contains("no Grok Bot app"));
    }
}
