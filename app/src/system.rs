//! What ThunderAPI asks of the operating system: file pickers, the file explorer, a terminal
//! and an editor. Nothing here waits: programs are started and left alone, and the pickers
//! answer through a channel.

use std::path::{Path, PathBuf};
use std::process::Command;

use thunderapi_core::link::Waker;

use tokio::sync::oneshot;

/// Starts a program without waiting for it. On Windows, without a console window.
fn spawn(mut command: Command) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map(drop)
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
pub fn open_folder(dir: &Path) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        Command::new("explorer")
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    command.arg(dir);
    // explorer.exe returns 1 even when it works: it is not waited for.
    command.spawn().map(drop)
}

/// Shows a file selected in the file explorer.
pub fn reveal(path: &Path) -> std::io::Result<()> {
    if cfg!(windows) {
        let mut command = Command::new("explorer");
        command.arg(format!("/select,{}", path.display()));
        return command.spawn().map(drop);
    }
    if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg("-R").arg(path);
        return command.spawn().map(drop);
    }
    open_folder(path.parent().unwrap_or(path))
}

/// Opens a file with the configured editor, or with the system's default program.
pub fn open_file(editor: &str, path: &Path, dir: &Path) -> std::io::Result<()> {
    if let Some(command) = user_command(editor, path, dir) {
        return spawn(command);
    }
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/c", "start", ""]).arg(path);
        command
    } else if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(path);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    };
    command.current_dir(dir);
    spawn(command)
}

/// Asks for a folder without blocking the window.
pub fn pick_folder(
    runtime: &tokio::runtime::Handle,
    waker: Waker,
    start: Option<PathBuf>,
) -> oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = oneshot::channel();
    runtime.spawn(async move {
        let mut dialog = rfd::AsyncFileDialog::new();
        if let Some(start) = start.filter(|s| s.is_dir()) {
            dialog = dialog.set_directory(start);
        }
        let picked = dialog.pick_folder().await.map(|h| h.path().to_owned());
        let _ = tx.send(picked);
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
        let picked = rfd::AsyncFileDialog::new()
            .add_filter(extensions.join(", "), extensions)
            .add_filter("*", &["*"])
            .pick_file()
            .await
            .map(|h| h.path().to_owned());
        let _ = tx.send(picked);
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
