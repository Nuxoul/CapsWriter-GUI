use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::audio::AudioMeter;
use crate::config::{
    ClientUiConfig, ConfigPage, EditableFile, HotFile, ServerUiConfig, ShortcutUiConfig,
    StructuredConfig, load_lines,
};
use crate::hotkey::{HotkeyMonitor, capture_pressed_shortcut, hotkey_state};
use crate::logger;
use crate::overlay::{self, OverlaySnapshot};
use crate::process::{LogEvent, LogKind, LogLine, ManagedProcess};
use crate::settings::GuiSettings;
use crate::theme;
use crate::tray::{TrayCommand, TrayController};
use crate::util::{
    decode_bytes, detect_root, format_duration, open_in_explorer, open_in_notepad, root_missing,
    short_path,
};
use crate::window_state;

const MAX_LOG_LINES: usize = 900;
const SERVER_READY_TIMEOUT: Duration = Duration::from_secs(150);

#[derive(Clone)]
pub(crate) struct CliOptions {
    root: Option<PathBuf>,
    autostart: Option<bool>,
    silent: bool,
}

impl CliOptions {
    pub(crate) fn parse() -> Self {
        let mut root = None;
        let mut autostart = None;
        let mut silent = false;
        let mut args = std::env::args_os().skip(1);

        while let Some(arg) = args.next() {
            if arg == "--no-autostart" {
                autostart = Some(false);
            } else if arg == "--autostart" {
                autostart = Some(true);
            } else if arg == "--silent" {
                silent = true;
            } else if arg == "--root" {
                root = args.next().map(PathBuf::from);
            }
        }

        Self {
            root,
            autostart,
            silent,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Run,
    Edit,
    About,
}

struct PendingJob {
    run_at: Instant,
    files: Vec<PathBuf>,
}

pub(crate) struct CapsWriterGui {
    root: PathBuf,
    tab: Tab,
    config_page: ConfigPage,
    server: ManagedProcess,
    client: ManagedProcess,
    file_jobs: Vec<ManagedProcess>,
    pending_client_start: Option<Instant>,
    pending_jobs: Vec<PendingJob>,
    server_ready: bool,
    auto_started: bool,
    autostart: bool,
    initial_silent: bool,
    initial_silent_applied: bool,
    tx: Sender<LogEvent>,
    rx: Receiver<LogEvent>,
    logs: VecDeque<LogLine>,
    settings: GuiSettings,
    settings_status: String,
    config: StructuredConfig,
    hot_file: HotFile,
    hot_entries: Vec<String>,
    hot_new: String,
    hot_dirty: bool,
    hot_status: String,
    editor_file: EditableFile,
    editor_text: String,
    editor_dirty: bool,
    editor_status: String,
    shortcut_capture: Option<usize>,
    hotkey_monitor: HotkeyMonitor,
    last_hotkey_monitor_event: u64,
    overlay: Arc<Mutex<OverlaySnapshot>>,
    overlay_visible_until: Instant,
    last_overlay_visible: bool,
    last_overlay_pressed: bool,
    audio_meter: AudioMeter,
    client_connection_log_window: Instant,
    client_connection_log_count: usize,
    tray: Option<TrayController>,
    exit_requested: Arc<AtomicBool>,
}

impl CapsWriterGui {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, cli: CliOptions) -> Self {
        theme::install(&cc.egui_ctx);

        let (tx, rx) = mpsc::channel();
        let root = detect_root(cli.root);
        logger::init(&root);
        let settings = GuiSettings::load(&root);
        let autostart = cli.autostart.unwrap_or(settings.auto_start_service);
        logger::info(format!(
            "app start root={} autostart={} silent={} settings_auto_launch={}",
            root.display(),
            autostart,
            cli.silent || settings.silent_start,
            settings.auto_launch
        ));
        let audio_meter = AudioMeter::new();
        let overlay = Arc::new(Mutex::new(OverlaySnapshot::default()));
        let config = StructuredConfig::load(&root);
        let hotkey_monitor = HotkeyMonitor::new(&config.client.shortcuts);
        let exit_requested = Arc::new(AtomicBool::new(false));
        let (tray, tray_error) = match TrayController::new(cc, exit_requested.clone()) {
            Ok(tray) => (Some(tray), None),
            Err(err) => (None, Some(err)),
        };
        let mut app = Self {
            root: root.clone(),
            tab: Tab::Run,
            config_page: ConfigPage::Client,
            server: ManagedProcess::new("服务端"),
            client: ManagedProcess::new("客户端"),
            file_jobs: Vec::new(),
            pending_client_start: None,
            pending_jobs: Vec::new(),
            server_ready: false,
            auto_started: false,
            autostart,
            initial_silent: cli.silent || settings.silent_start,
            initial_silent_applied: false,
            tx,
            rx,
            logs: VecDeque::new(),
            settings,
            settings_status: "GUI 设置已载入".to_owned(),
            config,
            hot_file: HotFile::ClientHotwords,
            hot_entries: Vec::new(),
            hot_new: String::new(),
            hot_dirty: false,
            hot_status: String::new(),
            editor_file: EditableFile::ClientConfig,
            editor_text: String::new(),
            editor_dirty: false,
            editor_status: String::new(),
            shortcut_capture: None,
            hotkey_monitor,
            last_hotkey_monitor_event: 0,
            overlay: overlay.clone(),
            overlay_visible_until: Instant::now(),
            last_overlay_visible: false,
            last_overlay_pressed: false,
            audio_meter,
            client_connection_log_window: Instant::now(),
            client_connection_log_count: 0,
            tray,
            exit_requested,
        };

        overlay::start_overlay_thread(overlay);
        app.load_hot_file();
        app.load_editor_file();
        logger::info(format!(
            "shortcuts loaded: {}",
            shortcut_summary(&app.config.client.shortcuts)
        ));
        app.push_log(
            "GUI",
            format!("工作目录：{}", app.root.display()),
            LogKind::Info,
        );
        app.push_log("音频", app.audio_meter.status.clone(), LogKind::Info);
        if let Some(err) = tray_error {
            app.push_log("系统托盘", err, LogKind::Error);
        } else {
            app.push_log(
                "系统托盘",
                "托盘已启用：左键恢复窗口，右键可退出程序".to_owned(),
                LogKind::Info,
            );
        }
        app
    }

    fn server_exe(&self) -> PathBuf {
        self.root.join("start_server.exe")
    }

    fn client_exe(&self) -> PathBuf {
        self.root.join("start_client.exe")
    }

    fn root_ready(&self) -> bool {
        root_missing(&self.root).is_empty()
    }

    fn start_recognition(&mut self) {
        if !self.root_ready() {
            self.push_log(
                "GUI",
                format!(
                    "根目录文件不完整：缺少 {}",
                    root_missing(&self.root).join(", ")
                ),
                LogKind::Error,
            );
            return;
        }

        if self.client.is_running() {
            return;
        }

        if self.server.is_running() {
            if self.server_ready {
                self.start_client();
            } else {
                self.queue_client_start_wait();
            }
            return;
        }

        if self.service_port_open() {
            self.server_ready = true;
            self.push_log(
                "GUI",
                format!(
                    "检测到 {}:{} 已有服务端监听，跳过重复启动",
                    self.config.client.addr, self.config.client.port
                ),
                LogKind::Info,
            );
            self.start_client();
            return;
        }

        self.server_ready = false;
        self.start_server();
        self.queue_client_start_wait();
    }

    fn start_server(&mut self) {
        let exe = self.server_exe();
        let tx = self.tx.clone();
        if let Err(err) = self.server.start(&exe, &self.root, &[], tx) {
            self.push_log("服务端", err, LogKind::Error);
        }
    }

    fn start_client(&mut self) {
        let exe = self.client_exe();
        let tx = self.tx.clone();
        match self.client.start(&exe, &self.root, &[], tx) {
            Ok(()) => self
                .hotkey_monitor
                .install_hooks_delayed(Duration::from_secs(5), "client-start"),
            Err(err) => self.push_log("客户端", err, LogKind::Error),
        }
    }

    fn toggle_server_process(&mut self) {
        if self.server.is_running() {
            self.stop_server_process(true);
            return;
        }

        if !self.root_ready() {
            self.push_log(
                "服务端",
                format!(
                    "根目录文件不完整：缺少 {}",
                    root_missing(&self.root).join(", ")
                ),
                LogKind::Error,
            );
            return;
        }

        if self.service_port_open() {
            self.server_ready = true;
            self.push_log(
                "服务端",
                format!(
                    "检测到 {}:{} 已有服务端监听，未重复启动",
                    self.config.client.addr, self.config.client.port
                ),
                LogKind::Info,
            );
            return;
        }

        self.server_ready = false;
        self.start_server();
    }

    fn toggle_client_process(&mut self) {
        if self.client.is_running() {
            self.stop_client_process(true);
            return;
        }

        if !self.root_ready() {
            self.push_log(
                "客户端",
                format!(
                    "根目录文件不完整：缺少 {}",
                    root_missing(&self.root).join(", ")
                ),
                LogKind::Error,
            );
            return;
        }

        if self.server.is_running() && !self.server_ready {
            self.queue_client_start_wait();
            return;
        }

        if !self.server.is_running() && !self.service_port_open() {
            self.push_log(
                "客户端",
                "服务端未运行，将直接启动客户端；如连接失败，请先启动服务端".to_owned(),
                LogKind::Info,
            );
        }

        self.start_client();
    }

    fn queue_client_start_wait(&mut self) {
        self.pending_client_start = Some(Instant::now() + SERVER_READY_TIMEOUT);
        self.push_log(
            "GUI",
            "等待服务端模型加载完成后再启动客户端".to_owned(),
            LogKind::Info,
        );
    }

    fn service_port_open(&self) -> bool {
        let Ok(port) = self.config.client.port.parse::<u16>() else {
            return false;
        };
        let addr = if self.config.client.addr.trim().is_empty() {
            "127.0.0.1"
        } else {
            self.config.client.addr.trim()
        };
        let Ok(socket_addr) = format!("{addr}:{port}").parse::<SocketAddr>() else {
            return false;
        };

        TcpStream::connect_timeout(&socket_addr, Duration::from_millis(180)).is_ok()
    }

    fn start_file_transcription(&mut self, files: Vec<PathBuf>) {
        let files: Vec<PathBuf> = files.into_iter().filter(|file| file.exists()).collect();
        if files.is_empty() {
            self.push_log("文件转录", "没有可用文件".to_owned(), LogKind::Error);
            return;
        }

        if !self.root_ready() {
            self.push_log(
                "文件转录",
                format!(
                    "根目录文件不完整：缺少 {}",
                    root_missing(&self.root).join(", ")
                ),
                LogKind::Error,
            );
            return;
        }

        if self.service_port_open() {
            self.server_ready = true;
        } else {
            self.server_ready = false;
            self.start_server();
        }
        self.pending_jobs.push(PendingJob {
            run_at: Instant::now() + SERVER_READY_TIMEOUT,
            files,
        });
        self.push_log(
            "文件转录",
            "已加入转录队列，等待服务端就绪".to_owned(),
            LogKind::Info,
        );
    }

    fn spawn_transcription_job(&mut self, files: Vec<PathBuf>) {
        let mut job = ManagedProcess::new(format!("文件转录 {}", self.file_jobs.len() + 1));
        let args: Vec<OsString> = files.into_iter().map(OsString::from).collect();
        let exe = self.client_exe();
        let tx = self.tx.clone();
        match job.start(&exe, &self.root, &args, tx) {
            Ok(()) => self.file_jobs.push(job),
            Err(err) => self.push_log("文件转录", err, LogKind::Error),
        }
    }

    fn stop_client_process(&mut self, log_if_idle: bool) {
        if let Some(event) = self.client.stop() {
            self.push_event(event);
        } else if log_if_idle {
            self.push_log("客户端", "客户端未运行".to_owned(), LogKind::Info);
        }
        self.pending_client_start = None;
    }

    fn stop_server_process(&mut self, log_if_idle: bool) {
        if let Some(event) = self.server.stop() {
            self.push_event(event);
        } else if log_if_idle {
            self.push_log("服务端", "服务端未运行".to_owned(), LogKind::Info);
        }
        self.pending_client_start = None;
        self.server_ready = false;
    }

    fn stop_all(&mut self) {
        self.stop_client_process(false);

        let mut events = Vec::new();
        for job in &mut self.file_jobs {
            if let Some(event) = job.stop() {
                events.push(event);
            }
        }
        for event in events {
            self.push_event(event);
        }

        self.stop_server_process(false);
        self.pending_client_start = None;
        self.pending_jobs.clear();
        self.server_ready = false;
    }

    fn restart_recognition(&mut self) {
        self.stop_all();
        self.start_recognition();
    }

    fn drain_events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            self.push_event(event);
        }

