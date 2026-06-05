use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::ShortcutUiConfig;
use crate::logger;

#[derive(Clone, Default)]
pub(crate) struct HotkeyMonitorSnapshot {
    pub(crate) pressed: bool,
    pub(crate) hotkey: String,
    pub(crate) event_counter: u64,
}

struct HotkeyMonitorState {
    shortcuts: Vec<ShortcutUiConfig>,
    signature: String,
    pressed: bool,
    hotkey: String,
    event_counter: u64,
}

#[derive(Clone)]
pub(crate) struct HotkeyMonitor {
    state: Arc<Mutex<HotkeyMonitorState>>,
}

impl HotkeyMonitor {
    pub(crate) fn new(shortcuts: &[ShortcutUiConfig]) -> Self {
        let state = Arc::new(Mutex::new(HotkeyMonitorState {
            shortcuts: shortcuts.to_vec(),
            signature: shortcut_signature(shortcuts),
            pressed: false,
            hotkey: String::new(),
            event_counter: 0,
        }));
        install_hook_state(state.clone());
        Self { state }
    }

    pub(crate) fn update_shortcuts(&self, shortcuts: &[ShortcutUiConfig]) {
        let signature = shortcut_signature(shortcuts);
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.signature == signature {
            return;
        }

        state.shortcuts = shortcuts.to_vec();
        state.signature = signature.clone();
        state.pressed = false;
        state.event_counter = state.event_counter.saturating_add(1);
        logger::info(format!("hotkey monitor shortcuts updated: {signature}"));
    }

    pub(crate) fn install_hooks_delayed(&self, delay: Duration, reason: &'static str) {
        start_hook_thread(delay, reason);
    }

    pub(crate) fn snapshot(&self) -> HotkeyMonitorSnapshot {
        let Ok(state) = self.state.lock() else {
            return HotkeyMonitorSnapshot::default();
        };
        HotkeyMonitorSnapshot {
            pressed: state.pressed,
            hotkey: state.hotkey.clone(),
            event_counter: state.event_counter,
        }
    }
}

pub(crate) fn hotkey_state(shortcuts: &[ShortcutUiConfig]) -> (bool, String) {
    for shortcut in shortcuts {
        if !shortcut.enabled {
            continue;
        }
        if shortcut_is_down(shortcut) {
            return (true, display_name(shortcut));
        }
    }
    (false, String::new())
}

pub(crate) fn capture_pressed_shortcut() -> Option<(String, String)> {
    for (key, input_type, vk) in mouse_capture_candidates() {
        if key_is_down(vk) {
            return Some((key, input_type));
        }
    }

    let modifiers = pressed_modifier_names();
    if let Some(primary) = keyboard_capture_candidates()
        .into_iter()
        .find(|(key, vk)| !is_modifier_name(key) && key_is_down(*vk))
        .map(|(key, _)| key)
    {
        let mut parts = modifiers;
        parts.push(primary);
        return Some((parts.join("+"), "keyboard".to_owned()));
    }

    if modifiers.len() >= 2 {
        return Some((modifiers.join("+"), "keyboard".to_owned()));
    }

    None
}

fn display_name(shortcut: &ShortcutUiConfig) -> String {
    if shortcut.input_type == "mouse" {
        format!("Mouse {}", shortcut.key.to_uppercase())
    } else {
        shortcut.key.clone()
    }
}

