//! Fork (ADR 0908): a speaker at volume 0 is silent, so its mute is not
//! exchanged there in either direction.
//!
//! Windows 11 mutes its output by itself when the level reaches 0. Forwarded,
//! that mute left a Sonos Ray muted at 0, where one touch of volume up jumps to
//! 15. These tests pin the rule at the synchronizer's public surface.

use speaker_volume_bridge_domain::{
    LocalAudioState, LocalOrigin, MappingPoint, MuteState, NormalizedVolume, SonosVolume,
    VolumeMapping,
};
use speaker_volume_bridge_synchronization::{
    Effect, SonosObservationSource, SyncEvent, Synchronizer,
};

fn s(value: u8) -> SonosVolume {
    SonosVolume::new(value).unwrap()
}

fn local(volume: u8, muted: bool) -> LocalAudioState {
    LocalAudioState {
        volume: NormalizedVolume::new(volume).unwrap(),
        muted: MuteState(muted),
    }
}

/// The shipped Balanced curve: local 0 and 1 map to speaker 0, local 2 to 1.
fn balanced() -> VolumeMapping {
    VolumeMapping::Piecewise {
        points: [(0, 0), (20, 5), (40, 12), (60, 23), (80, 40), (100, 55)]
            .into_iter()
            .map(|(local, sonos)| MappingPoint {
                local: NormalizedVolume::new(local).unwrap(),
                sonos: s(sonos),
            })
            .collect(),
    }
}

fn machine(
    mapping: VolumeMapping,
    cap: u8,
    synchronize_mute: bool,
    two_way: bool,
    mute_at_zero: bool,
) -> Synchronizer {
    Synchronizer::new(mapping, s(cap), synchronize_mute, two_way, mute_at_zero).unwrap()
}

fn local_change(machine: &mut Synchronizer, state: LocalAudioState) -> Vec<Effect> {
    machine
        .handle(SyncEvent::LocalChanged {
            state,
            origin: LocalOrigin::User,
            at_ms: 1,
        })
        .unwrap()
}

fn mute_request(effects: &[Effect]) -> Option<bool> {
    effects.iter().find_map(|effect| match effect {
        Effect::RequestSonosMute(muted) => Some(muted.0),
        _ => None,
    })
}

#[test]
fn local_mute_reaches_the_speaker_only_above_speaker_zero() {
    let rows = [
        // Windows' own mute at 0, and at 1%, which also maps to speaker 0.
        ((0, true), (0, false)),
        ((1, true), (0, false)),
        // From speaker volume 1 up the computer's mute is forwarded as before.
        ((2, true), (1, true)),
        ((40, true), (12, true)),
        ((0, false), (0, false)),
        ((40, false), (12, false)),
    ];
    for ((volume, muted), (speaker, speaker_muted)) in rows {
        let mut machine = machine(balanced(), 60, true, true, false);
        assert_eq!(
            local_change(&mut machine, local(volume, muted)),
            vec![
                Effect::RequestSonosVolume(s(speaker)),
                Effect::RequestSonosMute(MuteState(speaker_muted)),
            ],
            "computer ({volume}, muted {muted})"
        );
    }
    // A highest speaker volume of 0 keeps every level at speaker 0.
    let mut capped = machine(VolumeMapping::Linear, 0, true, true, false);
    assert_eq!(
        local_change(&mut capped, local(40, true)),
        vec![
            Effect::RequestSonosVolume(s(0)),
            Effect::RequestSonosMute(MuteState(false)),
        ]
    );
}

#[test]
fn mute_speaker_at_zero_volume_still_means_computer_zero() {
    let rows = [
        ((0, false), true),
        ((0, true), true),
        // Computer 1% maps to speaker 0 but is not zero volume.
        ((1, false), false),
        ((1, true), false),
        ((40, true), true),
        ((40, false), false),
    ];
    for synchronize_mute in [true, false] {
        for ((volume, muted), expected) in rows {
            let mut machine = machine(balanced(), 60, synchronize_mute, true, true);
            assert_eq!(
                mute_request(&local_change(&mut machine, local(volume, muted))),
                Some(expected),
                "synchronize mute {synchronize_mute}, computer ({volume}, muted {muted})"
            );
        }
    }
    // With both mute settings off no mute request is sent at all.
    for ((volume, muted), _) in rows {
        let mut machine = machine(balanced(), 60, false, true, false);
        assert_eq!(
            mute_request(&local_change(&mut machine, local(volume, muted))),
            None
        );
    }
}

#[test]
fn confirmed_speaker_zero_keeps_the_observed_computer_mute() {
    // (speaker volume, speaker muted), observed computer, expected local state.
    type State = (u8, bool);
    let rows: [(State, Option<State>, State); 9] = [
        ((0, false), Some((0, true)), (0, true)),
        ((0, true), Some((0, false)), (0, false)),
        ((0, false), Some((1, true)), (1, true)),
        ((0, true), Some((40, false)), (0, false)),
        // Above speaker 0 the speaker's mute is applied as before.
        ((1, true), Some((2, false)), (2, true)),
        ((2, false), Some((0, true)), (8, false)),
        ((12, true), Some((40, false)), (40, true)),
        // An output that cannot be read takes the speaker's mute.
        ((0, true), None, (0, true)),
        ((0, false), None, (0, false)),
    ];
    let sources = [
        SonosObservationSource::Event,
        SonosObservationSource::ExplicitRead,
        SonosObservationSource::Poll,
    ];
    for synchronize_mute in [true, false] {
        for mute_at_zero in [false, true] {
            for source in sources {
                for ((volume, muted), observed, (expected, expected_muted)) in rows {
                    let confirmation = SyncEvent::SonosConfirmed {
                        volume: s(volume),
                        muted: MuteState(muted),
                        source,
                        observed_local: observed.map(|(volume, muted)| local(volume, muted)),
                        at_ms: 1,
                    };
                    let mut two_way = machine(balanced(), 60, synchronize_mute, true, mute_at_zero);
                    assert_eq!(
                        two_way.handle(confirmation).unwrap(),
                        vec![Effect::ApplyLocal(local(expected, expected_muted))],
                        "speaker ({volume}, muted {muted}), observed {observed:?}, \
                         synchronize mute {synchronize_mute}, mute at zero {mute_at_zero}, {source:?}"
                    );
                    // The speaker's own state is still what was confirmed.
                    let confirmed = two_way.confirmed().unwrap();
                    assert_eq!(
                        (confirmed.volume, confirmed.muted),
                        (s(volume), MuteState(muted))
                    );
                    let mut one_way =
                        machine(balanced(), 60, synchronize_mute, false, mute_at_zero);
                    assert_eq!(one_way.handle(confirmation).unwrap(), vec![]);
                }
            }
        }
    }
}
