use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow, WM_CLOSE,
};

use crate::util;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayCommand {
    Show,
    Quit,
}

pub(crate) struct TrayController {
    _icon: TrayIcon,
    rx: Receiver<TrayCommand>,
}

impl TrayController {
    pub(crate) fn new(
        cc: &eframe::CreationContext<'_>,
        exit_requested: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let hwnd = win32_window_handle(cc)?;
        let ctx = &cc.egui_ctx;
        let icon_data = util::load_window_icon().ok_or("无法读取托盘图标")?;
        let icon = tray_icon::Icon::from_rgba(icon_data.rgba, icon_data.width, icon_data.height)
            .map_err(|err| format!("创建托盘图标失败：{err}"))?;

        let menu = Menu::new();
        let show_item = MenuItem::new("显示主窗口", true, None);
        let separator = PredefinedMenuItem::separator();
        let quit_item = MenuItem::new("退出 CapsWriter GUI", true, None);
        menu.append(&show_item)
            .map_err(|err| format!("创建托盘菜单失败：{err}"))?;
        menu.append(&separator)
            .map_err(|err| format!("创建托盘菜单失败：{err}"))?;
        menu.append(&quit_item)
            .map_err(|err| format!("创建托盘菜单失败：{err}"))?;

        let show_id = show_item.id().clone();
        let quit_id = quit_item.id().clone();
        let (tx, rx) = mpsc::channel();

        let menu_tx = tx.clone();
        let menu_ctx = ctx.clone();
        let menu_exit_requested = exit_requested.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let command = if event.id == show_id {
                Some(TrayCommand::Show)
            } else if event.id == quit_id {
                Some(TrayCommand::Quit)
            } else {
                None
            };
            if let Some(command) = command {
                dispatch(command, hwnd, &menu_tx, &menu_ctx, &menu_exit_requested);
            }
        }));

        let click_tx = tx;
        let click_ctx = ctx.clone();
        let click_exit_requested = exit_requested;
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            let should_show = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Down,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if should_show {
                dispatch(
                    TrayCommand::Show,
                    hwnd,
                    &click_tx,
                    &click_ctx,
                    &click_exit_requested,
                );
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("CapsWriter Offline")
            .with_icon(icon)
            .build()
            .map_err(|err| format!("初始化系统托盘失败：{err}"))?;

        Ok(Self { _icon: icon, rx })
    }

    pub(crate) fn drain(&self) -> Vec<TrayCommand> {
        self.rx.try_iter().collect()
    }
}

fn win32_window_handle(cc: &eframe::CreationContext<'_>) -> Result<isize, String> {
    let handle = cc
        .window_handle()
        .map_err(|err| format!("无法读取主窗口句柄：{err}"))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get()),
        _ => Err("系统托盘仅支持 Windows 主窗口".to_owned()),
    }
}

fn dispatch(
    command: TrayCommand,
    hwnd: isize,
    tx: &mpsc::Sender<TrayCommand>,
    ctx: &egui::Context,
    exit_requested: &AtomicBool,
) {
    match command {
        TrayCommand::Show => restore_window(hwnd),
        TrayCommand::Quit => {
            exit_requested.store(true, Ordering::Release);
            close_window(hwnd);
        }
    }
    let _ = tx.send(command);
    ctx.request_repaint();
}

fn restore_window(hwnd: isize) {
    let hwnd = hwnd as HWND;
    // Safety: the HWND comes from eframe's live CreationContext and the tray is dropped with it.
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

fn close_window(hwnd: isize) {
    let hwnd = hwnd as HWND;
    // Safety: posting WM_CLOSE does not retain the HWND and only targets this process's window.
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
}
