# CapsWriter GUI

Rust + egui GUI wrapper for CapsWriter-Offline.

## Build

```powershell
cargo build --release
```

When this project is placed as the `gui` directory inside a CapsWriter-Offline root, run the root `build_gui.ps1` script to produce the final single-file `CapsWriter-GUI.exe` with icon and administrator manifest.

## Runtime

Put the generated `CapsWriter-GUI.exe` in the CapsWriter-Offline root directory, next to:

- `start_server.exe`
- `start_client.exe`
- `config_server.py`
- `config_client.py`
- `models/`