        if let Some(event) = self.server.refresh() {
            self.push_event(event);
        }
        if let Some(event) = self.client.refresh() {
            self.push_event(event);
        }

        let mut refreshed = Vec::new();
        for job in &mut self.file_jobs {
            if let Some(event) = job.refresh() {
                refreshed.push(event);
            }
        }
        for event in refreshed {
            self.push_event(event);
        }

        if let Some(run_at) = self.pending_client_start {
            if self.server_ready {
                self.pending_client_start = None;
                self.start_client();
            } else if Instant::now() >= run_at {
                self.pending_client_start = None;
                self.push_log(
                    "GUI",
                    "服务端加载超时，未启动客户端；请查看服务端日志".to_owned(),
                    LogKind::Error,
                );
            }
        }

        let now = Instant::now();
        let mut i = 0;
        while i < self.pending_jobs.len() {
            if self.server_ready || self.service_port_open() {
                let job = self.pending_jobs.remove(i);
                self.spawn_transcription_job(job.files);
            } else if self.pending_jobs[i].run_at <= now {
                self.pending_jobs.remove(i);
                self.push_log(
                    "文件转录",
                    "服务端加载超时，转录任务未启动".to_owned(),
                    LogKind::Error,
                );
            } else {
                i += 1;
            }
        }
    }

    fn push_log(&mut self, source: impl Into<String>, text: String, kind: LogKind) {
        self.push_event(LogEvent {
            source: source.into(),
            text,
            kind,
        });
    }

    fn push_event(&mut self, event: LogEvent) {
        let text = crate::util::clean_log_line(&event.text);
        if text.is_empty() {
            return;
        }

        if self.should_fold_client_connection_log(&event.source, &text) {
            return;
        }

        self.maybe_trigger_overlay_from_log(&event.source, &text);
        self.maybe_mark_server_ready(&event.source, &text);
        self.maybe_note_server_gpu_failure(&event.source, &text);

        match event.kind {
            LogKind::Info => logger::info(format!("[{}] {}", event.source, text)),
            LogKind::Error => logger::error(format!("[{}] {}", event.source, text)),
        }

        self.logs.push_back(LogLine {
            source: event.source,
            text,
            kind: event.kind,
        });

        while self.logs.len() > MAX_LOG_LINES {
            self.logs.pop_front();
        }
    }

    fn maybe_trigger_overlay_from_log(&mut self, source: &str, text: &str) {
        if source != "客户端" {
            return;
        }

        let reason = if text.contains("任务标识") {
            Some("client-task")
        } else if text.contains("录音时长") {
            Some("client-duration")
        } else {
            None
        };

        let Some(reason) = reason else {
            return;
        };

        self.overlay_visible_until = Instant::now() + Duration::from_millis(1600);
        if let Ok(mut overlay) = self.overlay.lock() {
            overlay.visible = true;
            overlay.recording = false;
            overlay.level = 0.16;
            overlay.hotkey = "客户端识别".to_owned();
        }
        logger::info(format!("overlay fallback triggered by {reason}: {text}"));
    }

    fn should_fold_client_connection_log(&mut self, source: &str, text: &str) -> bool {
        if source != "客户端" {
            return false;
        }

        let is_connection_churn = text.starts_with("已连接服务端:") || text == "已断开服务端连接";
        if !is_connection_churn {
            return false;
        }

        if self.client_connection_log_window.elapsed() > Duration::from_secs(2) {
            self.client_connection_log_window = Instant::now();
            self.client_connection_log_count = 0;
        }

        self.client_connection_log_count += 1;
        self.client_connection_log_count > 6
    }

    fn maybe_mark_server_ready(&mut self, source: &str, text: &str) {
        if source != "服务端" {
            return;
        }

        if text.contains("开始服务")
            || text.contains("ASR 服务就绪")
            || text.contains("WebSocket 发送协程已就绪")
        {
            if !self.server_ready {
                self.server_ready = true;
                self.push_log("GUI", "服务端已就绪，启动客户端".to_owned(), LogKind::Info);
            }
        }

        if text.contains("端口冲突") || text.contains("已被占用") {
            self.server_ready = false;
            self.pending_client_start = None;
            self.push_log(
                "GUI",
                "服务端端口被占用，已取消本次客户端自动启动".to_owned(),
                LogKind::Error,
            );
        }
    }

    fn maybe_note_server_gpu_failure(&mut self, source: &str, text: &str) {
        if source != "服务端" {
            return;
        }

        let lower = text.to_ascii_lowercase();
        if lower.contains("erroroutofdevicememory")
            || lower.contains("ggml_vulkan")
            || lower.contains("access violation reading 0x000000000000003c")
        {
            self.config.status =
                "服务端 GPU 显存不足：已建议关闭 Qwen GGUF LLM GPU 加速，保存配置并重启服务端。"
                    .to_owned();
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });

        if !dropped.is_empty() {
            self.tab = Tab::Run;
            self.start_file_transcription(dropped);
        }
    }

    fn update_overlay(&mut self) {
        let (polled_pressed, polled_name) = hotkey_state(&self.config.client.shortcuts);
        let monitored = self.hotkey_monitor.snapshot();
        if monitored.event_counter != self.last_hotkey_monitor_event {
            logger::info(format!(
                "hotkey monitor state pressed={} hotkey={} event={}",
                monitored.pressed, monitored.hotkey, monitored.event_counter
            ));
            self.last_hotkey_monitor_event = monitored.event_counter;
        }

        let pressed = monitored.pressed || polled_pressed;
        let name = if !monitored.hotkey.is_empty() {
            monitored.hotkey
        } else {
            polled_name
        };
        if pressed {
            self.overlay_visible_until = Instant::now() + Duration::from_millis(700);
        }

        let visible = pressed || Instant::now() < self.overlay_visible_until;
        let mut level = if visible {
            self.audio_meter.level()
        } else {
            0.0
        };
        if pressed && level < 0.04 {
            level = 0.04;
        }

        let mut hotkey = name.clone();
        if let Ok(mut overlay) = self.overlay.lock() {
            overlay.visible = visible;
            overlay.recording = pressed;
            overlay.level = level;
            if !name.is_empty() {
                overlay.hotkey = name;
            }
            hotkey = overlay.hotkey.clone();
        }

        if pressed != self.last_overlay_pressed {
            if pressed {
                logger::info(format!("hotkey down hotkey={hotkey} level={level:.3}"));
            } else {
                logger::info(format!("hotkey up hotkey={hotkey}"));
            }
            self.last_overlay_pressed = pressed;
        }

        if visible != self.last_overlay_visible {
            logger::info(format!(
                "overlay state visible={visible} pressed={pressed} hotkey={hotkey} level={level:.3}"
            ));
            self.last_overlay_visible = visible;
        }
    }

    fn update_shortcut_capture(&mut self) {
        let Some(index) = self.shortcut_capture else {
            return;
        };

        if index >= self.config.client.shortcuts.len() {
            self.shortcut_capture = None;
            return;
        }

        if let Some((key, input_type)) = capture_pressed_shortcut() {
            if let Some(shortcut) = self.config.client.shortcuts.get_mut(index) {
                shortcut.key = key;
                shortcut.input_type = input_type;
                shortcut.enabled = true;
                self.config.dirty = true;
                logger::info(format!(
                    "shortcut captured index={index} key={} type={}",
                    shortcut.key, shortcut.input_type
                ));
            }
            self.hotkey_monitor
                .update_shortcuts(&self.config.client.shortcuts);
            self.shortcut_capture = None;
        }
    }

    fn reload_structured_config(&mut self) {
        self.config = StructuredConfig::load(&self.root);
        self.hotkey_monitor
            .update_shortcuts(&self.config.client.shortcuts);
        self.config.status = "配置已重新载入".to_owned();
        self.push_log("配置", "配置已重新载入".to_owned(), LogKind::Info);
    }

    fn apply_gui_settings(&mut self) {
        self.autostart = self.settings.auto_start_service;
        match self
            .settings
            .save(&self.root)
            .and_then(|()| self.settings.apply_auto_launch())
        {
            Ok(()) => {
                self.settings_status = "GUI 设置已保存".to_owned();
                logger::info(format!(
                    "gui settings saved auto_launch={} silent_start={} auto_start_service={} close_to_background={}",
                    self.settings.auto_launch,
                    self.settings.silent_start,
                    self.settings.auto_start_service,
                    self.settings.close_to_background
                ));
            }
            Err(err) => {
                self.settings_status = err;
                logger::error(&self.settings_status);
            }
        }
    }

    fn handle_window_lifecycle(&mut self, ctx: &egui::Context) {
        if self.initial_silent && !self.initial_silent_applied {
            self.initial_silent_applied = true;
            self.send_to_background(ctx, "静默启动");
        }

        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if window_state::should_hide_on_close(
            close_requested,
            self.settings.close_to_background,
            self.exit_requested.load(Ordering::Acquire),
        ) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.send_to_background(ctx, "关闭窗口");
        }
    }

    fn handle_tray_commands(&mut self, ctx: &egui::Context) {
        let commands = match &self.tray {
            Some(tray) => tray.drain(),
            None => return,
        };

        for command in commands {
            match command {
                TrayCommand::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    logger::info("window restored from system tray");
                }
                TrayCommand::Quit => {
                    self.exit_requested.store(true, Ordering::Release);
                    logger::info("application exit requested from system tray");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn send_to_background(&mut self, ctx: &egui::Context, reason: &str) {
        if self.tray.is_some() {
            apply_window_action(ctx, window_state::background_action());
            self.push_log(
                "GUI",
                format!("{reason}：已隐藏到系统托盘，识别服务继续运行"),
                LogKind::Info,
            );
        } else {
            apply_window_action(ctx, window_state::WindowAction::Minimize);
            self.push_log(
                "GUI",
                format!("{reason}：系统托盘不可用，已改为普通最小化"),
                LogKind::Error,
            );
        }
    }

    fn save_structured_config(&mut self) {
        let client_text = self.config.client.apply_to_text(&self.config.client_raw);
        let server_text = self.config.server.apply_to_text(&self.config.server_raw);

        let client_result = fs::write(self.root.join("config_client.py"), client_text.as_bytes());
        let server_result = fs::write(self.root.join("config_server.py"), server_text.as_bytes());

        match (client_result, server_result) {
            (Ok(()), Ok(())) => {
                self.config.client_raw = client_text;
                self.config.server_raw = server_text;
                self.config.dirty = false;
                self.hotkey_monitor
                    .update_shortcuts(&self.config.client.shortcuts);
                self.config.status = "配置已保存。重启识别进程后生效。".to_owned();
                self.push_log("配置", self.config.status.clone(), LogKind::Info);
                self.load_editor_file();
            }
            (client, server) => {
                self.config.status = format!(
                    "保存失败：client={:?}, server={:?}",
                    client.err(),
                    server.err()
                );
                self.push_log("配置", self.config.status.clone(), LogKind::Error);
            }
        }
    }

    fn load_hot_file(&mut self) {
        let path = self.root.join(self.hot_file.file_name());
        match load_lines(&path) {
            Ok(lines) => {
                self.hot_entries = lines;
                self.hot_dirty = false;
                self.hot_status = format!("已载入 {}", path.display());
            }
            Err(err) => {
                self.hot_entries.clear();
                self.hot_dirty = false;
                self.hot_status = format!("读取失败：{err}");
            }
        }
    }

    fn save_hot_file(&mut self) {
        let path = self.root.join(self.hot_file.file_name());
        let mut text = self.hot_entries.join("\n");
        if !text.ends_with('\n') {
            text.push('\n');
        }

        match fs::write(&path, text.as_bytes()) {
            Ok(()) => {
                self.hot_dirty = false;
                self.hot_status = format!("已保存 {}。重启客户端后生效。", path.display());
                self.push_log("热词", self.hot_status.clone(), LogKind::Info);
                self.load_editor_file();
            }
            Err(err) => {
                self.hot_status = format!("保存失败：{err}");
                self.push_log("热词", self.hot_status.clone(), LogKind::Error);
            }
        }
    }

    fn load_editor_file(&mut self) {
        let path = self.root.join(self.editor_file.file_name());
        match fs::read(&path) {
            Ok(bytes) => {
                self.editor_text = decode_bytes(&bytes);
                self.editor_dirty = false;
                self.editor_status = format!("已载入 {}", path.display());
            }
            Err(err) => {
                self.editor_text.clear();
                self.editor_dirty = false;
                self.editor_status = format!("读取失败：{err}");
            }
        }
    }

    fn save_editor_file(&mut self) {
        let path = self.root.join(self.editor_file.file_name());
        match fs::write(&path, self.editor_text.as_bytes()) {
            Ok(()) => {
                self.editor_dirty = false;
                self.editor_status = format!("已保存 {}。相关进程重启后生效。", path.display());
                self.push_log("高级编辑", self.editor_status.clone(), LogKind::Info);
                self.reload_structured_config();
                self.load_hot_file();
            }
            Err(err) => {
                self.editor_status = format!("保存失败：{err}");
                self.push_log("高级编辑", self.editor_status.clone(), LogKind::Error);
            }
        }
    }

    fn ui_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar")
            .exact_height(70.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.heading("CapsWriter Offline");
                    ui.separator();
                    let status = if self.server.is_running() && self.client.is_running() {
                        ("识别运行中", egui::Color32::from_rgb(80, 210, 142))
                    } else if self.server.is_running() {
                        ("服务端运行中", egui::Color32::from_rgb(235, 184, 92))
                    } else if self.client.is_running() {
                        ("客户端运行中", egui::Color32::from_rgb(90, 170, 240))
                    } else {
                        ("未运行", egui::Color32::from_rgb(238, 108, 108))
                    };
                    ui.colored_label(status.1, status.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("根目录").clicked() {
                            open_in_explorer(&self.root);
                        }
                        ui.monospace(short_path(&self.root));
                    });
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    nav_tab(ui, &mut self.tab, Tab::Run, "运行");
                    nav_tab(ui, &mut self.tab, Tab::Edit, "配置");
                    nav_tab(ui, &mut self.tab, Tab::About, "说明");
                });
            });
    }

    fn ui_run(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.set_height(ui.available_height());
            self.ui_run_sidebar(ui);
            ui.separator();
            self.ui_logs(ui);
        });
    }

    fn ui_run_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.set_width(260.0);
            ui.heading("控制");
            ui.add_space(6.0);
            if ui
                .add_sized([240.0, 30.0], egui::Button::new("启动识别"))
                .clicked()
            {
                self.start_recognition();
            }
            ui.horizontal(|ui| {
                if ui
                    .add_sized([116.0, 28.0], egui::Button::new("重启"))
                    .clicked()
                {
                    self.restart_recognition();
                }
                if ui
                    .add_sized([116.0, 28.0], egui::Button::new("停止"))
                    .clicked()
                {
                    self.stop_all();
                }
            });
            ui.horizontal(|ui| {
                let client_label = if self.client.is_running() {
                    "关闭客户端"
                } else {
                    "启动客户端"
                };
                let server_label = if self.server.is_running() {
                    "关闭服务端"
                } else {
                    "启动服务端"
                };
                if ui
                    .add_sized([116.0, 28.0], egui::Button::new(client_label))
                    .clicked()
                {
                    self.toggle_client_process();
                }
                if ui
                    .add_sized([116.0, 28.0], egui::Button::new(server_label))
                    .clicked()
                {
                    self.toggle_server_process();
                }
            });
            if ui
                .add_sized([240.0, 28.0], egui::Button::new("选择文件转录"))
                .clicked()
            {
                if let Some(files) = rfd::FileDialog::new()
                    .set_directory(&self.root)
                    .add_filter(
                        "音视频和字幕",
                        &[
                            "wav", "mp3", "m4a", "flac", "aac", "ogg", "mp4", "mkv", "mov", "avi",
                            "webm", "srt", "vtt", "txt", "json",
                        ],
                    )
                    .pick_files()
                {
                    self.start_file_transcription(files);
                }
            }
            if ui
                .add_sized([240.0, 28.0], egui::Button::new("测试胶囊显示"))
                .clicked()
            {
                self.overlay_visible_until = Instant::now() + Duration::from_secs(2);
                if let Ok(mut overlay) = self.overlay.lock() {
                    overlay.visible = true;
                    overlay.recording = true;
                    overlay.level = 0.35;
                    overlay.hotkey = "测试".to_owned();
                }
            }

            ui.add_space(12.0);
            ui.heading("状态");
            self.process_badge(ui, "服务端", &self.server);
            self.process_badge(ui, "客户端", &self.client);
            let active_jobs = self.file_jobs.iter().filter(|job| job.is_running()).count();
            ui.label(format!("文件转录：{active_jobs} 个运行中"));
            ui.add_space(8.0);
            self.ui_root_check(ui);
            ui.add_space(12.0);

            let rect = ui
                .allocate_exact_size(egui::vec2(240.0, 88.0), egui::Sense::hover())
                .0;
            let painter = ui.painter();
            painter.rect_filled(rect, 8, egui::Color32::from_rgb(20, 26, 31));
            painter.rect_stroke(
                rect,
                8,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(54, 67, 76)),
                egui::StrokeKind::Outside,
            );
            painter.text(
                rect.center_top() + egui::vec2(0.0, 18.0),
                egui::Align2::CENTER_CENTER,
                "拖拽音视频到窗口转录",
                egui::FontId::proportional(13.0),
                egui::Color32::from_rgb(190, 202, 212),
            );
            painter.text(
                rect.center_top() + egui::vec2(0.0, 48.0),
                egui::Align2::CENTER_CENTER,
                "按配置热键开始录音",
                egui::FontId::proportional(12.0),
                egui::Color32::from_rgb(128, 145, 155),
            );
        });
    }

    fn ui_logs(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.heading("运行日志");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("清空").clicked() {
                        self.logs.clear();
                    }
                });
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for line in &self.logs {
                        let color = match line.kind {
                            LogKind::Info => egui::Color32::from_rgb(204, 214, 222),
                            LogKind::Error => egui::Color32::from_rgb(255, 132, 132),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(format!("[{}]", line.source));
                            ui.colored_label(color, &line.text);
                        });
                    }
                });
        });
    }

    fn process_badge(&self, ui: &mut egui::Ui, label: &str, process: &ManagedProcess) {
        let (text, color) = if process.is_running() {
            let uptime = process.uptime().map(format_duration).unwrap_or_default();
            (
                format!("{label}：运行中 {uptime}"),
                egui::Color32::from_rgb(80, 210, 142),
            )
        } else {
            (
                format!("{label}：未运行"),
                egui::Color32::from_rgb(238, 108, 108),
            )
        };
        ui.colored_label(color, text);
    }

    fn ui_root_check(&self, ui: &mut egui::Ui) {
        let missing = root_missing(&self.root);
        if missing.is_empty() {
            ui.colored_label(egui::Color32::from_rgb(80, 210, 142), "根目录检查通过");
        } else {
            ui.colored_label(
                egui::Color32::from_rgb(255, 132, 132),
                format!("缺少：{}", missing.join(", ")),
            );
        }
    }

    fn ui_edit(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let full_height = ui.available_height();
        ui.horizontal(|ui| {
            ui.set_min_height(full_height);
            ui.allocate_ui_with_layout(
                egui::vec2(160.0, full_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| self.ui_config_nav(ui),
            );
            ui.separator();
            let right_size = ui.available_size();
            ui.allocate_ui_with_layout(
                right_size,
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_size(right_size);
                    egui::ScrollArea::vertical()
                        .id_salt("config_right_scroll")
                        .auto_shrink([false, false])
                        .max_height(right_size.y)
                        .show(ui, |ui| {
                            ui.set_min_width((right_size.x - 18.0).max(360.0));
                            match self.config_page {
                                ConfigPage::Gui => self.ui_gui_settings(ui, ctx),
                                ConfigPage::Client => {
                                    let changed = ui_client_config(
                                        ui,
                                        &mut self.config.client,
                                        &mut self.shortcut_capture,
                                    );
                                    if changed {
                                        self.config.dirty = true;
                                        self.hotkey_monitor
                                            .update_shortcuts(&self.config.client.shortcuts);
                                    }
                                }
                                ConfigPage::Server => {
                                    let changed = ui_server_config(ui, &mut self.config.server);
                                    if changed {
                                        self.config.dirty = true;
                                    }
                                }
                                ConfigPage::Hotwords => self.ui_hotwords(ui),
                                ConfigPage::Advanced => self.ui_advanced_editor(ui),
                            }
                            ui.add_space(20.0);
                        });
                },
            );
        });
    }

    fn ui_config_nav(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.set_width(160.0);
            ui.heading("配置");
            nav_config(ui, &mut self.config_page, ConfigPage::Gui, "GUI 设置");
            nav_config(ui, &mut self.config_page, ConfigPage::Client, "客户端");
            nav_config(ui, &mut self.config_page, ConfigPage::Server, "服务端");
            nav_config(ui, &mut self.config_page, ConfigPage::Hotwords, "热词/规则");
            nav_config(ui, &mut self.config_page, ConfigPage::Advanced, "高级文本");
            ui.add_space(12.0);
            if ui
                .add_enabled(self.config.dirty, egui::Button::new("保存配置"))
                .clicked()
            {
                self.save_structured_config();
            }
            if ui.button("重新载入").clicked() {
                self.reload_structured_config();
                self.load_hot_file();
                self.load_editor_file();
            }
            ui.add_space(8.0);
            ui.colored_label(
                if self.config.status.contains("失败") {
                    egui::Color32::from_rgb(255, 132, 132)
                } else {
                    egui::Color32::from_rgb(142, 156, 166)
                },
                &self.config.status,
            );
        });
    }

    fn ui_gui_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("GUI 设置");
        ui.add_space(8.0);

        let mut changed = false;
        egui::Grid::new("gui_settings_grid")
            .num_columns(2)
            .spacing([18.0, 10.0])
            .striped(true)
            .show(ui, |ui| {
                ui.label("开机自启");
                changed |= ui.checkbox(&mut self.settings.auto_launch, "").changed();
                ui.end_row();

                ui.label("静默启动");
                changed |= ui.checkbox(&mut self.settings.silent_start, "").changed();
                ui.end_row();

                ui.label("启动后自动开启服务");
                changed |= ui
                    .checkbox(&mut self.settings.auto_start_service, "")
                    .changed();
                ui.end_row();

                ui.label("关闭窗口时隐藏到系统托盘");
                changed |= ui
                    .checkbox(&mut self.settings.close_to_background, "")
                    .changed();
                ui.end_row();
            });

        if changed {
            self.apply_gui_settings();
        }

        ui.add_space(10.0);
        ui.colored_label(
            egui::Color32::from_rgb(142, 156, 166),
            &self.settings_status,
        );
        ui.add_space(14.0);
        ui.separator();
        ui.add_space(10.0);
        if ui.button("立即隐藏到系统托盘").clicked() {
            self.send_to_background(ctx, "手动隐藏");
        }
        if ui.button("保存并刷新开机自启").clicked() {
            self.apply_gui_settings();
        }
    }

    fn ui_hotwords(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let old = self.hot_file;
            egui::ComboBox::from_id_salt("hot_file")
                .selected_text(self.hot_file.label())
                .show_ui(ui, |ui| {
                    for file in HotFile::ALL {
                        ui.selectable_value(&mut self.hot_file, file, file.label());
                    }
                });
            if self.hot_file != old {
                self.load_hot_file();
            }

            if ui
                .add_enabled(self.hot_dirty, egui::Button::new("保存"))
                .clicked()
            {
                self.save_hot_file();
            }
            if ui.button("重新载入").clicked() {
                self.load_hot_file();
            }
        });

        ui.add_space(4.0);
        ui.colored_label(egui::Color32::from_rgb(142, 156, 166), &self.hot_status);
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.hot_new);
            if ui.button("添加").clicked() && !self.hot_new.trim().is_empty() {
                self.hot_entries.push(self.hot_new.trim().to_owned());
                self.hot_new.clear();
                self.hot_dirty = true;
            }
        });

        ui.add_space(6.0);
        let mut remove = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (index, entry) in self.hot_entries.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.monospace(format!("{:>3}", index + 1));
                    if ui
                        .add(egui::TextEdit::singleline(entry).desired_width(f32::INFINITY))
                        .changed()
                    {
                        self.hot_dirty = true;
                    }
                    if ui.button("删").clicked() {
                        remove = Some(index);
                    }
                });
            }
        });

        if let Some(index) = remove {
            self.hot_entries.remove(index);
            self.hot_dirty = true;
        }
    }

    fn ui_advanced_editor(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let old = self.editor_file;
            egui::ComboBox::from_id_salt("editable_file")
                .selected_text(self.editor_file.label())
                .show_ui(ui, |ui| {
                    for file in EditableFile::ALL {
                        ui.selectable_value(&mut self.editor_file, file, file.label());
                    }
                });
            if self.editor_file != old {
                self.load_editor_file();
            }

            if ui.button("重新载入").clicked() {
                self.load_editor_file();
            }
            if ui
                .add_enabled(self.editor_dirty, egui::Button::new("保存"))
                .clicked()
            {
                self.save_editor_file();
            }
            if ui.button("记事本").clicked() {
                open_in_notepad(&self.root.join(self.editor_file.file_name()));
            }
        });

        ui.add_space(4.0);
        ui.colored_label(egui::Color32::from_rgb(142, 156, 166), &self.editor_status);
        ui.add_space(6.0);

        let response = ui.add(
            egui::TextEdit::multiline(&mut self.editor_text)
                .code_editor()
                .desired_rows(24)
                .desired_width(f32::INFINITY),
        );
        if response.changed() {
            self.editor_dirty = true;
        }
    }

    fn ui_about(&self, ui: &mut egui::Ui) {
        ui.heading("单文件 GUI");
        ui.add_space(8.0);
        ui.label("CapsWriter-GUI.exe 放在 CapsWriter-Offline 根目录即可运行。");
        ui.label("双击后默认启动服务端和客户端；配置保存后，重启识别进程生效。");
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(8.0);
        ui.label("依赖根目录文件：");
        ui.monospace("start_server.exe");
        ui.monospace("start_client.exe");
        ui.monospace("config_server.py / config_client.py");
        ui.monospace("models/ 目录中的模型文件");
    }
}

