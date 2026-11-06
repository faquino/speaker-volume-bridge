use crate::config::{AppConfiguration, ConfigError};
use std::{fs, io, path::Path};

#[derive(Debug, thiserror::Error)]
pub enum ServiceConfigError {
    #[error("No configuration at {0}. Import one with --import-config.")]
    Missing(String),
    #[error("The configuration at {path} is unreadable: {error}")]
    Unreadable { path: String, error: ConfigError },
    #[error("The configuration does not select a speaker.")]
    NoSpeaker,
    #[error(
        "The configuration follows the default output. Choose a fixed output in Settings, then import it again."
    )]
    NoFixedOutput,
}

/// Loads a configuration for machine-wide use. Unlike
/// `ConfigStore::load_or_default`, a missing or invalid file is an error and is
/// left in place: a service must not fall back to defaults unnoticed.
pub fn load(path: &Path) -> Result<AppConfiguration, ServiceConfigError> {
    let configuration = read(path)?;
    check(&configuration)?;
    Ok(configuration)
}

/// Reads and validates a configuration without the machine rules of `check`.
pub fn read(path: &Path) -> Result<AppConfiguration, ServiceConfigError> {
    let unreadable = |error: ConfigError| ServiceConfigError::Unreadable {
        path: path.display().to_string(),
        error,
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(ServiceConfigError::Missing(path.display().to_string()));
        }
        Err(error) => return Err(unreadable(error.into())),
    };
    let configuration: AppConfiguration =
        serde_json::from_slice(&bytes).map_err(|error| unreadable(error.into()))?;
    configuration.validate().map_err(unreadable)?;
    Ok(configuration)
}

/// The machine-wide rules on top of `AppConfiguration::validate`: a speaker and
/// a fixed output. In session 0 the default output is not the one a person
/// chose, and it moves when the USB output is unplugged (fork spike, G4/G7).
pub fn check(configuration: &AppConfiguration) -> Result<(), ServiceConfigError> {
    if !has_text(configuration.selected_sonos_id.as_deref()) {
        return Err(ServiceConfigError::NoSpeaker);
    }
    if configuration.follow_default_audio_device
        || !has_text(configuration.fixed_audio_device_id.as_deref())
    {
        return Err(ServiceConfigError::NoFixedOutput);
    }
    Ok(())
}

fn has_text(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.trim().is_empty())
}

/// Whether the fixed output is connected right now. Absence is not an error:
/// the runtime retries until the device returns.
pub fn fixed_output_present(configuration: &AppConfiguration) -> bool {
    let Some(id) = configuration.fixed_audio_device_id.as_deref() else {
        return false;
    };
    crate::runtime::available_audio_outputs()
        .is_ok_and(|outputs| outputs.iter().any(|output| output.id == id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::ConfigStore, machine_service::tests::service_configuration};

    #[test]
    fn the_service_needs_a_speaker_and_a_fixed_output() {
        check(&service_configuration()).unwrap();
        let cases = [
            (
                AppConfiguration {
                    selected_sonos_id: None,
                    ..service_configuration()
                },
                "speaker",
            ),
            (
                AppConfiguration {
                    selected_sonos_id: Some("  ".into()),
                    ..service_configuration()
                },
                "speaker",
            ),
            (
                AppConfiguration {
                    follow_default_audio_device: true,
                    ..service_configuration()
                },
                "output",
            ),
            (
                AppConfiguration {
                    fixed_audio_device_id: None,
                    ..service_configuration()
                },
                "output",
            ),
            (
                AppConfiguration {
                    fixed_audio_device_id: Some(String::new()),
                    ..service_configuration()
                },
                "output",
            ),
        ];
        for (configuration, missing) in cases {
            let error = check(&configuration).unwrap_err();
            let expected = match missing {
                "speaker" => matches!(error, ServiceConfigError::NoSpeaker),
                _ => matches!(error, ServiceConfigError::NoFixedOutput),
            };
            assert!(expected, "{missing}: {error:?}");
        }
    }

    #[test]
    fn a_missing_file_is_reported_not_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        assert!(matches!(load(&path), Err(ServiceConfigError::Missing(_))));
        assert!(!path.exists());
    }

    #[test]
    fn an_invalid_file_is_left_in_place() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        fs::write(&path, b"{ not json").unwrap();

        assert!(matches!(
            load(&path),
            Err(ServiceConfigError::Unreadable { .. })
        ));
        // load_or_default would have renamed it to config.json.corrupt.
        assert_eq!(fs::read(&path).unwrap(), b"{ not json");
        assert!(!path.with_extension("json.corrupt").exists());
    }

    #[test]
    fn a_saved_service_configuration_loads() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        ConfigStore::new(path.clone())
            .save(&service_configuration())
            .unwrap();
        assert_eq!(
            load(&path).unwrap().selected_sonos_id,
            service_configuration().selected_sonos_id
        );
    }
}
