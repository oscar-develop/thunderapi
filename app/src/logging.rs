//! The log: to the standard error output and to a file that rotates, so a problem a user
//! reports can be looked at afterwards.
//!
//! `logs/thunderapi.log` grows up to [`MAX_BYTES`]; then it becomes `thunderapi.1.log`, the
//! previous one `thunderapi.2.log`, and so on up to [`KEEP`] old files. `RUST_LOG` still changes
//! the level, as with `env_logger`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use log::{Log, Metadata, Record};

pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const KEEP: usize = 3;
const NAME: &str = "thunderapi";

struct Rotating {
    dir: PathBuf,
    file: Option<File>,
    written: u64,
}

impl Rotating {
    fn open(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        let path = current(dir);
        let written = std::fs::metadata(&path).map_or(0, |m| m.len());
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self {
            dir: dir.to_owned(),
            file,
            written,
        }
    }

    fn write(&mut self, line: &str) {
        if self.written + line.len() as u64 > MAX_BYTES {
            self.rotate();
        }
        if let Some(file) = &mut self.file
            && file.write_all(line.as_bytes()).is_ok()
        {
            self.written += line.len() as u64;
        }
    }

    fn rotate(&mut self) {
        self.file = None;
        rotate(&self.dir);
        self.written = 0;
        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(current(&self.dir))
            .ok();
    }
}

fn current(dir: &Path) -> PathBuf {
    dir.join(format!("{NAME}.log"))
}

fn old(dir: &Path, n: usize) -> PathBuf {
    dir.join(format!("{NAME}.{n}.log"))
}

/// Moves each file one place back and drops the oldest.
pub fn rotate(dir: &Path) {
    let _ = std::fs::remove_file(old(dir, KEEP));
    for n in (1..KEEP).rev() {
        let _ = std::fs::rename(old(dir, n), old(dir, n + 1));
    }
    let _ = std::fs::rename(current(dir), old(dir, 1));
}

struct Logger {
    filter: env_logger::Logger,
    file: Mutex<Rotating>,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        self.filter.enabled(metadata)
    }

    fn log(&self, record: &Record<'_>) {
        if !self.filter.matches(record) {
            return;
        }
        // Errors and warnings also go to the console; the rest only when RUST_LOG asks.
        self.filter.log(record);
        let line = format!(
            "{} {:<5} {}: {}\n",
            jiff::Timestamp::now().strftime("%Y-%m-%d %H:%M:%S%.3f"),
            record.level(),
            record.target(),
            record.args()
        );
        self.file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write(&line);
    }

    fn flush(&self) {
        if let Some(file) = &mut self
            .file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .file
        {
            let _ = file.flush();
        }
    }
}

/// Installs the logger. Called once, before the window opens.
pub fn init(dir: &Path) {
    let filter = env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("warn,thunderapi=info,thunderapi_git=info,thunderapi_core=info"),
    )
    .build();
    let level = filter.filter();
    let logger = Logger {
        filter,
        file: Mutex::new(Rotating::open(dir)),
    };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_rotate_and_the_oldest_goes() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = Rotating::open(dir.path());
        let line = "x".repeat(1024) + "\n";
        for _ in 0..(MAX_BYTES as usize / line.len()) * (KEEP + 2) {
            log.write(&line);
        }
        assert!(current(dir.path()).exists());
        for n in 1..=KEEP {
            let size = std::fs::metadata(old(dir.path(), n)).unwrap().len();
            assert!(size <= MAX_BYTES && size > MAX_BYTES / 2, "{n}: {size}");
        }
        assert!(!old(dir.path(), KEEP + 1).exists());
    }
}