impl eframe::App for CapsWriterGui {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Color32::from_rgb(9, 13, 17).to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();
        self.handle_tray_commands(ctx);
        self.handle_window_lifecycle(ctx);
        self.handle_dropped_files(ctx);
        self.update_shortcut_capture();
        self.update_overlay();

        if self.autostart && !self.auto_started {
            self.auto_started = true;
            self.start_recognition();
        }

        self.ui_top_bar(ctx);

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Run => self.ui_run(ui),
            Tab::Edit => self.ui_edit(ui, ctx),
            Tab::About => self.ui_about(ui),
        });

        ctx.request_repaint_after(Duration::from_millis(80));
    }
}

impl Drop for CapsWriterGui {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn ui_client_config(
    ui: &mut egui::Ui,
    config: &mut ClientUiConfig,
    shortcut_capture: &mut Option<usize>,
) -> bool {
    let mut changed = false;
    ui.heading("客户端配置");
    ui.add_space(6.0);
    changed |= ui_shortcuts_config(ui, &mut config.shortcuts, shortcut_capture);
    ui.add_space(10.0);
    ui.separator();
    ui.add_space(8.0);

    egui::Grid::new("client_config_grid")
        .num_columns(2)
        .spacing([18.0, 8.0])
        .striped(true)
        .show(ui, |ui| {
            changed |= text_row(ui, "服务地址", &mut config.addr);
            changed |= text_row(ui, "服务端口", &mut config.port);
            changed |= slider_row(ui, "触发阈值", &mut config.threshold, 0.05..=1.50);
            changed |= combo_row(
                ui,
                "识别语言",
                "client_language",
                &mut config.language,
                &["auto", "chinese", "english", "japanese", "korean"],
            );
            changed |= text_row(ui, "上下文提示", &mut config.context);
            changed |= bool_row(ui, "剪贴板粘贴", &mut config.paste);
            changed |= bool_row(ui, "恢复剪贴板", &mut config.restore_clip);
            changed |= bool_row(ui, "保存录音", &mut config.save_audio);
            changed |= bool_row(ui, "客户端托盘", &mut config.enable_tray);
            changed |= combo_row(
                ui,
                "日志级别",
                "client_log",
                &mut config.log_level,
                &["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"],
            );
            changed |= bool_row(ui, "热词替换", &mut config.hot);
            changed |= slider_row(ui, "替换阈值", &mut config.hot_thresh, 0.30..=0.99);
            changed |= slider_row(ui, "相似阈值", &mut config.hot_similar, 0.20..=0.95);
            changed |= bool_row(ui, "正则规则", &mut config.hot_rule);
            changed |= bool_row(ui, "LLM 角色", &mut config.llm_enabled);
            changed |= text_row(ui, "LLM 停止键", &mut config.llm_stop_key);
            changed |= int_row(ui, "麦克风分段秒", &mut config.mic_seg_duration, 5..=300);
            changed |= int_row(ui, "麦克风重叠秒", &mut config.mic_seg_overlap, 0..=30);
            changed |= int_row(ui, "文件分段秒", &mut config.file_seg_duration, 5..=600);
            changed |= int_row(ui, "文件重叠秒", &mut config.file_seg_overlap, 0..=60);
            changed |= bool_row(ui, "保存 SRT", &mut config.file_save_srt);
            changed |= bool_row(ui, "保存 TXT", &mut config.file_save_txt);
            changed |= bool_row(ui, "保存 JSON", &mut config.file_save_json);
            changed |= bool_row(ui, "保存 merge", &mut config.file_save_merge);
            changed |= bool_row(ui, "UDP 广播", &mut config.udp_broadcast);
            changed |= bool_row(ui, "UDP 控制", &mut config.udp_control);
        });
    changed
}

fn ui_shortcuts_config(
    ui: &mut egui::Ui,
    shortcuts: &mut Vec<ShortcutUiConfig>,
    shortcut_capture: &mut Option<usize>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.heading("热键");
        if ui.button("添加热键").clicked() {
            shortcuts.push(ShortcutUiConfig::default());
            changed = true;
        }
    });
    ui.add_space(4.0);

    let mut remove = None;
    egui::Grid::new("shortcut_grid")
        .num_columns(6)
        .spacing([10.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            ui.label("启用");
            ui.label("按键");
            ui.label("类型");
            ui.label("阻塞");
            ui.label("长按");
            ui.label("");
            ui.end_row();

            for (index, shortcut) in shortcuts.iter_mut().enumerate() {
                changed |= ui.checkbox(&mut shortcut.enabled, "").changed();
                let capture_this = *shortcut_capture == Some(index);
                let key_label = if capture_this {
                    "请按键...".to_owned()
                } else {
                    shortcut.key.clone()
                };
                if ui
                    .add_sized([120.0, 24.0], egui::Button::new(key_label))
                    .clicked()
                {
                    *shortcut_capture = Some(index);
                }

                let before = shortcut.input_type.clone();
                egui::ComboBox::from_id_salt(format!("shortcut_type_{index}"))
                    .selected_text(shortcut.input_type.as_str())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut shortcut.input_type,
                            "keyboard".to_owned(),
                            "keyboard",
                        );
                        ui.selectable_value(&mut shortcut.input_type, "mouse".to_owned(), "mouse");
                    });
                changed |= shortcut.input_type != before;

                changed |= ui.checkbox(&mut shortcut.suppress, "").changed();
                changed |= ui.checkbox(&mut shortcut.hold_mode, "").changed();
                if ui.button("删除").clicked() {
                    remove = Some(index);
                }
                ui.end_row();
            }
        });

    if let Some(index) = remove {
        shortcuts.remove(index);
        if *shortcut_capture == Some(index) {
            *shortcut_capture = None;
        } else if let Some(capture_index) = shortcut_capture.as_mut()
            && *capture_index > index
        {
            *capture_index -= 1;
        }
        changed = true;
    }

    ui.add_space(4.0);
    ui.colored_label(
        egui::Color32::from_rgb(142, 156, 166),
        "点击按键按钮后，按下单键或组合键；Win 键会保存为 cmd，例如 ctrl+cmd。",
    );
    changed
}

