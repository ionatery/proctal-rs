//! `tracing` to a daily-rotating file (7 files kept). Never log transcript, prompt or
//! answer text (use `proctal_core::Redacted` if a value must be mentioned).

use tauri::{AppHandle, Manager};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::EnvFilter;

/// Keeps the non-blocking log writer flushing for the life of the app.
pub struct LogGuard {
    _writer: Option<WorkerGuard>,
}

pub fn init(app: &AppHandle) -> LogGuard {
    let dir = app
        .path()
        .app_log_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("proctal-logs"));
    let appender = Builder::new()
        .rotation(Rotation::DAILY)
        .max_log_files(7)
        .filename_prefix("proctal")
        .filename_suffix("log")
        .build(&dir);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    match appender {
        Ok(appender) => {
            let (writer, guard) = tracing_appender::non_blocking(appender);
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(writer)
                .try_init();
            std::panic::set_hook(Box::new(|info| tracing::error!("panic: {info}")));
            tracing::info!(log_dir = %dir.display(), "proctal starting");
            LogGuard {
                _writer: Some(guard),
            }
        }
        Err(e) => {
            eprintln!("log file unavailable: {e}");
            let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
            LogGuard { _writer: None }
        }
    }
}
