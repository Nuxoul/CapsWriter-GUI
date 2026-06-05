use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();

pub(crate) fn init(root: &Path) {
    let path = root.join("CapsWriter-GUI.log");
    match OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
    {
        Ok(file) => {
            let _ = LOG_FILE.set(Mutex::new(file));
            info(format!("log initialized: {}", path.display()));
        }
        Err(_) => {}
    }
}

pub(crate) fn info(message: impl AsRef<str>) {
    write_line("INFO", message.as_ref());
}

pub(crate) fn error(message: impl AsRef<str>) {
    write_line("ERROR", message.as_ref());
}

fn write_line(level: &str, message: &str) {
    let Some(file) = LOG_FILE.get() else {
        return;
    };
    let Ok(mut file) = file.lock() else {
        return;
    };
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or_default();
    let _ = writeln!(file, "[{ts:.3}] {level} {message}");
    let _ = file.flush();
}