fn ui_server_config(ui: &mut egui::Ui, config: &mut ServerUiConfig) -> bool {
    let mut changed = false;
    ui.heading("服务端配置");
    ui.add_space(6.0);

    egui::Grid::new("server_config_grid")
        .num_columns(2)
        .spacing([18.0, 8.0])
        .striped(true)
        .show(ui, |ui| {
            changed |= text_row(ui, "绑定地址", &mut config.addr);
            changed |= text_row(ui, "监听端口", &mut config.port);
            changed |= combo_row(
                ui,
                "识别模型",
                "server_model",
                &mut config.model_type,
                &["qwen_asr", "fun_asr_nano", "sensevoice", "paraformer"],
            );
            changed |= bool_row(ui, "数字 ITN", &mut config.format_num);
            changed |= bool_row(ui, "中英空格", &mut config.format_spell);
            changed |= bool_row(ui, "服务端托盘", &mut config.enable_tray);
            changed |= combo_row(
                ui,
                "日志级别",
                "server_log",
                &mut config.log_level,
                &["DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL"],
            );
            changed |= int_row(
                ui,
                "对齐显存释放秒",
                &mut config.aligner_idle_timeout,
                0..=300,
            );
            changed |= bool_row(ui, "GPU 预加速", &mut config.gpu_boost_enabled);
            changed |= text_row(ui, "加速命令", &mut config.gpu_boost_cmd);
            changed |= text_row(ui, "恢复命令", &mut config.gpu_unboost_cmd);
            changed |= int_row(ui, "恢复延迟秒", &mut config.gpu_unboost_timeout, 0..=60);
            changed |= bool_row(ui, "Qwen GGUF GPU", &mut config.qwen_llm_use_gpu);
            changed |= bool_row(ui, "FunASR GGUF GPU", &mut config.fun_asr_llm_use_gpu);
        });

    ui.add_space(12.0);
    egui::Frame::NONE
        .fill(egui::Color32::from_rgb(18, 24, 30))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.heading("模型与运行");
            ui.add_space(6.0);
            ui.label(match config.model_type.as_str() {
                "qwen_asr" => "当前模型：Qwen3-ASR，准确率优先，启动和识别资源占用较高。",
                "fun_asr_nano" => "当前模型：Fun-ASR-Nano，速度和准确率折中。",
                "sensevoice" => "当前模型：SenseVoice-Small，速度优先，适合轻量使用。",
                "paraformer" => "当前模型：Paraformer，CPU 轻量模型。",
                _ => "当前模型类型未在预设列表中。",
            });
            ui.label("服务端配置保存后，需要重启服务端进程才会重新加载模型和端口设置。");
            ui.label("如果启用 GPU 预加速，请确认命令能在当前权限下运行。");
            ui.label(
                "如果日志出现 ggml_vulkan 显存不足或 access violation，关闭对应 GGUF GPU 开关。",
            );
        });
    changed
}

