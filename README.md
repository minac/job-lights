# Job lights

A small macOS Dock app that shows a traffic light for the last run of each scheduled job on this Mac. It reads files and `launchctl list`. It never starts, stops or edits a job, and it never runs Claude.

![Job lights window](docs/screenshot.png)

Each row has a **Copy prompt** button. It copies a prompt for Claude Code with the job's config path, log paths, ledger lines and last result, so Claude can read the logs and say whether the job works.

## Config file

The app works without a config file. Then it shows:

- every plist in `~/Library/LaunchAgents` except `com.apple.*`, with its state from `launchctl list`,
- the Claude desktop and Claude cloud scheduled tasks.

A section shows only when it has at least one scheduled job. A source that finds no jobs, or can't read them, takes no space.

To change that, copy `config.example.toml` to `~/.config/job-lights/config.toml`, or point `$JOB_LIGHTS_CONFIG` at another file. Every key is optional, and the example documents each one. The app reads the file once at start, so restart it after an edit. If the file is broken, the app uses the defaults and shows the error in the status bar.

With the file you can:

- pick the second clock's time zone (`timezone`, an IANA name like `Europe/Lisbon`). Without it, the app uses the Mac's zone.
- filter launchd labels with `include_prefixes` and `exclude_prefixes`. The row name drops the matching include prefix.
- point at a run ledger that your wrapper script writes, one JSON line per run.
- add rules per job: extra log files for the prompt, a display name, and the checks in the next section.
- turn off the Claude desktop, Claude cloud or ChatGPT rows, and set the Claude folders.

## What it reads

- **launchd**: the plists in `agents_dir`, `launchctl list`, and the files that the config names (ledger, outcome logs, heartbeat logs, marker files).
- **Claude desktop tasks**: `scheduled-tasks.json` and the run records (`local_*.json`) under `~/Library/Application Support/Claude/{claude-code-sessions,local-agent-mode-sessions}/`.
- **Claude cloud tasks**: there's no documented API for a local app. The app shows the newest output of a `RemoteTrigger list` call that it finds in the local Claude Code transcripts (`<config dir>/projects/*/*.jsonl`), and says how old that snapshot is. The config dir is `claude.config_dir`, else `$CLAUDE_CONFIG_DIR`, else `~/.claude`. An app started from the Dock doesn't see your shell's variables, so set `claude.config_dir` if you use another folder.
- **ChatGPT tasks**: OpenAI has no public Tasks API. The app only checks whether the ChatGPT app's task cache folder has files. It finds no jobs, so the section stays hidden.
- **Grok tasks**: the section stays hidden, because the app can't list any jobs. Grok Tasks (grok.com) and Grok Bot routines run in xAI's cloud, and xAI documents no API that lists them or their runs. The Grok Bot desktop app (`/Applications/Grok Bot.app`) keeps no task list on disk, so the app only checks that `~/Library/Application Support/Grok Bot` exists and puts it in the copy prompt. Run history is only visible in the Grok Bot app and on grok.com.

## Light rules

- **Green**: the last run worked. For a KeepAlive service, it has a PID.
- **Yellow**: the last run worked but only partly. A job with an `outcome_log` is yellow when the latest line of any source in the window has a `yellow` outcome. A Claude desktop task is yellow when its last run ended `blocked`. A cloud task is yellow when its last run was `abandoned`. A job with a `heartbeat_log` is yellow when its last check found problems.
- **Red**: the label isn't loaded, a KeepAlive service has no PID, the last exit status isn't 0, the last ledger run failed, the job missed its window, or an outcome log has a `red` outcome.
- **Grey**: no data, or the task is paused (the row says "paused"). A job outside the ledger that last exited 0 is grey, because `launchctl list` shows 0 for a job that never ran too.

A job misses its window in two ways, set with `missed`:

- **Age**: no ledger run in `max_age_hours`. `weekdays` and `hours` limit when the rule applies, in the configured time zone.
- **Marker**: once a period is due, a file named after the previous period must exist. `{prev_iso_week}` gives `2026-W52`, and `{prev_month}` gives `2026-12`. A weekly marker is due from `due_weekday` at `due_hour`. A monthly marker is due from `due_day`.

Exit 0 can lie, so for a job with an `outcome_log` the outcomes decide the light, not the ledger result alone.

## Install

```
./run.sh install   # builds target/JobLights.app and copies it to ~/Applications
./run.sh dev       # runs from source
./run.sh demo      # runs with made-up rows, reads nothing on the Mac
```

Then drag `~/Applications/JobLights.app` to the Dock.

## Development

`./run.sh check` runs what CI runs: `cargo fmt --check`, clippy with warnings as errors, and every test.

- **Lints**: `Cargo.toml` forbids `unsafe`, denies `clippy::all`, `unwrap` and `panic` outside tests, and warns on the pedantic set. An exception is an `#[expect(..., reason = "...")]`, which fails the build once it's no longer needed.
- **Unit tests** sit next to the code and use real line shapes from `tests/fixtures/`.
- **End-to-end tests** (`tests/end_to_end.rs`) lay the fixtures out the way each app writes them and run the real readers. Every row any source returns must have a name, a status, a reason when coloured, and a copy prompt that carries them.
- **Property tests** (`tests/properties.rs`, proptest) feed the parsers random and near-valid input, since other programs write those files. They check that nothing panics, the clock text keeps its shape for any time, and the prompt keeps every fact for any job.
- **Compile-time checks**: `Source::ALL` must hold every source once, in order, or the build fails.

The window is the only part without tests. `src/main.rs` only draws what the library returns.

To change the icon, edit `packaging/icon/icon.svg` (or copy `icon-b.svg` or `icon-c.svg` over it), then run `packaging/icon/build-icon.sh`. It needs `rsvg-convert` (`brew install librsvg`).

To save a screenshot without the macOS screen-recording permission, run the binary with `JOB_LIGHTS_SCREENSHOT=/path/shot.png`. The app saves one frame after the first load, then quits. With `JOB_LIGHTS_DEMO=1` too, that's how `docs/screenshot.png` is made.
