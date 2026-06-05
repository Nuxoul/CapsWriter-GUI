use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::util::apply_hidden_process_flags;

const SETTINGS_FILE: &str = "CapsWriter-GUI.settings";
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "CapsWriterOfflineGUI";
const TASK_NAME: &str = "CapsWriterOfflineGUI";

#[derive(Clone)]
pub(crate) struct GuiSettings {
    pub(crate) auto_launch: bool,
    pub(crate) silent_start: bool,
    pub(crate) auto_start_service: bool,
    pub(crate) close_to_background: bool,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            auto_launch: false,
            silent_start: false,
            auto_start_service: true,
            close_to_background: false,
        }
    }
}

impl GuiSettings {
    pub(crate) fn load(root: &Path) -> Self {
        let mut settings = Self::default();
        let text = fs::read_to_string(root.join(SETTINGS_FILE)).unwrap_or_default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = parse_bool(value);
            match key.trim() {
                "auto_launch" => settings.auto_launch = value,
                "silent_start" => settings.silent_start = value,
                "auto_start_service" => settings.auto_start_service = value,
                "close_to_background" => settings.close_to_background = value,
                _ => {}
            }
        }
        settings
    }

    pub(crate) fn save(&self, root: &Path) -> Result<(), String> {
        let text = format!(
            "auto_launch={}\nsilent_start={}\nauto_start_service={}\nclose_to_background={}\n",
            self.auto_launch, self.silent_start, self.auto_start_service, self.close_to_background
        );
        fs::write(root.join(SETTINGS_FILE), text).map_err(|err| format!("保存 GUI 设置失败：{err}"))
    }

    pub(crate) fn apply_auto_launch(&self) -> Result<(), String> {
        if self.auto_launch {
            set_auto_launch(self.silent_start)
        } else {
            remove_auto_launch()
        }
    }
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn set_auto_launch(silent_start: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| format!("读取当前 exe 路径失败：{err}"))?;
    let mut command = quote_path(&exe);
    if silent_start {
        command.push_str(" --silent");
    }

    let _ = remove_run_key();

    let mut task = Command::new("schtasks");
    apply_hidden_process_flags(&mut task);
    let status = task
        .args([
            "/Create", "/TN", TASK_NAME, "/SC", "ONLOGON", "/RL", "HIGHEST", "/F", "/TR",
        ])
        .arg(command)
        .status()
        .map_err(|err| format!("创建开机自启计划任务失败：{err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("创建开机自启计划任务失败：schtasks 返回 {status}"))
    }
}

fn remove_auto_launch() -> Result<(), String> {
    let mut first_error = None;

    let mut task = Command::new("schtasks");
    apply_hidden_process_flags(&mut task);
    let task_status = task
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .status()
        .map_err(|err| format!("删除开机自启计划任务失败：{err}"));
    if let Err(err) = task_status {
        first_error = Some(err);
    }

    if let Err(err) = remove_run_key() {
        first_error.get_or_insert(err);
    }

    if let Some(err) = first_error {
        Err(err)
    } else {
        Ok(())
    }
}

fn remove_run_key() -> Result<(), String> {
    let mut reg = Command::new("reg");
    apply_hidden_process_flags(&mut reg);
    let status = reg
        .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
        .status()
        .map_err(|err| format!("删除旧版开机自启注册表项失败：{err}"))?;
    if status.success() { Ok(()) } else { Ok(()) }
}

fn quote_path(path: &PathBuf) -> String {
    format!("\"{}\"", path.display())
}
