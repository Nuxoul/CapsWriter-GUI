use std::fs;
use std::path::Path;

use crate::util::{decode_bytes, read_text};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigPage {
    Gui,
    Client,
    Server,
    Hotwords,
    Advanced,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditableFile {
    ClientConfig,
    ServerConfig,
    ClientHotwords,
    ClientRules,
    ServerHotwords,
}

impl EditableFile {
    pub(crate) const ALL: [EditableFile; 5] = [
        EditableFile::ClientConfig,
        EditableFile::ServerConfig,
        EditableFile::ClientHotwords,
        EditableFile::ClientRules,
        EditableFile::ServerHotwords,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            EditableFile::ClientConfig => "客户端配置",
            EditableFile::ServerConfig => "服务端配置",
            EditableFile::ClientHotwords => "客户端热词",
            EditableFile::ClientRules => "正则规则",
            EditableFile::ServerHotwords => "服务端热词",
        }
    }

    pub(crate) fn file_name(self) -> &'static str {
        match self {
            EditableFile::ClientConfig => "config_client.py",
            EditableFile::ServerConfig => "config_server.py",
            EditableFile::ClientHotwords => "hot.txt",
            EditableFile::ClientRules => "hot-rule.txt",
            EditableFile::ServerHotwords => "hot-server.txt",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HotFile {
    ClientHotwords,
    ClientRules,
    ServerHotwords,
}

impl HotFile {
    pub(crate) const ALL: [HotFile; 3] = [
        HotFile::ClientHotwords,
        HotFile::ClientRules,
        HotFile::ServerHotwords,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            HotFile::ClientHotwords => "客户端热词",
            HotFile::ClientRules => "正则规则",
            HotFile::ServerHotwords => "服务端热词",
        }
    }

    pub(crate) fn file_name(self) -> &'static str {
        match self {
            HotFile::ClientHotwords => "hot.txt",
            HotFile::ClientRules => "hot-rule.txt",
            HotFile::ServerHotwords => "hot-server.txt",
        }
    }
}

#[derive(Clone)]
pub(crate) struct ShortcutUiConfig {
    pub(crate) key: String,
    pub(crate) input_type: String,
    pub(crate) suppress: bool,
    pub(crate) hold_mode: bool,
    pub(crate) enabled: bool,
}

impl Default for ShortcutUiConfig {
    fn default() -> Self {
        Self {
            key: "caps_lock".to_owned(),
            input_type: "keyboard".to_owned(),
            suppress: true,
            hold_mode: true,
            enabled: true,
        }
    }
}

#[derive(Clone)]
pub(crate) struct ClientUiConfig {
    pub(crate) addr: String,
    pub(crate) port: String,
    pub(crate) shortcuts: Vec<ShortcutUiConfig>,
    pub(crate) threshold: f32,
    pub(crate) paste: bool,
    pub(crate) restore_clip: bool,
    pub(crate) save_audio: bool,
    pub(crate) context: String,
    pub(crate) language: String,
    pub(crate) hot: bool,
    pub(crate) hot_thresh: f32,
    pub(crate) hot_similar: f32,
    pub(crate) hot_rule: bool,
    pub(crate) llm_enabled: bool,
    pub(crate) llm_stop_key: String,
    pub(crate) enable_tray: bool,
    pub(crate) log_level: String,
    pub(crate) mic_seg_duration: i32,
    pub(crate) mic_seg_overlap: i32,
    pub(crate) file_seg_duration: i32,
    pub(crate) file_seg_overlap: i32,
    pub(crate) file_save_srt: bool,
    pub(crate) file_save_txt: bool,
    pub(crate) file_save_json: bool,
    pub(crate) file_save_merge: bool,
    pub(crate) udp_broadcast: bool,
    pub(crate) udp_control: bool,
}

