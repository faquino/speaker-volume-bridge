use crate::config::LogLevel;
use std::{fs, path::Path};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{filter::LevelFilter, fmt, prelude::*};

const LOG_FILE_PREFIX: &str = "speaker-volume-bridge.log";

pub fn initialize(log_directory: &Path, level: LogLevel) -> Result<WorkerGuard, std::io::Error> {
    fs::create_dir_all(log_directory)?;
    // The builder reports an unopenable log file instead of panicking.
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .build(log_directory)
        .map_err(std::io::Error::other)?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = match level {
        LogLevel::Error => LevelFilter::ERROR,
        LogLevel::Warn => LevelFilter::WARN,
        LogLevel::Info => LevelFilter::INFO,
        LogLevel::Debug => LevelFilter::DEBUG,
        LogLevel::Trace => LevelFilter::TRACE,
    };
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_ansi(false).with_writer(writer))
        .try_init()
        .map_err(std::io::Error::other)?;
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unopenable_log_file_is_an_error_not_a_panic() {
        let directory = tempfile::tempdir().unwrap();
        // The appender names today's file by UTC date; a folder in its place
        // cannot be opened for appending.
        let today = jiff::Timestamp::now().strftime("%Y-%m-%d").to_string();
        fs::create_dir(directory.path().join(format!("{LOG_FILE_PREFIX}.{today}"))).unwrap();

        assert!(initialize(directory.path(), LogLevel::Info).is_err());
    }
}
