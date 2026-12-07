//! Adapter-agnostic synchronization state machine.

use speaker_volume_bridge_domain::{
    ConfirmedSonosState, LocalAudioState, LocalOrigin, MappingError, MuteState, NormalizedVolume,
    PendingIntent, SonosVolume, SuppressionDecision, SyncState, VolumeMapping,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SonosObservationSource {
    Event,
    ExplicitRead,
    Poll,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncEvent {
    LocalChanged {
        state: LocalAudioState,
        origin: LocalOrigin,
        at_ms: u64,
    },
    SonosConfirmed {
        volume: SonosVolume,
        muted: MuteState,
        source: SonosObservationSource,
        /// Local state read with this confirmation, when the output can be observed.
        observed_local: Option<LocalAudioState>,
        at_ms: u64,
    },
    ConnectionLost,
    ConnectionRestored,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    RequestSonosVolume(SonosVolume),
    RequestSonosMute(MuteState),
    ApplyLocal(LocalAudioState),
    SuppressedLocalCallback,
}

#[derive(Clone, Debug)]
pub struct Synchronizer {
    mapping: VolumeMapping,
    maximum: SonosVolume,
    synchronize_mute: bool,
    mute_at_zero_volume: bool,
    two_way_synchronization: bool,
    confirmed: Option<ConfirmedSonosState>,
    pending_volume: Option<PendingIntent>,
    pending_mute: Option<PendingIntent>,
    state: SyncState,
}

impl Synchronizer {
    pub fn new(
        mapping: VolumeMapping,
        maximum: SonosVolume,
        synchronize_mute: bool,
        two_way_synchronization: bool,
        mute_at_zero_volume: bool,
    ) -> Result<Self, MappingError> {
        mapping.validate()?;
        Ok(Self {
            mapping,
            maximum,
            synchronize_mute,
            mute_at_zero_volume,
            two_way_synchronization,
            confirmed: None,
            pending_volume: None,
            pending_mute: None,
            state: SyncState::Connecting,
        })
    }
    pub const fn two_way_synchronization(&self) -> bool {
        self.two_way_synchronization
    }
    pub const fn state(&self) -> SyncState {
        self.state
    }
    pub const fn confirmed(&self) -> Option<ConfirmedSonosState> {
        self.confirmed
    }
    pub const fn pending_volume(&self) -> Option<PendingIntent> {
        self.pending_volume
    }

    pub fn handle(&mut self, event: SyncEvent) -> Result<Vec<Effect>, MappingError> {
        match event {
            SyncEvent::ConnectionLost => {
                self.state = SyncState::Degraded;
                Ok(vec![])
            }
            SyncEvent::ConnectionRestored => {
                self.state = SyncState::Connecting;
                Ok(vec![])
            }
            SyncEvent::LocalChanged {
                state: _,
                origin: LocalOrigin::Application,
                ..
            } => Ok(vec![Effect::SuppressedLocalCallback]),
            SyncEvent::LocalChanged {
                state,
                origin,
                at_ms,
            } => self.handle_local(state, origin, at_ms),
            SyncEvent::SonosConfirmed {
                volume,
                muted,
                observed_local,
                at_ms,
                ..
            } => self.handle_confirmed(volume, muted, observed_local, at_ms),
        }
    }

    fn handle_local(
        &mut self,
        local: LocalAudioState,
        _origin: LocalOrigin,
        at_ms: u64,
    ) -> Result<Vec<Effect>, MappingError> {
        let desired = self.mapping.to_sonos(local.volume, self.maximum)?;
        self.pending_volume = Some(PendingIntent::SetVolume {
            desired,
            created_at_ms: at_ms,
        });
        self.state = SyncState::WaitingForSonosConfirmation;
        let mut effects = vec![Effect::RequestSonosVolume(desired)];
        if self.synchronize_mute || self.mute_at_zero_volume {
            // Fork (ADR 0908): speaker volume 0 is already silent, so the
            // computer's own mute is not sent there.
            let muted = MuteState(
                (local.muted.0 && desired.get() > 0)
                    || (self.mute_at_zero_volume && local.volume.get() == 0),
            );
            self.pending_mute = Some(PendingIntent::SetMute {
                desired: muted,
                created_at_ms: at_ms,
            });
            effects.push(Effect::RequestSonosMute(muted));
        }
        Ok(effects)
    }

    fn handle_confirmed(
        &mut self,
        volume: SonosVolume,
        muted: MuteState,
        observed_local: Option<LocalAudioState>,
        at_ms: u64,
    ) -> Result<Vec<Effect>, MappingError> {
        let revision = self.confirmed.map_or(1, |last| last.revision + 1);
        self.confirmed = Some(ConfirmedSonosState {
            volume,
            muted,
            revision,
            observed_at_ms: at_ms,
        });
        self.pending_volume = None;
        self.pending_mute = None;
        self.state = SyncState::Synchronized;
        if self.two_way_synchronization {
            Ok(vec![Effect::ApplyLocal(LocalAudioState {
                volume: self.local_volume_for(volume, observed_local.map(|state| state.volume))?,
                // Fork (ADR 0908): a speaker at volume 0 is silent either way,
                // so the computer keeps its own mute there.
                muted: match observed_local {
                    Some(observed) if volume.get() == 0 => observed.muted,
                    _ => muted,
                },
            })])
        } else {
            Ok(vec![])
        }
    }

    /// Several local volumes can share one speaker volume. Keep an observed local
    /// volume that already maps to the confirmed one, so the reverse mapping cannot
    /// snap a local step back. The cap is ignored here, so cap corrections still apply.
    fn local_volume_for(
        &self,
        confirmed: SonosVolume,
        observed_local: Option<NormalizedVolume>,
    ) -> Result<NormalizedVolume, MappingError> {
        if let Some(observed) = observed_local
            && self.mapping.to_sonos(observed, SonosVolume::MAX)? == confirmed
        {
            return Ok(observed);
        }
        self.mapping.to_local(confirmed)
    }

    pub fn classify_expected_local_callback(
        &self,
        expected: speaker_volume_bridge_domain::ExpectedLocalWrite,
        observed: LocalAudioState,
        now_ms: u64,
    ) -> SuppressionDecision {
        expected.classify(observed, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use speaker_volume_bridge_domain::NormalizedVolume;
    fn v(value: u8) -> NormalizedVolume {
        NormalizedVolume::new(value).unwrap()
    }
    fn s(value: u8) -> SonosVolume {
        SonosVolume::new(value).unwrap()
    }
    fn local(volume: u8) -> LocalAudioState {
        LocalAudioState {
            volume: v(volume),
            muted: MuteState(false),
        }
    }
    fn sync() -> Synchronizer {
        Synchronizer::new(VolumeMapping::Linear, s(55), true, true, false).unwrap()
    }
    #[test]
    fn echoes_never_write_back_across_modes_mappings_and_observation_sources() {
        use speaker_volume_bridge_domain::MappingPoint;
        for mapping in [
            VolumeMapping::Linear,
            VolumeMapping::CappedLinear { maximum: s(60) },
            VolumeMapping::Piecewise {
                points: vec![
                    MappingPoint {
                        local: v(0),
                        sonos: s(0),
                    },
                    MappingPoint {
                        local: v(50),
                        sonos: s(20),
                    },
                    MappingPoint {
                        local: v(100),
                        sonos: s(80),
                    },
                ],
            },
        ] {
            for two_way in [false, true] {
                for sync_mute in [false, true] {
                    for mute_zero in [false, true] {
                        let mut machine = Synchronizer::new(
                            mapping.clone(),
                            s(55),
                            sync_mute,
                            two_way,
                            mute_zero,
                        )
                        .unwrap();
                        for source in [
                            SonosObservationSource::ExplicitRead,
                            SonosObservationSource::Event,
                            SonosObservationSource::Poll,
                        ] {
                            let effects = machine
                                .handle(SyncEvent::SonosConfirmed {
                                    volume: s(24),
                                    muted: MuteState(true),
                                    source,
                                    observed_local: None,
                                    at_ms: 1,
                                })
                                .unwrap();
                            assert_eq!(effects.len(), usize::from(two_way));
                            for echo in [local(0), local(24), local(55)] {
                                for _ in 0..3 {
                                    assert_eq!(
                                        machine
                                            .handle(SyncEvent::LocalChanged {
                                                state: echo,
                                                origin: LocalOrigin::Application,
                                                at_ms: 2,
                                            })
                                            .unwrap(),
                                        vec![Effect::SuppressedLocalCallback]
                                    );
                                }
                            }
                            for origin in [LocalOrigin::User, LocalOrigin::Unknown] {
                                assert!(
                                    machine
                                        .handle(SyncEvent::LocalChanged {
                                            state: local(30),
                                            origin,
                                            at_ms: 3,
                                        })
                                        .unwrap()
                                        .iter()
                                        .any(|effect| matches!(
                                            effect,
                                            Effect::RequestSonosVolume(_)
                                        ))
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn startup_confirmation_only_applies_sonos_state() {
        let mut machine = sync();
        let effects = machine
            .handle(SyncEvent::SonosConfirmed {
                volume: s(24),
                muted: MuteState(false),
                source: SonosObservationSource::ExplicitRead,
                observed_local: None,
                at_ms: 1,
            })
            .unwrap();
        assert_eq!(effects, vec![Effect::ApplyLocal(local(24))]);
        assert_eq!(machine.state(), SyncState::Synchronized);
    }
    #[test]
    fn confirmation_keeps_an_observed_local_volume_that_already_maps_to_it() {
        // Local 18 to 21 all map to speaker 5, which maps back to local 20.
        let mut machine = Synchronizer::new(
            VolumeMapping::Piecewise {
                points: [(0, 0), (20, 5), (40, 12), (100, 55)]
                    .into_iter()
                    .map(
                        |(local, sonos)| speaker_volume_bridge_domain::MappingPoint {
                            local: v(local),
                            sonos: s(sonos),
                        },
                    )
                    .collect(),
            },
            s(55),
            true,
            true,
            false,
        )
        .unwrap();
        let mut confirm = |volume, muted, observed_local: Option<u8>| {
            machine
                .handle(SyncEvent::SonosConfirmed {
                    volume: s(volume),
                    muted: MuteState(muted),
                    source: SonosObservationSource::ExplicitRead,
                    observed_local: observed_local.map(local),
                    at_ms: 1,
                })
                .unwrap()
        };
        let apply = |volume, muted| {
            vec![Effect::ApplyLocal(LocalAudioState {
                volume: v(volume),
                muted: MuteState(muted),
            })]
        };
        assert_eq!(confirm(5, false, Some(18)), apply(18, false));
        // Mute still follows the speaker while the local volume is kept.
        assert_eq!(confirm(5, true, Some(21)), apply(21, true));
        // A different speaker volume, or no observation, maps back as before.
        assert_eq!(confirm(5, false, Some(24)), apply(20, false));
        assert_eq!(confirm(5, false, None), apply(20, false));
    }
    #[test]
    fn cap_correction_still_applies_to_an_observed_local_volume() {
        let mut machine =
            Synchronizer::new(VolumeMapping::Linear, s(55), true, true, false).unwrap();
        let effects = machine
            .handle(SyncEvent::SonosConfirmed {
                volume: s(55),
                muted: MuteState(false),
                source: SonosObservationSource::ExplicitRead,
                observed_local: Some(local(80)),
                at_ms: 1,
            })
            .unwrap();
        assert_eq!(effects, vec![Effect::ApplyLocal(local(55))]);
    }
    #[test]
    fn local_user_write_is_pending_and_capped() {
        let mut machine = sync();
        let effects = machine
            .handle(SyncEvent::LocalChanged {
                state: local(80),
                origin: LocalOrigin::User,
                at_ms: 10,
            })
            .unwrap();
        assert_eq!(
            effects,
            vec![
                Effect::RequestSonosVolume(s(55)),
                Effect::RequestSonosMute(MuteState(false))
            ]
        );
        assert_eq!(
            machine.pending_volume(),
            Some(PendingIntent::SetVolume {
                desired: s(55),
                created_at_ms: 10
            })
        );
    }
    #[test]
    fn latest_local_intent_replaces_older_one() {
        let mut machine = sync();
        machine
            .handle(SyncEvent::LocalChanged {
                state: local(10),
                origin: LocalOrigin::User,
                at_ms: 1,
            })
            .unwrap();
        machine
            .handle(SyncEvent::LocalChanged {
                state: local(20),
                origin: LocalOrigin::User,
                at_ms: 2,
            })
            .unwrap();
        assert_eq!(
            machine.pending_volume(),
            Some(PendingIntent::SetVolume {
                desired: s(20),
                created_at_ms: 2
            })
        );
    }
    #[test]
    fn external_sonos_confirmation_wins() {
        let mut machine = sync();
        machine
            .handle(SyncEvent::LocalChanged {
                state: local(30),
                origin: LocalOrigin::User,
                at_ms: 1,
            })
            .unwrap();
        let effects = machine
            .handle(SyncEvent::SonosConfirmed {
                volume: s(35),
                muted: MuteState(false),
                source: SonosObservationSource::Event,
                observed_local: None,
                at_ms: 2,
            })
            .unwrap();
        assert_eq!(effects, vec![Effect::ApplyLocal(local(35))]);
        assert_eq!(machine.pending_volume(), None);
    }
    #[test]
    fn application_callback_never_writes_sonos() {
        let mut machine = sync();
        let effects = machine
            .handle(SyncEvent::LocalChanged {
                state: local(30),
                origin: LocalOrigin::Application,
                at_ms: 1,
            })
            .unwrap();
        assert_eq!(effects, vec![Effect::SuppressedLocalCallback]);
    }
    #[test]
    fn one_way_mode_observes_sonos_without_applying_it_locally() {
        let mut machine =
            Synchronizer::new(VolumeMapping::Linear, s(55), true, false, false).unwrap();
        let effects = machine
            .handle(SyncEvent::SonosConfirmed {
                volume: s(35),
                muted: MuteState(false),
                source: SonosObservationSource::Event,
                observed_local: None,
                at_ms: 2,
            })
            .unwrap();
        assert_eq!(effects, []);
        assert_eq!(machine.confirmed().unwrap().volume, s(35));
        assert_eq!(machine.state(), SyncState::Synchronized);
    }
}