fn nav_tab(ui: &mut egui::Ui, target: &mut Tab, value: Tab, text: &str) {
    if ui.selectable_label(*target == value, text).clicked() {
        *target = value;
    }
}

fn apply_window_action(ctx: &egui::Context, action: window_state::WindowAction) {
    match action {
        window_state::WindowAction::Minimize => {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        window_state::WindowAction::Hide => {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }
}

fn nav_config(ui: &mut egui::Ui, target: &mut ConfigPage, value: ConfigPage, text: &str) {
    if ui
        .add_sized(
            [140.0, 26.0],
            egui::Button::selectable(*target == value, text),
        )
        .clicked()
    {
        *target = value;
    }
}

fn text_row(ui: &mut egui::Ui, label: &str, value: &mut String) -> bool {
    ui.label(label);
    let changed = ui
        .add(egui::TextEdit::singleline(value).desired_width(280.0))
        .changed();
    ui.end_row();
    changed
}

fn bool_row(ui: &mut egui::Ui, label: &str, value: &mut bool) -> bool {
    ui.label(label);
    let changed = ui.checkbox(value, "").changed();
    ui.end_row();
    changed
}

fn int_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
) -> bool {
    ui.label(label);
    let changed = ui
        .add(egui::DragValue::new(value).range(range).speed(1.0))
        .changed();
    ui.end_row();
    changed
}

fn slider_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    ui.label(label);
    let changed = ui
        .add(egui::Slider::new(value, range).show_value(true))
        .changed();
    ui.end_row();
    changed
}

fn combo_row(
    ui: &mut egui::Ui,
    label: &str,
    id: &str,
    value: &mut String,
    options: &[&str],
) -> bool {
    ui.label(label);
    let before = value.clone();
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for option in options {
                ui.selectable_value(value, (*option).to_owned(), *option);
            }
        });
    ui.end_row();
    *value != before
}

fn shortcut_summary(shortcuts: &[ShortcutUiConfig]) -> String {
    if shortcuts.is_empty() {
        return "none".to_owned();
    }

    shortcuts
        .iter()
        .enumerate()
        .map(|(index, shortcut)| {
            format!(
                "#{index}: enabled={} key={} type={} suppress={} hold_mode={}",
                shortcut.enabled,
                shortcut.key,
                shortcut.input_type,
                shortcut.suppress,
                shortcut.hold_mode
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn _assert_path(_: &Path) {}
