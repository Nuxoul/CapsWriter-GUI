# Release Notes

## v0.2.0

### 修复与改进

- 新增系统托盘，支持左键托盘图标恢复主窗口。
- 新增托盘右键菜单，可显示主窗口或完全退出程序。
- 修复窗口隐藏后托盘命令无法被处理的问题。
- 修复关闭按钮、最小化和“立即隐藏到系统托盘”的行为冲突。
- 静默启动及关闭窗口时可按设置隐藏到系统托盘，识别服务继续运行。

## v0.1.0

CapsWriter GUI 是 [CapsWriter-Offline](https://github.com/HaujetZhao/CapsWriter-Offline/) 的 Rust + egui 图形界面封装，用于给原版离线语音输入工具补充桌面 GUI。

### 主要功能

- 提供深色、紧凑的运行和配置界面。
- 支持启动、停止 CapsWriter-Offline 服务端和客户端。
- 支持通过 UI 编辑客户端、服务端、热词、规则和高级文本配置。
- 支持键盘、鼠标侧键、组合键热键编辑。
- 录音时显示屏幕底部胶囊 UI，并展示音频波形反馈。
- 支持开机自启、静默启动、启动后自动开启服务、关闭窗口时隐藏到系统托盘。
- 打包后的单文件 `CapsWriter-GUI.exe` 可直接放到 CapsWriter-Offline 根目录运行。

### 使用说明

1. 先准备原项目：[CapsWriter-Offline](https://github.com/HaujetZhao/CapsWriter-Offline/)。
2. 将 `CapsWriter-GUI.exe` 放到 CapsWriter-Offline 根目录。
3. 双击运行 `CapsWriter-GUI.exe`，按提示授予管理员权限。
4. 在 GUI 的 `运行` 页面启动识别服务。
5. 在 `配置` 页面修改热键和识别相关配置，保存后重启服务生效。

### 兼容说明

- 本项目不包含 CapsWriter-Offline 的模型、服务端、客户端和 Python 配置文件。
- `CapsWriter-GUI.exe` 需要和 `start_server.exe`、`start_client.exe`、`config_server.py`、`config_client.py`、`models/` 放在同一目录。
- 如果遇到服务端启动、热键或胶囊 UI 问题，请查看根目录的 `CapsWriter-GUI.log`。
