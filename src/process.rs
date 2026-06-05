use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use crate::util::{apply_hidden_process_flags, clean_log_line, decode_bytes};

#[derive(Clone, Copy)]
pub(crate) enum LogKind {
    Info,
    Error,
}

pub(crate) struct LogEvent {
    pub(crate) source: String,
    pub(crate) text: String,
    pub(crate) kind: LogKind,
}

pub(crate) struct LogLine {
    pub(crate) source: String,
    pub(crate) text: String,
    pub(crate) kind: LogKind,
}

pub(crate) struct ManagedProcess {
    name: String,
    child: Option<Child>,
    started_at: Option<Instant>,
}

impl ManagedProcess {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            child: None,
            started_at: None,
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.child.is_some()
    }

    pub(crate) fn uptime(&self) -> Option<Duration> {
        self.started_at.map(|started| started.elapsed())
    }

    pub(crate) fn start(
        &mut self,
        exe: &Path,
        root: &Path,
        args: &[OsString],
        tx: Sender<LogEvent>,
    ) -> Result<(), String> {
        if self.child.is_some() {
            return Ok(());
        }
        if !exe.exists() {
            return Err(format!("找不到 {}", exe.display()));
        }

        let mut command = Command::new(exe);
        command
            .current_dir(root)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        apply_hidden_process_flags(&mut command);

        let mut child = command.spawn().map_err(|err| format!("启动失败：{err}"))?;
        let pid = child.id();

        if let Some(stdout) = child.stdout.take() {
            spawn_pipe_reader(stdout, self.name.clone(), LogKind::Info, tx.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_pipe_reader(stderr, self.name.clone(), LogKind::Error, tx.clone());
        }

        let arg_text = if args.is_empty() {
            String::new()
        } else {
            format!(
                " 参数：{}",
                args.iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        let _ = tx.send(LogEvent {
            source: self.name.clone(),
            text: format!("已启动，PID {pid}{arg_text}"),
            kind: LogKind::Info,
        });

        self.child = Some(child);
        self.started_at = Some(Instant::now());
        Ok(())
    }

    pub(crate) fn refresh(&mut self) -> Option<LogEvent> {
        let status = match self.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(Ok(status)),
                Ok(None) => None,
                Err(err) => Some(Err(err)),
            },
            None => None,
        };

        match status {
            Some(Ok(status)) => {
                self.child = None;
                self.started_at = None;
                Some(LogEvent {
                    source: self.name.clone(),
                    text: format!("已退出：{status}"),
                    kind: if status.success() {
                        LogKind::Info
                    } else {
                        LogKind::Error
                    },
                })
            }
            Some(Err(err)) => {
                self.child = None;
                self.started_at = None;
                Some(LogEvent {
                    source: self.name.clone(),
                    text: format!("状态检查失败：{err}"),
                    kind: LogKind::Error,
                })
            }
            None => None,
        }
    }

    pub(crate) fn stop(&mut self) -> Option<LogEvent> {
        let mut child = self.child.take()?;
        let pid = child.id();
        let taskkill_result = terminate_process_tree(pid);
        let _ = child.kill();
        let _ = child.wait();
        self.started_at = None;

        Some(LogEvent {
            source: self.name.clone(),
            text: match taskkill_result {
                Ok(()) => format!("已停止进程树，PID {pid}"),
                Err(err) => format!("停止 PID {pid} 时遇到问题：{err}"),
            },
            kind: LogKind::Info,
        })
    }
}

fn spawn_pipe_reader<R>(reader: R, source: String, kind: LogKind, tx: Sender<LogEvent>)
where
    R: Read + Send + 'static,
{
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buf = Vec::new();

        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    let text = clean_log_line(&decode_bytes(&buf));
                    if !text.is_empty() {
                        let _ = tx.send(LogEvent {
                            source: source.clone(),
                            text,
                            kind,
                        });
                    }
                }
                Err(err) => {
                    let _ = tx.send(LogEvent {
                        source: source.clone(),
                        text: format!("读取输出失败：{err}"),
                        kind: LogKind::Error,
                    });
                    break;
                }
            }
        }
    });
}

fn terminate_process_tree(pid: u32) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let pid_text = pid.to_string();
        let mut command = Command::new("taskkill.exe");
        command.args(["/PID", &pid_text, "/T", "/F"]);
        command.stdin(Stdio::null());
        command.stdout(Stdio::null());
        command.stderr(Stdio::null());
        apply_hidden_process_flags(&mut command);
        command.status().map(|_| ())
    }

    #[cfg(not(windows))]
    {
        let _ = pid;
        Ok(())
    }
}
