use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use eframe::egui;
use encoding_rs::GBK;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

pub(crate) fn decode_bytes(bytes: &[u8]) -> String {
    match String::from_utf8(bytes.to_vec()) {
        Ok(text) => text,
        Err(_) => {
            let (text, _, _) = GBK.decode(bytes);
            text.into_owned()
        }
    }
}

pub(crate) fn read_text(path: impl AsRef<Path>) -> String {
    fs::read(path)
        .map(|bytes| decode_bytes(&bytes))
        .unwrap_or_default()
}

pub(crate) fn clean_log_line(text: &str) -> String {
    strip_ansi(text)
        .replace('\r', "")
        .trim_end_matches('\n')
        .trim()
        .to_owned()
}

fn strip_ansi(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            output.push(ch);
        }
    }

    output
}

pub(crate) fn detect_root(override_root: Option<PathBuf>) -> PathBuf {
    if let Some(root) = override_root {
        return root;
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if looks_like_capswriter_root(dir) {
                return dir.to_path_buf();
            }

            let mut current = dir;
            for _ in 0..5 {
                if let Some(parent) = current.parent() {
                    if looks_like_capswriter_root(parent) {
                        return parent.to_path_buf();
                    }
                    current = parent;
                }
            }
        }
    }

    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) fn looks_like_capswriter_root(path: &Path) -> bool {
    path.join("start_server.exe").exists()
        && path.join("start_client.exe").exists()
        && path.join("config_client.py").exists()
        && path.join("config_server.py").exists()
}

pub(crate) fn root_missing(root: &Path) -> Vec<&'static str> {
    [
        "start_server.exe",
        "start_client.exe",
        "config_client.py",
        "config_server.py",
    ]
    .into_iter()
    .filter(|file| !root.join(file).exists())
    .collect()
}

pub(crate) fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

pub(crate) fn short_path(path: &Path) -> String {
    let text = path.display().to_string();
    if text.chars().count() <= 58 {
        return text;
    }
    let tail: String = text
        .chars()
        .rev()
        .take(54)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("...{tail}")
}

pub(crate) fn open_in_notepad(path: &Path) {
    let mut command = Command::new("notepad.exe");
    command.arg(path);
    apply_hidden_process_flags(&mut command);
    let _ = command.spawn();
}

pub(crate) fn open_in_explorer(path: &Path) {
    let mut command = Command::new("explorer.exe");
    command.arg(path);
    let _ = command.spawn();
}

pub(crate) fn apply_hidden_process_flags(command: &mut Command) {
    #[cfg(windows)]
    {
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }

    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

pub(crate) fn load_window_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory_with_format(
        include_bytes!("../../assets/icon.ico"),
        image::ImageFormat::Ico,
    )
    .ok()?
    .into_rgba8();
    let width = image.width();
    let height = image.height();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}