impl ClientUiConfig {
    fn from_text(text: &str) -> Self {
        Self {
            addr: py_string(text, "addr", "127.0.0.1"),
            port: py_string(text, "port", "6016"),
            shortcuts: parse_shortcuts(text),
            threshold: py_f32(text, "threshold", 0.3),
            paste: py_bool(text, "paste", false),
            restore_clip: py_bool(text, "restore_clip", true),
            save_audio: py_bool(text, "save_audio", true),
            context: py_string(text, "context", ""),
            language: py_string(text, "language", "auto"),
            hot: py_bool(text, "hot", true),
            hot_thresh: py_f32(text, "hot_thresh", 0.85),
            hot_similar: py_f32(text, "hot_similar", 0.6),
            hot_rule: py_bool(text, "hot_rule", true),
            llm_enabled: py_bool(text, "llm_enabled", true),
            llm_stop_key: py_string(text, "llm_stop_key", "esc"),
            enable_tray: py_bool(text, "enable_tray", true),
            log_level: py_string(text, "log_level", "DEBUG"),
            mic_seg_duration: py_i32(text, "mic_seg_duration", 60),
            mic_seg_overlap: py_i32(text, "mic_seg_overlap", 4),
            file_seg_duration: py_i32(text, "file_seg_duration", 60),
            file_seg_overlap: py_i32(text, "file_seg_overlap", 4),
            file_save_srt: py_bool(text, "file_save_srt", true),
            file_save_txt: py_bool(text, "file_save_txt", true),
            file_save_json: py_bool(text, "file_save_json", true),
            file_save_merge: py_bool(text, "file_save_merge", false),
            udp_broadcast: py_bool(text, "udp_broadcast", false),
            udp_control: py_bool(text, "udp_control", false),
        }
    }

    pub(crate) fn apply_to_text(&self, text: &str) -> String {
        let mut out = replace_shortcuts_block(text, &self.shortcuts);
        out = replace_py_value(&out, "addr", &py_quote(&self.addr));
        out = replace_py_value(&out, "port", &py_quote(&self.port));
        out = replace_py_value(&out, "threshold", &format_float(self.threshold));
        out = replace_py_value(&out, "paste", py_bool_expr(self.paste));
        out = replace_py_value(&out, "restore_clip", py_bool_expr(self.restore_clip));
        out = replace_py_value(&out, "save_audio", py_bool_expr(self.save_audio));
        out = replace_py_value(&out, "context", &py_quote(&self.context));
        out = replace_py_value(&out, "language", &py_quote(&self.language));
        out = replace_py_value(&out, "hot", py_bool_expr(self.hot));
        out = replace_py_value(&out, "hot_thresh", &format_float(self.hot_thresh));
        out = replace_py_value(&out, "hot_similar", &format_float(self.hot_similar));
        out = replace_py_value(&out, "hot_rule", py_bool_expr(self.hot_rule));
        out = replace_py_value(&out, "llm_enabled", py_bool_expr(self.llm_enabled));
        out = replace_py_value(&out, "llm_stop_key", &py_quote(&self.llm_stop_key));
        out = replace_py_value(&out, "enable_tray", py_bool_expr(self.enable_tray));
        out = replace_py_value(&out, "log_level", &py_quote(&self.log_level));
        out = replace_py_value(&out, "mic_seg_duration", &self.mic_seg_duration.to_string());
        out = replace_py_value(&out, "mic_seg_overlap", &self.mic_seg_overlap.to_string());
        out = replace_py_value(
            &out,
            "file_seg_duration",
            &self.file_seg_duration.to_string(),
        );
        out = replace_py_value(&out, "file_seg_overlap", &self.file_seg_overlap.to_string());
        out = replace_py_value(&out, "file_save_srt", py_bool_expr(self.file_save_srt));
        out = replace_py_value(&out, "file_save_txt", py_bool_expr(self.file_save_txt));
        out = replace_py_value(&out, "file_save_json", py_bool_expr(self.file_save_json));
        out = replace_py_value(&out, "file_save_merge", py_bool_expr(self.file_save_merge));
        out = replace_py_value(&out, "udp_broadcast", py_bool_expr(self.udp_broadcast));
        replace_py_value(&out, "udp_control", py_bool_expr(self.udp_control))
    }
}

#[derive(Clone)]
pub(crate) struct ServerUiConfig {
    pub(crate) addr: String,
    pub(crate) port: String,
    pub(crate) model_type: String,
    pub(crate) format_num: bool,
    pub(crate) format_spell: bool,
    pub(crate) enable_tray: bool,
    pub(crate) log_level: String,
    pub(crate) aligner_idle_timeout: i32,
    pub(crate) gpu_boost_enabled: bool,
    pub(crate) gpu_boost_cmd: String,
    pub(crate) gpu_unboost_cmd: String,
    pub(crate) gpu_unboost_timeout: i32,
    pub(crate) qwen_llm_use_gpu: bool,
    pub(crate) fun_asr_llm_use_gpu: bool,
}

