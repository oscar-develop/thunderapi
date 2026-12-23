//! What ThunderAPI asks of the operating system: file pickers, the file explorer, a terminal
//! and an editor. Nothing here waits: programs are started and left alone, and the pickers
//! answer through a channel.

use std::path::{Path, PathBuf};
use std::process::Command;

use thunderapi_core::link::Waker;

use tokio::sync::oneshot;

/// The user's folder. On WSL the one of Windows can be in the environment too: it isn't used.
pub fn home() -> PathBuf {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name).map_or_else(std::env::temp_dir, PathBuf::from)
}

/// Starts a program without waiting for it. On Windows, without a console window.
fn spawn(mut command: Command) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let child = command.spawn()?;
    // On Unix a program that ends stays in the list until someone asks for it.
    #[cfg(unix)]
    std::thread::spawn(move || { child }.wait());
    #[cfg(not(unix))]
    drop(child);
    Ok(())
}

/// Splits a command line typed in the settings into the program and its arguments. Double
/// quotes group words with spaces.
pub fn split_command(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

/// A user command with `{path}` (or the path at the end) and `{dir}` replaced.
fn user_command(line: &str, path: &Path, dir: &Path) -> Option<Command> {
    let words = split_command(line);
    let (program, rest) = words.split_first()?;
    let mut command = Command::new(program);
    let mut placed = false;
    for word in rest {
        if word.contains("{path}") || word.contains("{dir}") {
            placed |= word.contains("{path}");
            command.arg(
                word.replace("{path}", &path.to_string_lossy())
                    .replace("{dir}", &dir.to_string_lossy()),
            );
        } else {
            command.arg(word);
        }
    }
    if !placed && path != dir {
        command.arg(path);
    }
    command.current_dir(dir);
    Some(command)
}

/// Opens a folder in the file explorer.
#[cfg(target_os = "linux")]
pub use crate::desktop::open_folder;

/// Opens a folder in the file explorer.
#[cfg(not(target_os = "linux"))]
pub fn open_folder(dir: &Path) -> std::io::Result<()> {
    let mut command = Command::new(if cfg!(windows) { "explorer" } else { "open" });
    command.arg(dir);
    // explorer.exe returns 1 even when it works: it is not waited for.
    command.spawn().map(drop)
}

/// Shows a file selected in the file explorer.
#[cfg(target_os = "linux")]
pub use crate::desktop::reveal;

/// Shows a file selected in the file explorer.
#[cfg(not(target_os = "linux"))]
pub fn reveal(path: &Path) -> std::io::Result<()> {
    if cfg!(windows) {
        let mut command = Command::new("explorer");
        command.arg(format!("/select,{}", path.display()));
        return command.spawn().map(drop);
    }
    let mut command = Command::new("open");
    command.arg("-R").arg(path);
    command.spawn().map(drop)
}

/// Opens a file with the configured editor, or with the system's default program.
pub fn open_file(editor: &str, path: &Path, dir: &Path) -> std::io::Result<()> {
    if let Some(command) = user_command(editor, path, dir) {
        return spawn(command);
    }
    open_with_default(path, dir)
}

#[cfg(target_os = "linux")]
fn open_with_default(path: &Path, _dir: &Path) -> std::io::Result<()> {
    crate::desktop::open_file(path)
}

#[cfg(not(target_os = "linux"))]
fn open_with_default(path: &Path, dir: &Path) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/c", "start", ""]).arg(path);
        command
    } else {
        let mut command = Command::new("open");
        command.arg(path);
        command
    };
    command.current_dir(dir);
    spawn(command)
}

/// The path picked. If the window could not even be opened, the user is told.
fn chosen(answer: crate::chooser::Answer) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    if answer.is_err() {
        crate::desktop::notice(
            crate::i18n::tr(crate::i18n::NO_FILE_CHOOSER),
            crate::i18n::tr(crate::i18n::NO_FILE_CHOOSER_HELP),
            "sudo apt install zenity".to_owned(),
        );
    }
    answer.ok().flatten()
}

/// Asks for a folder without blocking the window.
pub fn pick_folder(
    runtime: &tokio::runtime::Handle,
    waker: Waker,
    start: Option<PathBuf>,
) -> oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = oneshot::channel();
    runtime.spawn(async move {
        let dialog = crate::chooser::dialog(start.filter(|s| s.is_dir()), "").await;
        let picked = chosen(crate::chooser::answer(dialog.pick_folder().await).await);
        let _ = tx.send(picked);
        waker();
    });
    rx
}

/// What a picked text file holds, with its name. `None`, cancelled.
pub type PickedText = Option<Result<(String, String), String>>;

/// Asks for a text file and reads it, without blocking the window.
pub fn pick_text(
    runtime: &tokio::runtime::Handle,
    waker: Waker,
    extensions: &'static [&'static str],
) -> oneshot::Receiver<PickedText> {
    const LARGEST: u64 = 32 * 1024 * 1024;
    let (tx, rx) = oneshot::channel();
    let picked = pick_file(runtime, std::sync::Arc::new(|| {}), extensions);
    runtime.spawn(async move {
        let result = match picked.await.ok().flatten() {
            None => None,
            Some(path) => Some(
                async {
                    let size = tokio::fs::metadata(&path).await?.len();
                    if size > LARGEST {
                        return Err(std::io::Error::other("more than 32 MB"));
                    }
                    let bytes = tokio::fs::read(&path).await?;
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    Ok((
                        name.unwrap_or_default(),
                        String::from_utf8_lossy(&bytes).into_owned(),
                    ))
                }
                .await
                .map_err(|e: std::io::Error| format!("{}: {e}", path.display())),
            ),
        };
        let _ = tx.send(result);
        waker();
    });
    rx
}

/// Asks where to save and writes it there, without blocking the window. `None`, cancelled.
pub fn save_file(
    runtime: &tokio::runtime::Handle,
    waker: Waker,
    name: String,
    bytes: Vec<u8>,
) -> oneshot::Receiver<Option<Result<PathBuf, String>>> {
    let (tx, rx) = oneshot::channel();
    runtime.spawn(async move {
        let picked = crate::chooser::dialog(None, &name).await.save_file().await;
        let result = match chosen(crate::chooser::answer_to_save(picked, &name).await) {
            Some(path) => Some(
                tokio::fs::write(&path, bytes)
                    .await
                    .map(|()| path.clone())
                    .map_err(|e| format!("{}: {e}", path.display())),
            ),
            None => None,
        };
        let _ = tx.send(result);
        waker();
    });
    rx
}

/// Asks for a file to open without blocking the window.
pub fn pick_file(
    runtime: &tokio::runtime::Handle,
    waker: Waker,
    extensions: &'static [&'static str],
) -> oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = oneshot::channel();
    runtime.spawn(async move {
        let picked = crate::chooser::dialog(None, "")
            .await
            .add_filter(extensions.join(", "), extensions)
            .add_filter("*", &["*"])
            .pick_file()
            .await;
        let _ = tx.send(chosen(crate::chooser::answer(picked).await));
        waker();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_split_like_a_shell() {
        assert_eq!(
            split_command(r#""C:\Program Files\Code\code.exe" --wait  -g"#),
            ["C:\\Program Files\\Code\\code.exe", "--wait", "-g"]
        );
        assert_eq!(split_command("  "), Vec::<String>::new());
        assert_eq!(split_command(r#"a "" b"#), ["a", "", "b"]);
    }
}
