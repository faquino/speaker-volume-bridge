use crate::config::LogLevel;
use std::{fs, path::Path};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::RollingFileAppender;
use tracing_subscriber::{filter::LevelFilter, fmt, prelude::*};

const LOG_FILE_PREFIX: &str = "speaker-volume-bridge.log";
/// Daily files kept, about two weeks; older ones are deleted at start and at each rotation.
const LOG_FILES_KEPT: usize = 14;

pub fn initialize(log_directory: &Path, level: LogLevel) -> Result<WorkerGuard, std::io::Error> {
    let appender = appender(log_directory)?;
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

fn appender(log_directory: &Path) -> Result<RollingFileAppender, std::io::Error> {
    fs::create_dir_all(log_directory)?;
    // The builder reports an unopenable log file instead of panicking.
    tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .max_log_files(LOG_FILES_KEPT)
        .build(log_directory)
        .map_err(std::io::Error::other)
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

    #[test]
    fn old_daily_logs_are_pruned_and_other_files_are_kept() {
        let directory = tempfile::tempdir().unwrap();
        for day in 1..=30 {
            fs::write(
                directory
                    .path()
                    .join(format!("{LOG_FILE_PREFIX}.2020-01-{day:02}")),
                "old",
            )
            .unwrap();
        }
        fs::write(directory.path().join("panic.log"), "kept").unwrap();

        drop(appender(directory.path()).unwrap());

        let logs = fs::read_dir(directory.path())
            .unwrap()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.starts_with(LOG_FILE_PREFIX))
            .count();
        assert!(
            (1..=LOG_FILES_KEPT).contains(&logs),
            "{logs} daily logs remain"
        );
        assert!(directory.path().join("panic.log").exists());
    }
}
