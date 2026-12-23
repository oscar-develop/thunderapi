// No console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chooser;
mod collection;
// The same file as in ThunderGit: not everything in it is used here.
#[cfg(target_os = "linux")]
#[allow(dead_code)]
mod desktop;
mod devtools;
#[cfg(target_os = "linux")]
mod display;
mod help;
mod highlight;
mod home;
mod i18n;
mod logging;
mod perf;
mod preferences;
mod send;
mod shell;
mod system;
mod theme;
mod update;
mod widgets;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, IconData, ViewportBuilder};
use thunderapi_core::secrets::KeyringStore;
use thunderapi_core::storage;

use crate::shell::Shell;

#[derive(Default)]
struct Args {
    /// Collections to open as tabs, on top of the ones restored.
    open: Vec<PathBuf>,
    /// Saves a screenshot of the window and exits.
    screenshot: Option<PathBuf>,
    config_dir: Option<PathBuf>,
    /// Window size, so screenshots always come out the same.
    window: Option<[f32; 2]>,
    /// Clicks and text simulated before the screenshot.
    steps: Vec<devtools::Step>,
}

const USAGE: &str = "Usage: thunderapi [<collection>...] [--open <collection>] [--screenshot <file.png> [--click x,y | --double-click x,y | --right-click x,y | --type text | --drag x,y,x,y | --enter | --key ctrl+enter | --wait]...] [--window 1580x980] [--config-dir <folder>]";

/// A path given from a terminal, which can be `.` or `../other`: it is kept in the list, so it has
/// to mean the same from anywhere.
fn whole_path(path: &str) -> PathBuf {
    // On Windows `canonicalize` gives a form (`\\?\`) that other programs don't understand, and
    // `absolute` already resolves the `..`.
    let whole = if cfg!(windows) {
        std::path::absolute(path)
    } else {
        std::fs::canonicalize(path).or_else(|_| std::path::absolute(path))
    };
    whole.unwrap_or_else(|_| PathBuf::from(path))
}

impl Args {
    fn parse(mut args: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let mut parsed = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or_else(|| anyhow::anyhow!("missing value for {arg}\n{USAGE}"))
            };
            match arg.as_str() {
                "--open" => parsed.open.push(whole_path(&value()?)),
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
                other if !other.starts_with("--") => parsed.open.push(whole_path(other)),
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
/// instead of the user's folder. Secrets stay in the system keyring.
fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("data");
    dir.is_dir().then_some(dir)
}

/// The command line. On Linux a path may not be valid text, and `std::env::args` would panic.
fn arguments() -> impl Iterator<Item = String> {
    std::env::args_os().map(|arg| arg.to_string_lossy().into_owned())
}

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    display::ensure();
    let started = Instant::now();
    let args = Args::parse(arguments().skip(1))?;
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
            #[cfg(target_os = "linux")]
            desktop::init(&cc.egui_ctx);
            let secrets = Arc::new(KeyringStore::new("ThunderAPI"));
            let mut shell = Shell::new(&cc.egui_ctx, dir, secrets)?;
            shell.open_on_start = args.open.clone();
            // Screenshots are for development: no requests to the internet.
            shell.check_updates = args.screenshot.is_none();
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
        #[cfg(target_os = "linux")]
        desktop::ui(ui.ctx());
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
            ["C:/api", "--window", "800x600", "--wait"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(args.open, [super::whole_path("C:/api")]);
        let here = super::whole_path(".");
        assert!(here.is_absolute() && here.file_name().is_some(), "{here:?}");
        assert_eq!(args.window, Some([800.0, 600.0]));
        assert_eq!(args.steps.len(), 1);
        assert!(Args::parse(["--nope".to_owned()].into_iter()).is_err());
    }
}
