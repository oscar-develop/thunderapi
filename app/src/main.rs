// No console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod devtools;
mod gallery;
mod highlight;
mod home;
mod hosting;
mod i18n;
mod integrations;
mod logging;
mod perf;
mod preferences;
mod remote_repos;
mod repo;
mod shell;
mod ssh;
mod system;
mod theme;
mod update;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, IconData, ViewportBuilder};
use thunderapi_core::secrets::KeyringStore;
use thunderapi_core::storage;

use crate::shell::Shell;

#[derive(Default)]
struct Args {
    /// Repositories to open as tabs, on top of the ones restored.
    open: Vec<PathBuf>,
    /// Opens the components gallery instead of the repositories.
    gallery: bool,
    /// Saves a screenshot of the window and exits.
    screenshot: Option<PathBuf>,
    config_dir: Option<PathBuf>,
    /// Window size, so screenshots always come out the same.
    window: Option<[f32; 2]>,
    /// Clicks and text simulated before the screenshot.
    steps: Vec<devtools::Step>,
    /// Shows this view of the active repository: `status`, `history` or `search`.
    view: Option<String>,
}

const USAGE: &str = "Usage: thunderapi [<repository>...] [--open <repository>] [--view status|history|search] [--gallery] [--screenshot <file.png> [--click x,y | --double-click x,y | --right-click x,y | --type text | --drag x,y,x,y | --enter | --key ctrl+enter | --wait]...] [--window 1580x980] [--config-dir <folder>]";

impl Args {
    fn parse(mut args: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let mut parsed = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| anyhow::anyhow!("missing value for {arg}\n{USAGE}"))
            };
            match arg.as_str() {
                "--open" => parsed.open.push(PathBuf::from(value()?)),
                "--view" => parsed.view = Some(value()?),
                "--gallery" => parsed.gallery = true,
                "--screenshot" => parsed.screenshot = Some(PathBuf::from(value()?)),
                "--click" => parsed.steps.push(devtools::Step::click(&value()?)?),
                "--double-click" => parsed.steps.push(devtools::Step::double_click(&value()?)?),
                "--right-click" => parsed.steps.push(devtools::Step::right_click(&value()?)?),
                "--drag" => parsed.steps.push(devtools::Step::drag(&value()?)?),
                "--type" => parsed.steps.push(devtools::Step::Type(value()?)),
                "--key" => parsed.steps.push(devtools::Step::key(&value()?)?),
                "--enter" => parsed.steps.push(devtools::Step::Enter),
                "--wait" => parsed.steps.push(devtools::Step::Wait),
                "--config-dir" => parsed.config_dir = Some(PathBuf::from(value()?)),
                "--window" => {
                    let size = value()?;
                    let parsed_size = size
                        .split_once('x')
                        .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))
                        .ok_or_else(|| anyhow::anyhow!("--window 1580x980"))?;
                    parsed.window = Some(parsed_size);
                }
                "--help" | "-h" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                other if !other.starts_with("--") => parsed.open.push(PathBuf::from(other)),
                _ => anyhow::bail!("unknown option: {arg}\n{USAGE}"),
            }
        }
        Ok(parsed)
    }
}

pub fn app_icon() -> Option<IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/brand/icon-256.png"))
        .inspect_err(|e| log::error!("the icon cannot be read: {e}"))
        .ok()
}

/// Portable mode: if there's a `data` folder next to the executable, the settings go there
/// instead of the user's folder. Credentials stay with Git's helper or in the system keyring.
fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("data");
    dir.is_dir().then_some(dir)
}

/// The jobs git gives this same executable: answering a credentials question and writing the
/// to-do list of an interactive rebase. They run without a window and exit at once.
fn helper_mode() -> Option<i32> {
    if let Some(code) = thunderapi_git::askpass::client() {
        return Some(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--sequence-editor") {
        // `--sequence-editor <prepared todo> <git's todo>`: git waits for the file to change.
        let code = match (args.get(1), args.get(2)) {
            (Some(from), Some(to)) => match std::fs::copy(from, to) {
                Ok(_) => 0,
                Err(e) => {
                    eprintln!("thunderapi: cannot write {to}: {e}");
                    1
                }
            },
            _ => {
                eprintln!("thunderapi: --sequence-editor <from> <to>");
                2
            }
        };
        return Some(code);
    }
    None
}

fn main() -> anyhow::Result<()> {
    if let Some(code) = helper_mode() {
        std::process::exit(code);
    }
    let started = Instant::now();
    let args = Args::parse(std::env::args().skip(1))?;
    let dir = match args.config_dir.clone() {
        Some(dir) => dir,
        None => match portable_dir() {
            Some(dir) => dir,
            None => storage::default_dir()?,
        },
    };
    logging::init(&dir.join("logs"));
    log::info!("ThunderAPI {} starting", update::current());

    let mut viewport = ViewportBuilder::default()
        .with_title("ThunderAPI")
        .with_app_id("thunderapi")
        .with_inner_size(args.window.unwrap_or([1380.0, 860.0]))
        .with_min_inner_size([820.0, 520.0])
        .with_drag_and_drop(true);
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "ThunderAPI",
        options,
        Box::new(move |cc| {
            let secrets = Arc::new(KeyringStore::new("ThunderAPI"));
            let mut shell = Shell::new(&cc.egui_ctx, dir, secrets)?;
            shell.open_on_start = args.open.clone();
            shell.start_view = args.view.clone();
            if args.gallery {
                shell.open_gallery();
            }
            // Screenshots and the gallery are for development: no requests to the internet.
            shell.check_updates = !args.gallery && args.screenshot.is_none();
            Ok(Box::new(ThunderApp {
                shell,
                started: Some(started),
                screenshot: args
                    .screenshot
                    .map(|path| devtools::Screenshot::new(path, args.steps)),
                title_bar: theme::TitleBar::default(),
            }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("the window could not be opened: {e}"))
}

struct ThunderApp {
    shell: Shell,
    /// Consumed on the first frame, to record the startup time.
    started: Option<Instant>,
    screenshot: Option<devtools::Screenshot>,
    title_bar: theme::TitleBar,
}

impl eframe::App for ThunderApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.shell.logic(ctx);
        self.title_bar.sync(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.shell.perf.record(frame.info().cpu_usage);
        self.shell.ui(ui);
        if let Some(started) = self.started.take() {
            log::info!("first frame in {} ms", started.elapsed().as_millis());
        }
        if let Some(screenshot) = &mut self.screenshot {
            screenshot.step(ui.ctx());
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        if let Some(screenshot) = &mut self.screenshot {
            screenshot.simulate(input);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shell.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::Args;

    #[test]
    fn arguments() {
        let args = Args::parse(
            [
                "C:/repo", "--view", "history", "--window", "800x600", "--wait",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();
        assert_eq!(args.open, [std::path::PathBuf::from("C:/repo")]);
        assert_eq!(args.view.as_deref(), Some("history"));
        assert_eq!(args.window, Some([800.0, 600.0]));
        assert_eq!(args.steps.len(), 1);
        assert!(Args::parse(["--nope".to_owned()].into_iter()).is_err());
    }
}
