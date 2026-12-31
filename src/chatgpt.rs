//! ChatGPT Tasks. OpenAI documents no API for them, and the job lights don't scrape the
//! web app or read cookies. The macOS app has an "automation-repository-*" cache folder;
//! this module only counts its files and never parses them.

use std::path::Path;

use crate::model::{Job, Light, Source};

pub fn job_from_cache(file_count: Option<usize>, dir: Option<&str>) -> Job {
    let mut job = Job::placeholder("ChatGPT tasks", Source::ChatGpt);
    let reason = match file_count {
        None => "no local data: no ChatGPT app cache for tasks, and OpenAI has no public Tasks API".to_string(),
        Some(0) => "no local data: the ChatGPT app's task cache folder is empty, and OpenAI has no public Tasks API".to_string(),
        Some(n) => format!("the ChatGPT app caches {n} task file(s) in an undocumented format; not parsed"),
    };
    job.set(Light::Grey, "no data", reason);
    job.log_paths.extend(dir.map(String::from));
    job
}

#[must_use]
pub fn collect(home: &Path) -> Job {
    let base = home.join("Library/Application Support/com.openai.chat");
    let cache = std::fs::read_dir(&base)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("automation-repository-"))
        });
    let count = cache
        .as_ref()
        .map(|d| std::fs::read_dir(d).map_or(0, std::iter::Iterator::count));
    let dir = cache.map(|d| d.display().to_string());
    job_from_cache(count, dir.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_grey() {
        for c in [None, Some(0), Some(3)] {
            assert_eq!(job_from_cache(c, None).light, Light::Grey);
        }
        assert!(job_from_cache(Some(0), None).reason.contains("empty"));
    }
}
