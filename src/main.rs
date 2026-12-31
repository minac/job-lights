mod style;

use job_lights::{claude, config, demo, launchd, model, prompt, timefmt};

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use eframe::egui;

use config::Config;
use model::{Job, Light};

/// Reads every enabled source once. The cloud scanner keeps state so that later calls
/// only re-read transcripts that changed.
fn collect_all(cfg: &Config, scanner: &mut claude::CloudScanner) -> (Vec<Job>, DateTime<Utc>) {
    let now = Utc::now();
    if std::env::var_os("JOB_LIGHTS_DEMO").is_some() {
        return (demo::jobs(now), now);
    }
    let mut jobs = Vec::new();
    if cfg.launchd.enabled {
        jobs.extend(launchd::collect(&cfg.launchd, now, timefmt::zone()));
    }
    if cfg.claude.desktop {
        jobs.extend(claude::collect_desktop(&config::expand(
            &cfg.claude.app_support_dir,
        )));
    }
    if cfg.claude.cloud_snapshots
        && let Some(snap) = scanner.scan(&claude::config_dir(&cfg.claude))
    {
        jobs.extend(claude::cloud_jobs(&snap, now));
    }
    (jobs, now)
}

struct App {
    requests: Sender<()>,
    results: Receiver<(Vec<Job>, DateTime<Utc>)>,
    jobs: Vec<Job>,
    updated: Option<DateTime<Utc>>,
    loading: bool,
    /// The worker thread is gone (it panicked), so nothing will refresh again.
    stopped: bool,
    refresh_every: Duration,
    /// Why the config file couldn't be used, shown in the status bar.
    config_error: Option<String>,
    clipboard: Option<arboard::Clipboard>,
    copied: Option<(String, Instant)>,
    /// JOB_LIGHTS_SCREENSHOT=<file.png>: save one frame after the first load, then quit.
    /// macOS screen capture needs a permission; this path doesn't.
    screenshot_to: Option<PathBuf>,
    frames_since_load: u32,
}

impl App {
    fn new(ctx: egui::Context, cfg: Config, config_error: Option<String>) -> Self {
        let (req_tx, req_rx) = channel::<()>();
        let (res_tx, res_rx) = channel();
        let refresh_every = Duration::from_secs(cfg.refresh_seconds.max(1));
        // The worker owns the refresh timer: it reads, then waits for a click or the
        // interval. The window only repaints when a result arrives.
        std::thread::spawn(move || {
            let mut scanner = claude::CloudScanner::default();
            loop {
                if res_tx.send(collect_all(&cfg, &mut scanner)).is_err() {
                    break;
                }
                ctx.request_repaint();
                if let Err(RecvTimeoutError::Disconnected) = req_rx.recv_timeout(refresh_every) {
                    break;
                }
            }
        });
        App {
            requests: req_tx,
            results: res_rx,
            jobs: Vec::new(),
            updated: None,
            loading: true,
            stopped: false,
            refresh_every,
            config_error,
            clipboard: arboard::Clipboard::new().ok(),
            copied: None,
            screenshot_to: std::env::var_os("JOB_LIGHTS_SCREENSHOT").map(PathBuf::from),
            frames_since_load: 0,
        }
    }

    fn refresh(&mut self) {
        if !self.loading {
            self.loading = true;
            let _ = self.requests.send(());
        }
    }

    fn copy(&mut self, job: &Job) {
        let text = prompt::build(job, self.updated.unwrap_or_else(Utc::now));
        let ok = self
            .clipboard
            .as_mut()
            .is_some_and(|c| c.set_text(text).is_ok());
        let msg = if ok {
            format!("Copied the prompt for {}", job.name)
        } else {
            "Couldn't reach the clipboard".to_string()
        };
        self.copied = Some((msg, Instant::now()));
    }

    fn maybe_screenshot(&mut self, ctx: &egui::Context) {
        if self.updated.is_none() {
            return;
        }
        let Some(path) = self.screenshot_to.clone() else {
            return;
        };
        self.frames_since_load += 1;
        // A few frames let fonts and layout settle before the capture.
        if self.frames_since_load != 5 {
            return;
        }
        let cb = egui::ScreenshotCallback::new(move |img: std::sync::Arc<egui::ColorImage>| {
            let [w, h] = img.resolution();
            let bytes: Vec<u8> = img
                .pixels()
                .iter()
                .flat_map(eframe::egui::Color32::to_array)
                .collect();
            let size = u32::try_from(w).ok().zip(u32::try_from(h).ok());
            let code = match size
                .and_then(|(w, h)| image::RgbaImage::from_raw(w, h, bytes))
                .map(|i| i.save(&path))
            {
                Some(Ok(())) => 0,
                _ => 1,
            };
            std::process::exit(code);
        });
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
    }
}