fn shortcut_signature(shortcuts: &[ShortcutUiConfig]) -> String {
    if shortcuts.is_empty() {
        return "none".to_owned();
    }

    shortcuts
        .iter()
        .enumerate()
        .map(|(index, shortcut)| {
            format!(
                "#{index}:enabled={} key={} type={} suppress={} hold={}",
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

fn matching_shortcut(
    shortcuts: &[ShortcutUiConfig],
    vk: i32,
    input_type: &str,
    down: bool,
) -> Option<(String, bool, bool)> {
    shortcuts
        .iter()
        .filter(|shortcut| shortcut.enabled)
        .find(|shortcut| shortcut_event_matches(shortcut, vk, input_type))
        .filter(|shortcut| !down || shortcut_is_down(shortcut))
        .map(|shortcut| {
            (
                display_name(shortcut),
                shortcut.hold_mode,
                shortcut_is_down(shortcut),
            )
        })
}

#[cfg(windows)]
fn install_hook_state(state: Arc<Mutex<HotkeyMonitorState>>) {
    hooks::install_state(state);
}

#[cfg(not(windows))]
fn install_hook_state(_state: Arc<Mutex<HotkeyMonitorState>>) {}

#[cfg(windows)]
fn start_hook_thread(delay: Duration, reason: &'static str) {
    hooks::start(delay, reason);
}

#[cfg(not(windows))]
fn start_hook_thread(_delay: Duration, _reason: &'static str) {}

fn mouse_capture_candidates() -> Vec<(String, String, i32)> {
    vec![
        ("x1".to_owned(), "mouse".to_owned(), 0x05),
        ("x2".to_owned(), "mouse".to_owned(), 0x06),
    ]
}

fn keyboard_capture_candidates() -> Vec<(String, i32)> {
    let mut keys = vec![
        ("ctrl".to_owned(), 0x11),
        ("shift".to_owned(), 0x10),
        ("alt".to_owned(), 0x12),
        ("cmd".to_owned(), 0x5B),
        ("caps_lock".to_owned(), 0x14),
        ("space".to_owned(), 0x20),
        ("enter".to_owned(), 0x0D),
        ("tab".to_owned(), 0x09),
        ("backspace".to_owned(), 0x08),
        ("delete".to_owned(), 0x2E),
        ("insert".to_owned(), 0x2D),
        ("home".to_owned(), 0x24),
        ("end".to_owned(), 0x23),
        ("page_up".to_owned(), 0x21),
        ("page_down".to_owned(), 0x22),
        ("esc".to_owned(), 0x1B),
        ("print_screen".to_owned(), 0x2C),
        ("pause".to_owned(), 0x13),
        ("up".to_owned(), 0x26),
        ("down".to_owned(), 0x28),
        ("left".to_owned(), 0x25),
        ("right".to_owned(), 0x27),
    ];

    for i in 1..=24 {
        keys.push((format!("f{i}"), 0x70 + i - 1));
    }
    for ch in b'0'..=b'9' {
        keys.push(((ch as char).to_string(), ch as i32));
    }
    for ch in b'A'..=b'Z' {
        keys.push(((ch as char).to_ascii_lowercase().to_string(), ch as i32));
    }

    keys
}

fn key_is_down(vk: i32) -> bool {
    #[cfg(windows)]
    unsafe {
        return windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk)
            & 0x8000u16 as i16
            != 0;
    }

    #[cfg(not(windows))]
    {
        let _ = vk;
        false
    }
}

fn shortcut_is_down(shortcut: &ShortcutUiConfig) -> bool {
    let parts = shortcut_parts(&shortcut.key);
    if parts.is_empty() {
        return false;
    }

    parts.iter().all(|part| {
        key_variants(part, &shortcut.input_type)
            .into_iter()
            .any(key_is_down)
    })
}

fn shortcut_event_matches(shortcut: &ShortcutUiConfig, vk: i32, input_type: &str) -> bool {
    if shortcut.input_type != input_type {
        return false;
    }

    shortcut_parts(&shortcut.key)
        .iter()
        .any(|part| key_variants(part, &shortcut.input_type).contains(&vk))
}

fn shortcut_parts(key: &str) -> Vec<String> {
    key.split('+')
        .map(normalize_key_name)
        .filter(|part| !part.is_empty())
        .collect()
}

fn normalize_key_name(key: &str) -> String {
    let key = key.trim().to_ascii_lowercase().replace(' ', "_");
    match key.as_str() {
        "control" => "ctrl".to_owned(),
        "windows" | "win" | "super" | "command" => "cmd".to_owned(),
        "windows_l" | "win_l" | "super_l" | "command_l" => "cmd_l".to_owned(),
        "windows_r" | "win_r" | "super_r" | "command_r" => "cmd_r".to_owned(),
        "escape" => "esc".to_owned(),
        "capslock" => "caps_lock".to_owned(),
        other => other.to_owned(),
    }
}

fn key_variants(key: &str, input_type: &str) -> Vec<i32> {
    let key = normalize_key_name(key);
    if input_type == "mouse" {
        match key.as_str() {
            "x1" => return vec![0x05],
            "x2" => return vec![0x06],
            _ => {}
        }
    }

    if key.len() == 1 {
        let ch = key.as_bytes()[0];
        if ch.is_ascii_alphabetic() {
            return vec![ch.to_ascii_uppercase() as i32];
        }
        if ch.is_ascii_digit() {
            return vec![ch as i32];
        }
    }

    if let Some(num) = key.strip_prefix('f').and_then(|v| v.parse::<i32>().ok()) {
        if (1..=24).contains(&num) {
            return vec![0x70 + num - 1];
        }
    }

    match key.as_str() {
        "caps_lock" => vec![0x14],
        "num_lock" => vec![0x90],
        "scroll_lock" => vec![0x91],
        "space" => vec![0x20],
        "enter" => vec![0x0D],
        "tab" => vec![0x09],
        "backspace" => vec![0x08],
        "delete" => vec![0x2E],
        "insert" => vec![0x2D],
        "home" => vec![0x24],
        "end" => vec![0x23],
        "page_up" => vec![0x21],
        "page_down" => vec![0x22],
        "esc" => vec![0x1B],
        "print_screen" => vec![0x2C],
        "pause" => vec![0x13],
        "menu" => vec![0x5D],
        "left" => vec![0x25],
        "up" => vec![0x26],
        "right" => vec![0x27],
        "down" => vec![0x28],
        "shift" => vec![0x10, 0xA0, 0xA1],
        "shift_l" => vec![0xA0],
        "shift_r" => vec![0xA1],
        "ctrl" => vec![0x11, 0xA2, 0xA3],
        "ctrl_l" => vec![0xA2],
        "ctrl_r" => vec![0xA3],
        "alt" => vec![0x12, 0xA4, 0xA5],
        "alt_l" => vec![0xA4],
        "alt_gr" | "alt_r" => vec![0xA5],
        "cmd" => vec![0x5B, 0x5C],
        "cmd_l" => vec![0x5B],
        "cmd_r" => vec![0x5C],
        _ => Vec::new(),
    }
}

fn pressed_modifier_names() -> Vec<String> {
    ["ctrl", "shift", "alt", "cmd"]
        .into_iter()
        .filter(|name| key_variants(name, "keyboard").into_iter().any(key_is_down))
        .map(str::to_owned)
        .collect()
}

fn is_modifier_name(key: &str) -> bool {
    matches!(
        normalize_key_name(key).as_str(),
        "ctrl"
            | "ctrl_l"
            | "ctrl_r"
            | "shift"
            | "shift_l"
            | "shift_r"
            | "alt"
            | "alt_l"
            | "alt_r"
            | "alt_gr"
            | "cmd"
            | "cmd_l"
            | "cmd_r"
    )
}

#[cfg(windows)]
mod hooks {
    use std::mem::zeroed;
    use std::ptr::null_mut;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
        SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP,
        WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP, XBUTTON1, XBUTTON2,
    };

    use super::{HotkeyMonitorState, matching_shortcut};
    use crate::logger;

    static STATE: OnceLock<Arc<Mutex<HotkeyMonitorState>>> = OnceLock::new();

    pub(super) fn install_state(state: Arc<Mutex<HotkeyMonitorState>>) {
        let _ = STATE.set(state);
    }

    pub(super) fn start(delay: Duration, reason: &'static str) {
        thread::spawn(move || {
            if !delay.is_zero() {
                thread::sleep(delay);
            }

            unsafe {
                run_hook_loop(reason);
            }
        });
    }

    unsafe fn run_hook_loop(reason: &'static str) {
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) } as HINSTANCE;
        let keyboard_hook =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), instance, 0) };
        let mouse_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), instance, 0) };

        logger::info(format!(
            "hotkey hook installed reason={reason} keyboard={keyboard_hook:p} mouse={mouse_hook:p}"
        ));

        if keyboard_hook.is_null() && mouse_hook.is_null() {
            logger::error("hotkey hook install failed: both hooks are null");
            return;
        }

        let mut msg: MSG = unsafe { zeroed() };
        while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let msg = wparam as u32;
            if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) {
                let data = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
                let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
                update_state(data.vkCode as i32, "keyboard", down);
            }
        }

        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            let msg = wparam as u32;
            if matches!(msg, WM_XBUTTONDOWN | WM_XBUTTONUP) {
                let data = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
                let button = ((data.mouseData >> 16) & 0xffff) as u16;
                let vk = match button {
                    XBUTTON1 => Some(0x05),
                    XBUTTON2 => Some(0x06),
                    _ => None,
                };
                if let Some(vk) = vk {
                    update_state(vk, "mouse", msg == WM_XBUTTONDOWN);
                }
            }
        }

        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    fn update_state(vk: i32, input_type: &str, down: bool) {
        let Some(state) = STATE.get() else {
            return;
        };
        let Ok(mut state) = state.lock() else {
            return;
        };

        let Some((name, hold_mode, shortcut_down)) =
            matching_shortcut(&state.shortcuts, vk, input_type, down)
        else {
            return;
        };

        if hold_mode {
            if down && shortcut_down {
                if !state.pressed || state.hotkey != name {
                    state.pressed = true;
                    state.hotkey = name.clone();
                    state.event_counter = state.event_counter.saturating_add(1);
                    logger::info(format!(
                        "hotkey hook down key={name} type={input_type} vk={vk}"
                    ));
                }
            } else if !down && state.pressed && state.hotkey == name {
                state.pressed = false;
                state.event_counter = state.event_counter.saturating_add(1);
                logger::info(format!(
                    "hotkey hook up key={name} type={input_type} vk={vk}"
                ));
            }
        } else if down {
            state.pressed = !state.pressed;
            state.hotkey = name.clone();
            state.event_counter = state.event_counter.saturating_add(1);
            logger::info(format!(
                "hotkey hook toggle key={name} type={input_type} vk={vk} pressed={}",
                state.pressed
            ));
        }
    }
}
