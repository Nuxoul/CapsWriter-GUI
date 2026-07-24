# CapsWriter GUI

CapsWriter GUI 是 [CapsWriter-Offline](https://github.com/HaujetZhao/CapsWriter-Offline/) 的 Rust + egui 图形界面封装。

它不替代 CapsWriter-Offline 的识别核心，也不包含模型文件；你需要先准备好原版 CapsWriter-Offline，再把打包后的 `CapsWriter-GUI.exe` 放到原项目根目录运行。

## 功能

- 深色、紧凑的桌面 GUI。
- 一键启动和停止 CapsWriter-Offline 的服务端、客户端。
- 可视化配置界面，不需要直接编辑 Python 配置文件。
- 支持编辑语音热键，包括键盘、鼠标侧键和组合键。
- 录音时显示屏幕底部胶囊 UI，带音频波形反馈。
- 支持开机自启、静默启动、启动后自动开启服务、关闭窗口时隐藏到系统托盘。
- 生成的 exe 使用 CapsWriter-Offline 自带图标，并带管理员权限 manifest。

## 如何使用

1. 先下载并解压原项目：[CapsWriter-Offline](https://github.com/HaujetZhao/CapsWriter-Offline/)。
2. 确认原项目根目录里存在这些文件或目录：
   - `start_server.exe`
   - `start_client.exe`
   - `config_server.py`
   - `config_client.py`
   - `models/`
3. 将打包好的 `CapsWriter-GUI.exe` 放到 CapsWriter-Offline 根目录。
4. 双击运行 `CapsWriter-GUI.exe`。程序会请求管理员权限，用于执行 GPU 加速命令和全局热键监听。
5. 在 `运行` 页面启动识别服务。服务端准备完成后，客户端会连接服务端。
6. 在 `配置` 页面修改热键、服务端、客户端、热词和高级文本配置。
7. 修改配置后点击保存配置，再重启识别服务让配置生效。

## 热键说明

在配置界面点击热键输入框后，直接按下想要绑定的键盘按键或鼠标侧键即可。

常见写法：

- `caps_lock`：Caps Lock
- `f12`：F12
- `space`：空格
- `x1` / `x2`：鼠标侧键
- `ctrl+cmd`：Ctrl + Windows 键

其中 `cmd` 表示 Windows 键。

## 构建

如果本仓库位于 CapsWriter-Offline 根目录下的 `gui` 目录，推荐在 CapsWriter-Offline 根目录执行：

```powershell
.\build_gui.ps1
```

构建完成后，根目录会生成最终使用的单文件：

```text
CapsWriter-GUI.exe
```

也可以只在 `gui` 目录内构建 Rust 程序：

```powershell
cargo build --release
```

这种方式生成的 exe 位于 `gui\target\release\`，主要用于开发调试。最终分发仍建议使用根目录的 `build_gui.ps1`，它会处理图标、管理员权限 manifest 和根目录输出。

## 运行位置

最终的 `CapsWriter-GUI.exe` 必须放在 CapsWriter-Offline 根目录运行，也就是和下面这些文件同级：

```text
CapsWriter-Offline\
  CapsWriter-GUI.exe
  start_server.exe
  start_client.exe
  config_server.py
  config_client.py
  models\
```

## 日志

程序运行时会在 CapsWriter-Offline 根目录输出日志：

```text
CapsWriter-GUI.log
```

如果热键、胶囊 UI、服务端启动或模型加载出现问题，优先查看这个日志文件。