impl ServerUiConfig {
    fn from_text(text: &str) -> Self {
        Self {
            addr: py_string(text, "addr", "0.0.0.0"),
            port: py_string(text, "port", "6016"),
            model_type: py_string(text, "model_type", "qwen_asr"),
            format_num: py_bool(text, "format_num", true),
            format_spell: py_bool(text, "format_spell", true),
            enable_tray: py_bool(text, "enable_tray", true),
            log_level: py_string(text, "log_level", "DEBUG"),
            aligner_idle_timeout: py_i32(text, "aligner_idle_timeout", 10),
            gpu_boost_enabled: py_bool(text, "gpu_boost_enabled", false),
            gpu_boost_cmd: py_string(text, "gpu_boost_cmd", "nvidia-smi -lmc 9000"),
            gpu_unboost_cmd: py_string(text, "gpu_unboost_cmd", "nvidia-smi -rmc"),
            gpu_unboost_timeout: py_i32(text, "gpu_unboost_timeout", 1),
            qwen_llm_use_gpu: py_bool_in_class(text, "Qwen3ASRGGUFArgs", "llm_use_gpu", false),
            fun_asr_llm_use_gpu: py_bool_in_class(text, "FunASRNanoGGUFArgs", "llm_use_gpu", true),
        }
    }

    pub(crate) fn apply_to_text(&self, text: &str) -> String {
        let mut out = text.to_owned();
        out = replace_py_value(&out, "addr", &py_quote(&self.addr));
        out = replace_py_value(&out, "port", &py_quote(&self.port));
        out = replace_py_value(&out, "model_type", &py_quote(&self.model_type));
        out = replace_py_value(&out, "format_num", py_bool_expr(self.format_num));
        out = replace_py_value(&out, "format_spell", py_bool_expr(self.format_spell));
        out = replace_py_value(&out, "enable_tray", py_bool_expr(self.enable_tray));
        out = replace_py_value(&out, "log_level", &py_quote(&self.log_level));
        out = replace_py_value(
            &out,
            "aligner_idle_timeout",
            &self.aligner_idle_timeout.to_string(),
        );
        out = replace_py_value(
            &out,
            "gpu_boost_enabled",
            py_bool_expr(self.gpu_boost_enabled),
        );
        out = replace_py_value(&out, "gpu_boost_cmd", &py_quote(&self.gpu_boost_cmd));
        out = replace_py_value(&out, "gpu_unboost_cmd", &py_quote(&self.gpu_unboost_cmd));
        out = replace_py_value(
            &out,
            "gpu_unboost_timeout",
            &self.gpu_unboost_timeout.to_string(),
        );
        out = replace_py_value_in_class(
            &out,
            "Qwen3ASRGGUFArgs",
            "llm_use_gpu",
            py_bool_expr(self.qwen_llm_use_gpu),
        );
        replace_py_value_in_class(
            &out,
            "FunASRNanoGGUFArgs",
            "llm_use_gpu",
            py_bool_expr(self.fun_asr_llm_use_gpu),
        )
    }
}

pub(crate) struct StructuredConfig {
    pub(crate) client_raw: String,
    pub(crate) server_raw: String,
    pub(crate) client: ClientUiConfig,
    pub(crate) server: ServerUiConfig,
    pub(crate) dirty: bool,
    pub(crate) status: String,
}

impl StructuredConfig {
    pub(crate) fn load(root: &Path) -> Self {
        let client_raw = read_text(root.join("config_client.py"));
        let server_raw = read_text(root.join("config_server.py"));
        Self {
            client: ClientUiConfig::from_text(&client_raw),
            server: ServerUiConfig::from_text(&server_raw),
            client_raw,
            server_raw,
            dirty: false,
            status: "配置已载入".to_owned(),
        }
    }
}

pub(crate) fn load_lines(path: impl AsRef<Path>) -> Result<Vec<String>, String> {
    fs::read(path.as_ref())
        .map(|bytes| {
            decode_bytes(&bytes)
                .lines()
                .map(|line| line.to_owned())
                .collect()
        })
        .map_err(|err| err.to_string())
}