/// How long the "Copied" note stays in the status bar.
const COPIED_FOR: Duration = Duration::from_secs(4);

fn color(l: Light) -> egui::Color32 {
    match l {
        Light::Green => egui::Color32::from_rgb(52, 199, 89),
        Light::Yellow => egui::Color32::from_rgb(255, 196, 0),
        Light::Red => egui::Color32::from_rgb(255, 59, 48),
        Light::Grey => egui::Color32::from_rgb(142, 142, 147),
    }
}

/// One job: light, name, status, last run and the copy button, then the reason below.
/// Returns true when the copy button was clicked.
fn draw_row(ui: &mut egui::Ui, job: &Job, now: DateTime<Utc>) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 5.5, color(job.light));
        ui.label(egui::RichText::new(&job.name).strong());
        ui.label(egui::RichText::new(&job.status).color(color(job.light)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            clicked = ui.small_button("Copy prompt").clicked();
            ui.add_space(6.0);
            let when = job
                .last_run
                .map_or("—".to_string(), |t| timefmt::both(t, now));
            ui.label(egui::RichText::new(when).weak());
        });
    });
    ui.horizontal(|ui| {
        ui.add_space(22.0);
        ui.add(egui::Label::new(egui::RichText::new(&job.reason).small().weak()).wrap());
    });
    ui.add_space(4.0);
    clicked
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        loop {
            match self.results.try_recv() {
                Ok((mut jobs, at)) => {
                    // Stable, so each source keeps its own order inside its section.
                    jobs.sort_by_key(|j| j.source);
                    self.jobs = jobs;
                    self.updated = Some(at);
                    self.loading = false;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.stopped = true;
                    self.loading = false;
                    break;
                }
            }
        }

        egui::Panel::top("bar").show(root, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Job lights");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!self.loading && !self.stopped, egui::Button::new("Refresh"))
                        .clicked()
                    {
                        self.refresh();
                    }
                    let text = match (self.loading, self.updated) {
                        (true, _) => "reading…".to_string(),
                        (false, Some(t)) => format!("updated {}", timefmt::both(t, t)),
                        (false, None) => String::new(),
                    };
                    ui.label(egui::RichText::new(text).weak());
                });
            });
            ui.add_space(6.0);
        });

        egui::Panel::bottom("status").show(root, |ui| {
            let text = match (&self.copied, &self.config_error) {
                _ if self.stopped => egui::RichText::new(
                    "Reading stopped after an internal error, so the lights won't update. Restart the app.",
                )
                .color(color(Light::Red)),
                (Some((m, at)), _) if at.elapsed() < COPIED_FOR => {
                    ctx.request_repaint_after(COPIED_FOR.saturating_sub(at.elapsed()));
                    egui::RichText::new(m.clone()).weak()
                }
                (_, Some(e)) => {
                    egui::RichText::new(format!("Config not used: {e}")).color(color(Light::Red))
                }
                _ => egui::RichText::new(format!(
                    "Read-only. Auto refresh every {} s.",
                    self.refresh_every.as_secs()
                ))
                .weak(),
            };
            ui.add(egui::Label::new(text.small()).wrap());
        });

        let mut to_copy: Option<Job> = None;
        let now = self.updated.unwrap_or_else(Utc::now);
        egui::CentralPanel::default().show(root, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for rows in self.jobs.chunk_by(|a, b| a.source == b.source) {
                        let Some(first) = rows.first() else { continue };
                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new(first.source.label().to_uppercase())
                                .small()
                                .strong()
                                .weak(),
                        );
                        ui.add_space(2.0);
                        ui.separator();
                        for job in rows {
                            if draw_row(ui, job, now) {
                                to_copy = Some(job.clone());
                            }
                        }
                    }
                });
        });
        if let Some(job) = to_copy {
            self.copy(&job);
        }
        self.maybe_screenshot(&ctx);
    }
}

fn main() -> eframe::Result {
    let (cfg, mut config_error) = config::load();
    match timefmt::Zone::from_config(cfg.timezone.as_deref()) {
        Ok(z) => timefmt::set_zone(z),
        Err(e) => config_error = Some(config_error.map_or(e.clone(), |old| format!("{old}; {e}"))),
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Job lights")
            // A screenshot run gets room for every demo row.
            .with_inner_size(if std::env::var_os("JOB_LIGHTS_SCREENSHOT").is_some() {
                [780.0, 1000.0]
            } else {
                [780.0, 760.0]
            })
            .with_min_inner_size([520.0, 300.0])
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../packaging/icon/icon-256.png"))
                    .expect("bundled icon is a valid PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "Job lights",
        options,
        Box::new(|cc| {
            style::apply(&cc.egui_ctx);
            Ok(Box::new(App::new(cc.egui_ctx.clone(), cfg, config_error)))
        }),
    )
}
