use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A volume represented as an integer percentage in the inclusive range 0..=100.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct NormalizedVolume(u8);

/// Sonos RenderingControl volume, whose permitted range is 0..=100.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct SonosVolume(u8);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct MuteState(pub bool);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalOrigin {
    User,
    Application,
    Unknown,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum VolumeError {
    #[error("volume {value} is outside the inclusive range 0..=100")]
    OutOfRange { value: u8 },
}

// Fork: stored and received volumes go through `new`, so a value above 100 is
// refused when it is read. A derived `Deserialize` skipped the range check.
impl TryFrom<u8> for NormalizedVolume {
    type Error = VolumeError;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}
impl From<NormalizedVolume> for u8 {
    fn from(volume: NormalizedVolume) -> Self {
        volume.0
    }
}
impl TryFrom<u8> for SonosVolume {
    type Error = VolumeError;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}
impl From<SonosVolume> for u8 {
    fn from(volume: SonosVolume) -> Self {
        volume.0
    }
}

impl NormalizedVolume {
    pub const MIN: Self = Self(0);
    pub const MAX: Self = Self(100);

    pub const fn new(value: u8) -> Result<Self, VolumeError> {
        if value <= 100 {
            Ok(Self(value))
        } else {
            Err(VolumeError::OutOfRange { value })
        }
    }
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl SonosVolume {
    pub const MIN: Self = Self(0);
    pub const MAX: Self = Self(100);

    pub const fn new(value: u8) -> Result<Self, VolumeError> {
        if value <= 100 {
            Ok(Self(value))
        } else {
            Err(VolumeError::OutOfRange { value })
        }
    }
    pub const fn get(self) -> u8 {
        self.0
    }
    pub const fn capped_at(self, maximum: Self) -> Self {
        Self(if self.0 > maximum.0 {
            maximum.0
        } else {
            self.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::{IntoDeserializer, value::Error};

    // Fork: a stored volume used to skip the range check of `new`.
    #[test]
    fn regression_a_stored_volume_above_100_is_refused() {
        for value in [101_u8, 200, 255] {
            assert!(
                NormalizedVolume::deserialize(value.into_deserializer())
                    .is_err_and(|_: Error| true)
            );
            assert!(
                SonosVolume::deserialize(value.into_deserializer()).is_err_and(|_: Error| true)
            );
        }
        assert_eq!(
            NormalizedVolume::deserialize(100_u8.into_deserializer()),
            Ok::<_, Error>(NormalizedVolume::MAX)
        );
        assert_eq!(
            SonosVolume::deserialize(0_u8.into_deserializer()),
            Ok::<_, Error>(SonosVolume::MIN)
        );
    }
}