fn parse_shortcuts(text: &str) -> Vec<ShortcutUiConfig> {
    let Some((start, end, _indent)) = shortcuts_bounds(text) else {
        return vec![
            ShortcutUiConfig::default(),
            ShortcutUiConfig {
                key: "x2".to_owned(),
                input_type: "mouse".to_owned(),
                ..ShortcutUiConfig::default()
            },
        ];
    };

    let block = text
        .lines()
        .skip(start)
        .take(end - start + 1)
        .collect::<Vec<_>>()
        .join("\n");
    let mut shortcuts = Vec::new();
    let mut depth = 0_i32;
    let mut item = String::new();

    for ch in block.chars() {
        if ch == '{' {
            depth += 1;
            item.clear();
        } else if ch == '}' && depth > 0 {
            depth -= 1;
            shortcuts.push(parse_shortcut_dict(&item));
            item.clear();
        } else if depth > 0 {
            item.push(ch);
        }
    }

    if shortcuts.is_empty() {
        vec![ShortcutUiConfig::default()]
    } else {
        shortcuts
    }
}

fn parse_shortcut_dict(text: &str) -> ShortcutUiConfig {
    ShortcutUiConfig {
        key: dict_string(text, "key", "caps_lock"),
        input_type: dict_string(text, "type", "keyboard"),
        suppress: dict_bool(text, "suppress", true),
        hold_mode: dict_bool(text, "hold_mode", true),
        enabled: dict_bool(text, "enabled", true),
    }
}

fn replace_shortcuts_block(text: &str, shortcuts: &[ShortcutUiConfig]) -> String {
    let Some((start, end, indent)) = shortcuts_bounds(text) else {
        return text.to_owned();
    };

    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::new();
    let had_trailing_newline = text.ends_with('\n');

    for line in &lines[..start] {
        out.push_str(line);
        out.push('\n');
    }

    out.push_str(&format!("{indent}shortcuts = [\n"));
    for shortcut in shortcuts {
        out.push_str(&format!("{indent}    {{\n"));
        out.push_str(&format!(
            "{indent}        'key': {},\n",
            py_quote(&shortcut.key)
        ));
        out.push_str(&format!(
            "{indent}        'type': {},\n",
            py_quote(&shortcut.input_type)
        ));
        out.push_str(&format!(
            "{indent}        'suppress': {},\n",
            py_bool_expr(shortcut.suppress)
        ));
        out.push_str(&format!(
            "{indent}        'hold_mode': {},\n",
            py_bool_expr(shortcut.hold_mode)
        ));
        out.push_str(&format!(
            "{indent}        'enabled': {}\n",
            py_bool_expr(shortcut.enabled)
        ));
        out.push_str(&format!("{indent}    }},\n"));
    }
    out.push_str(&format!("{indent}]\n"));

    for line in &lines[end + 1..] {
        out.push_str(line);
        out.push('\n');
    }

    if !had_trailing_newline && out.ends_with('\n') {
        out.pop();
    }
    out
}

fn shortcuts_bounds(text: &str) -> Option<(usize, usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("shortcuts") || !trimmed.contains('=') || !trimmed.contains('[') {
            continue;
        }

        let indent = line[..line.len() - trimmed.len()].to_owned();
        let mut depth = 0_i32;
        for (offset, current) in lines[index..].iter().enumerate() {
            for ch in current.chars() {
                match ch {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    _ => {}
                }
            }
            if depth <= 0 {
                return Some((index, index + offset, indent));
            }
        }
    }
    None
}

fn dict_string(text: &str, key: &str, default: &str) -> String {
    dict_value(text, key)
        .map(|value| unquote_py_string(value.trim()))
        .unwrap_or_else(|| default.to_owned())
}

fn dict_bool(text: &str, key: &str, default: bool) -> bool {
    dict_value(text, key)
        .map(|value| value.trim() == "True" || value.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(default)
}

fn dict_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let quoted = format!("'{key}'");
    let double = format!("\"{key}\"");
    let key_pos = text.find(&quoted).or_else(|| text.find(&double))?;
    let after_key = &text[key_pos..];
    let colon = after_key.find(':')?;
    let value_start = key_pos + colon + 1;
    let rest = &text[value_start..];
    let end = rest
        .char_indices()
        .find_map(|(index, ch)| {
            if matches!(ch, ',' | '\n' | '}') {
                Some(index)
            } else {
                None
            }
        })
        .unwrap_or(rest.len());
    let value = &rest[..end];
    let comment = value.find('#').unwrap_or(value.len());
    Some(value[..comment].trim())
}

fn py_expr(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        if let Some((_, value_comment)) = assignment_parts(line, key) {
            let (value, _) = split_value_comment(value_comment);
            return Some(value.trim().to_owned());
        }
    }
    None
}

