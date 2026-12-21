//! What ThunderAPI asks of the operating system: file pickers, the file explorer, a terminal
//! and an editor. Nothing here waits: programs are started and left alone, and the pickers
//! answer through a channel.

use std::path::{Path, PathBuf};
use std::process::Command;

use thunderapi_core::link::Waker;
use thunderapi_core::settings::{Settings, TerminalKind};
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

/// Windows' "Open with" dialog for a file: the user picks the program, once or always.
pub fn open_with(path: &Path) -> std::io::Result<()> {
    let mut command = Command::new("rundll32.exe");
    command
        .arg("shell32.dll,OpenAs_RunDLL")
        .arg(path.to_string_lossy().replace('/', "\\"));
    command.spawn().map(drop)
}

/// Git Bash, from the Git for Windows that `git_exe` belongs to (`…\Git\cmd\git.exe`,
/// `…\Git\mingw64\bin\git.exe`), or from the usual install folders.
pub fn git_bash(git_exe: &Path) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let resolved = if git_exe.is_absolute() {
        Some(git_exe.to_owned())
    } else {
        which("git.exe")
    };
    let from_git = resolved.and_then(|exe| {
        exe.ancestors()
            .skip(1)
            .take(4)
            .map(|dir| dir.join("git-bash.exe"))
            .find(|p| p.is_file())
    });
    from_git.or_else(|| {
        ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .flat_map(|base| {
                let base = PathBuf::from(base);
                [
                    base.join("Git").join("git-bash.exe"),
                    base.join("Programs").join("Git").join("git-bash.exe"),
                ]
            })
            .find(|p| p.is_file())
    })
}

/// In a new console window (cmd's `start`), a program with its arguments.
fn console(program: &str, args: &[&str], dir: &Path) -> std::io::Result<()> {
    let mut command = Command::new("cmd");
    command
        .args(["/c", "start", "", program])
        .args(args)
        .current_dir(dir);
    spawn(command)
}

/// Opens a terminal in the folder, the one chosen in the settings. `Auto` is Git Bash when it
/// is there, as in SourceTree.
pub fn open_terminal(settings: &Settings, git_exe: &Path, dir: &Path) -> std::io::Result<()> {
    let kind = settings.terminal_kind;
    if kind == TerminalKind::Custom
        && let Some(command) = user_command(&settings.terminal, dir, dir)
    {
        // A terminal needs its own window: no CREATE_NO_WINDOW here.
        return { command }.spawn().map(drop);
    }
    if cfg!(windows) {
        if matches!(kind, TerminalKind::Auto | TerminalKind::GitBash)
            && let Some(bash) = git_bash(git_exe)
        {
            let mut command = Command::new(bash);
            command
                .arg(format!("--cd={}", dir.display()))
                .current_dir(dir);
            return command.spawn().map(drop);
        }
        match kind {
            TerminalKind::PowerShell => {
                let program = if which("pwsh.exe").is_some() {
                    "pwsh.exe"
                } else {
                    "powershell.exe"
                };
                return console(program, &["-NoExit"], dir);
            }
            TerminalKind::Cmd => return console("cmd.exe", &["/K"], dir),
            _ => {}
        }
        if which("wt.exe").is_some() {
            let mut command = Command::new("wt.exe");
            command.arg("-d").arg(dir);
            return command.spawn().map(drop);
        }
        let mut command = Command::new("cmd");
        command
            .args(["/c", "start", "", "cmd.exe", "/K"])
            .current_dir(dir);
        return spawn(command);
    }
    if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.args(["-a", "Terminal"]).arg(dir);
        return command.spawn().map(drop);
    }
    let mut command = Command::new("x-terminal-emulator");
    command.current_dir(dir);
    command.spawn().map(drop)
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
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

/// Asks where to save a file without blocking the window.
pub fn save_file(
    runtime: &tokio::runtime::Handle,
    waker: Waker,
    name: String,
    extension: &'static str,
) -> oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = oneshot::channel();
    runtime.spawn(async move {
        let picked = rfd::AsyncFileDialog::new()
            .set_file_name(name)
            .add_filter(extension, &[extension])
            .save_file()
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
