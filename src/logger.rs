//! Non-blocking background diagnostic logger with bounded lock-free channel,
//! size rotation, secret redaction, Rust panic hook, and Win32 SEH reporting at
//! `%LOCALAPPDATA%\MyNotch\my_notch.log`.

use std::backtrace::Backtrace;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::System::Diagnostics::Debug::{
    SetUnhandledExceptionFilter, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::GetCurrentThreadId;

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024; // Rotate at 5 MB
const LOG_QUEUE_CAP: usize = 4096;

enum LogCmd {
    Line(String),
    Flush(mpsc::SyncSender<()>),
}

static LOG_TX: OnceLock<SyncSender<LogCmd>> = OnceLock::new();

pub fn log_dir() -> PathBuf {
    #[cfg(test)]
    {
        let dir = std::env::temp_dir().join("MyNotch_UnitTests");
        let _ = fs::create_dir_all(&dir);
        dir
    }
    #[cfg(not(test))]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join("MyNotch");
        let _ = fs::create_dir_all(&dir);
        dir
    }
}

pub fn log_file_path() -> PathBuf {
    log_dir().join("my_notch.log")
}

fn ensure_sender() -> &'static SyncSender<LogCmd> {
    LOG_TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<LogCmd>(LOG_QUEUE_CAP);
        let _ = std::thread::Builder::new()
            .name("MyNotchLogger".to_string())
            .spawn(move || {
                let mut file = open_rotated_log();
                let mut written_since_check = 0usize;
                while let Ok(first) = rx.recv() {
                    let mut dirty = false;
                    let mut pending_flushes: Vec<mpsc::SyncSender<()>> = Vec::new();
                    match first {
                        LogCmd::Line(line) => {
                            write_one_line(&mut file, &line, &mut written_since_check);
                            dirty = true;
                        }
                        LogCmd::Flush(ack) => {
                            pending_flushes.push(ack);
                        }
                    }
                    // Drain any queued burst before flushing once
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            LogCmd::Line(line) => {
                                write_one_line(&mut file, &line, &mut written_since_check);
                                dirty = true;
                            }
                            LogCmd::Flush(ack) => {
                                pending_flushes.push(ack);
                            }
                        }
                    }
                    if dirty || !pending_flushes.is_empty() {
                        if let Some(f) = file.as_mut() {
                            let _ = f.flush();
                        }
                        for ack in pending_flushes {
                            let _ = ack.send(());
                        }
                    }
                }
            });
        tx
    })
}

fn write_one_line(file: &mut Option<File>, line: &str, written_since_check: &mut usize) {
    *written_since_check += line.len() + 2;
    if *written_since_check >= 64 * 1024 {
        *written_since_check = 0;
        if let Ok(meta) = fs::metadata(log_file_path()) {
            if meta.len() >= MAX_LOG_BYTES {
                *file = None;
                *file = open_rotated_log();
            }
        }
    }
    if file.is_none() {
        *file = open_rotated_log();
    }
    if let Some(f) = file.as_mut() {
        let _ = writeln!(f, "{line}");
    }
}

pub fn init_logging() {
    let _ = ensure_sender();
    install_crash_hooks();
    info("================ MyNotch Session Started ================");
    info(&format!("Log file path: {}", log_file_path().display()));
}

fn open_rotated_log() -> Option<File> {
    let path = log_file_path();
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() >= MAX_LOG_BYTES {
            let rotated = log_dir().join("my_notch.log.1");
            let _ = fs::remove_file(&rotated);
            let _ = fs::rename(&path, rotated);
        }
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()
}

pub fn redact_secret(secret: &str) -> String {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        "(empty)".to_string()
    } else if trimmed.len() <= 6 {
        format!("***REDACTED***(len={})", trimmed.len())
    } else {
        format!(
            "{}***REDACTED***{}(len={})",
            &trimmed[..2],
            &trimmed[trimmed.len() - 2..],
            trimmed.len()
        )
    }
}

fn format_timestamp() -> String {
    unsafe {
        let st = GetLocalTime();
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
        )
    }
}

pub fn log_line(level: &str, msg: &str) {
    let tx = ensure_sender();
    let tid = unsafe { GetCurrentThreadId() };
    let line = format!("[{}] [tid:{tid:05}] [{level}] {msg}", format_timestamp());
    // Bounded non-blocking enqueue: UI thread NEVER waits on disk or mutex I/O.
    match tx.try_send(LogCmd::Line(line)) {
        Ok(()) | Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {}
    }
}

pub fn flush_sync(timeout_ms: u64) {
    let tx = ensure_sender();
    let (ack_tx, ack_rx) = mpsc::sync_channel(1);
    if tx.try_send(LogCmd::Flush(ack_tx)).is_ok() {
        let _ = ack_rx.recv_timeout(Duration::from_millis(timeout_ms));
    }
}

#[inline]
pub fn info(msg: &str) {
    log_line("INFO", msg);
}

#[inline]
pub fn warn(msg: &str) {
    log_line("WARN", msg);
}

#[inline]
pub fn error(msg: &str) {
    log_line("ERROR", msg);
}

#[inline]
pub fn event(msg: &str) {
    log_line("EVENT", msg);
}

#[inline]
pub fn fatal(msg: &str) {
    log_line("FATAL", msg);
    flush_sync(150);
}

fn install_crash_hooks() {
    std::panic::set_hook(Box::new(|info| {
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "<non-string panic payload>".to_string()
        };
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown location>".to_string());
        let bt = Backtrace::force_capture();
        fatal(&format!("RUST PANIC at {loc}: {payload}\nBacktrace:\n{bt}"));
    }));

    unsafe {
        SetUnhandledExceptionFilter(Some(seh_exception_filter));
    }
}

unsafe extern "system" fn seh_exception_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    if !info.is_null() {
        let rec = (*info).ExceptionRecord;
        if !rec.is_null() {
            let r = &*rec;
            let bt = Backtrace::force_capture();
            fatal(&format!(
                "UNHANDLED WIN32 EXCEPTION: code=0x{:08X} flags=0x{:08X} addr=0x{:p}\nBacktrace:\n{bt}",
                r.ExceptionCode.0, r.ExceptionFlags, r.ExceptionAddress
            ));
        }
    } else {
        fatal("UNHANDLED WIN32 EXCEPTION (null EXCEPTION_POINTERS)");
    }
    EXCEPTION_CONTINUE_SEARCH
}