fn py_string(text: &str, key: &str, default: &str) -> String {
    py_expr(text, key)
        .map(|expr| unquote_py_string(&expr))
        .unwrap_or_else(|| default.to_owned())
}

fn py_bool(text: &str, key: &str, default: bool) -> bool {
    py_expr(text, key)
        .map(|expr| expr == "True" || expr.eq_ignore_ascii_case("true"))
        .unwrap_or(default)
}

fn py_bool_in_class(text: &str, class_name: &str, key: &str, default: bool) -> bool {
    let mut in_target_class = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("class ") && trimmed.contains(':') {
            in_target_class = trimmed
                .strip_prefix("class ")
                .is_some_and(|rest| rest.starts_with(class_name));
            continue;
        }

        if in_target_class {
            if let Some((_, value_comment)) = assignment_parts(line, key) {
                let (value, _) = split_value_comment(value_comment);
                let value = value.trim();
                return value == "True" || value.eq_ignore_ascii_case("true");
            }
        }
    }
    default
}

fn py_i32(text: &str, key: &str, default: i32) -> i32 {
    py_expr(text, key)
        .and_then(|expr| expr.parse::<i32>().ok())
        .unwrap_or(default)
}

fn py_f32(text: &str, key: &str, default: f32) -> f32 {
    py_expr(text, key)
        .and_then(|expr| expr.parse::<f32>().ok())
        .unwrap_or(default)
}

fn replace_py_value(text: &str, key: &str, value: &str) -> String {
    let had_trailing_newline = text.ends_with('\n');
    let mut replaced = false;
    let mut lines = Vec::new();

    for line in text.lines() {
        if !replaced {
            if let Some((prefix, value_comment)) = assignment_parts(line, key) {
                let (_, comment) = split_value_comment(value_comment);
                lines.push(format!("{prefix} {value}{comment}"));
                replaced = true;
                continue;
            }
        }
        lines.push(line.to_owned());
    }

    let mut out = lines.join("\n");
    if had_trailing_newline {
        out.push('\n');
    }
    out
}

fn replace_py_value_in_class(text: &str, class_name: &str, key: &str, value: &str) -> String {
    let had_trailing_newline = text.ends_with('\n');
    let mut replaced = false;
    let mut in_target_class = false;
    let mut lines = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("class ") && trimmed.contains(':') {
            in_target_class = trimmed
                .strip_prefix("class ")
                .is_some_and(|rest| rest.starts_with(class_name));
            lines.push(line.to_owned());
            continue;
        }

        if in_target_class && !replaced {
            if let Some((prefix, value_comment)) = assignment_parts(line, key) {
                let (_, comment) = split_value_comment(value_comment);
                lines.push(format!("{prefix} {value}{comment}"));
                replaced = true;
                continue;
            }
        }

        lines.push(line.to_owned());
    }

    let mut out = lines.join("\n");
    if had_trailing_newline {
        out.push('\n');
    }
    out
}

fn assignment_parts<'a>(line: &'a str, key: &str) -> Option<(&'a str, &'a str)> {
    let leading_len = line.len() - line.trim_start().len();
    let trimmed = &line[leading_len..];
    if !trimmed.starts_with(key) {
        return None;
    }
    let rest = &trimmed[key.len()..];
    let next = rest.chars().next()?;
    if !(next.is_whitespace() || next == '=') {
        return None;
    }
    let eq_rel = rest.find('=')?;
    let eq_abs = leading_len + key.len() + eq_rel;
    Some((&line[..=eq_abs], &line[eq_abs + 1..]))
}

fn split_value_comment(value_comment: &str) -> (&str, &str) {
    if let Some(index) = value_comment.find('#') {
        (value_comment[..index].trim_end(), &value_comment[index..])
    } else {
        (value_comment.trim_end(), "")
    }
}

fn unquote_py_string(expr: &str) -> String {
    let expr = expr.trim();
    if expr.len() >= 2 {
        let bytes = expr.as_bytes();
        if (bytes[0] == b'\'' && bytes[expr.len() - 1] == b'\'')
            || (bytes[0] == b'"' && bytes[expr.len() - 1] == b'"')
        {
            return expr[1..expr.len() - 1]
                .replace("\\'", "'")
                .replace("\\\"", "\"")
                .replace("\\\\", "\\");
        }
    }
    expr.to_owned()
}

fn py_quote(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn py_bool_expr(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

fn format_float(value: f32) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}
