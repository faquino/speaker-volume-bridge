//! Fork (ADR 0908): the coordinator, driven as the runtime drives it, against
//! a speaker that behaves like the measured Sonos Ray and an output that
//! behaves like Windows 11, which mutes itself when its level reaches 0.

use async_trait::async_trait;
use speaker_volume_bridge_domain::{
    LocalAudioState, LocalOrigin, MappingPoint, MuteState, NormalizedVolume, SonosVolume,
    VolumeMapping,
};
use speaker_volume_bridge_integration::{
    Coordinator, IntegrationError, LocalAudioPort, SonosPort, SynchronizationPolicy,
};
use speaker_volume_bridge_synchronization::Synchronizer;
use std::sync::{Arc, Mutex};

fn s(value: u8) -> SonosVolume {
    SonosVolume::new(value).unwrap()
}

fn local(volume: u8, muted: bool) -> LocalAudioState {
    LocalAudioState {
        volume: NormalizedVolume::new(volume).unwrap(),
        muted: MuteState(muted),
    }
}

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

#[derive(Default)]
struct Speaker {
    volume: u8,
    muted: bool,
    /// Every mute value written to the speaker, in order.
    mutes: Vec<bool>,
}

/// The speaker, with the touch controls measured on a Sonos Ray.
#[derive(Clone)]
struct Ray(Arc<Mutex<Speaker>>);

impl Ray {
    fn at(volume: u8, muted: bool) -> Self {
        Self(Arc::new(Mutex::new(Speaker {
            volume,
            muted,
            mutes: Vec::new(),
        })))
    }

    fn state(&self) -> (u8, bool) {
        let speaker = self.0.lock().unwrap();
        (speaker.volume, speaker.muted)
    }

    fn set(&self, volume: u8, muted: bool) {
        let mut speaker = self.0.lock().unwrap();
        speaker.volume = volume;
        speaker.muted = muted;
    }

    fn mutes(&self) -> Vec<bool> {
        self.0.lock().unwrap().mutes.clone()
    }

    /// One touch of volume up: muted, the Ray unmutes and jumps to 15;
    /// otherwise it steps up by 2.
    fn tap_up(&self) -> (SonosVolume, MuteState) {
        let mut speaker = self.0.lock().unwrap();
        speaker.volume = if speaker.muted {
            15
        } else {
            (speaker.volume + 2).min(100)
        };
        speaker.muted = false;
        (s(speaker.volume), MuteState(false))
    }

    /// One touch of volume down: the Ray unmutes and steps down by 2.
    fn tap_down(&self) -> (SonosVolume, MuteState) {
        let mut speaker = self.0.lock().unwrap();
        speaker.volume = speaker.volume.saturating_sub(2);
        speaker.muted = false;
        (s(speaker.volume), MuteState(false))
    }
}

#[async_trait]
impl SonosPort for Ray {
    async fn current_state(&self) -> Result<(SonosVolume, MuteState), IntegrationError> {
        let (volume, muted) = self.state();
        Ok((s(volume), MuteState(muted)))
    }
    async fn set_volume(&self, volume: SonosVolume) -> Result<(), IntegrationError> {
        self.0.lock().unwrap().volume = volume.get();
        Ok(())
    }
    async fn set_mute(&self, muted: MuteState) -> Result<(), IntegrationError> {
        let mut speaker = self.0.lock().unwrap();
        speaker.muted = muted.0;
        speaker.mutes.push(muted.0);
        Ok(())
    }
}

#[derive(Default)]
struct Output {
    state: Option<LocalAudioState>,
    writes: usize,
}

/// The computer's output. Like the native adapters it can be read back, and
/// it writes only the properties that differ.
#[derive(Clone)]
struct Windows(Arc<Mutex<Output>>);

impl Windows {
    fn at(volume: u8, muted: bool) -> Self {
        Self(Arc::new(Mutex::new(Output {
            state: Some(local(volume, muted)),
            writes: 0,
        })))
    }

    fn state(&self) -> LocalAudioState {
        self.0.lock().unwrap().state.unwrap()
    }

    fn writes(&self) -> usize {
        self.0.lock().unwrap().writes
    }

    /// The user (or Windows itself) changes the output.
    fn set(&self, volume: u8, muted: bool) -> LocalAudioState {
        let state = local(volume, muted);
        self.0.lock().unwrap().state = Some(state);
        state
    }
}

#[async_trait]
impl LocalAudioPort for Windows {
    async fn apply(&self, state: LocalAudioState) -> Result<(), IntegrationError> {
        let mut output = self.0.lock().unwrap();
        let current = output.state.unwrap();
        output.writes += usize::from(current.volume != state.volume);
        output.writes += usize::from(current.muted != state.muted);
        output.state = Some(state);
        Ok(())
    }
    async fn observe(&self) -> Result<Option<LocalAudioState>, IntegrationError> {
        Ok(self.0.lock().unwrap().state)
    }
}

/// An output that cannot be read back.
#[derive(Clone, Default)]
struct Blind(Arc<Mutex<Vec<LocalAudioState>>>);

#[async_trait]
impl LocalAudioPort for Blind {
    async fn apply(&self, state: LocalAudioState) -> Result<(), IntegrationError> {
        self.0.lock().unwrap().push(state);
        Ok(())
    }
}

fn coordinator<A: LocalAudioPort>(
    ray: &Ray,
    output: A,
    synchronize_mute: bool,
    two_way: bool,
    mute_at_zero: bool,
) -> Coordinator<Ray, A> {
    Coordinator::new(
        Synchronizer::new(balanced(), s(60), synchronize_mute, two_way, mute_at_zero).unwrap(),
        ray.clone(),
        output,
        SynchronizationPolicy::default(),
    )
}

/// One computer change, as the runtime hands it over, and its dispatch.
async fn computer_change(
    coordinator: &mut Coordinator<Ray, Windows>,
    windows: &Windows,
    (volume, muted): (u8, bool),
    mute_changed: bool,
) {
    let state = windows.set(volume, muted);
    coordinator
        .on_local_event(state, LocalOrigin::User, mute_changed)
        .await
        .unwrap();
    coordinator.run_local_once().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn regression_windows_mute_at_zero_leaves_the_speaker_unmuted() {
    // The callback orders a key press to 0 can produce: (volume, muted, mute changed).
    let orders: [&[(u8, bool, bool)]; 3] = [
        &[(0, true, true)],
        &[(0, false, false), (0, true, true)],
        // Windows reports its mute one step before the level reaches 0.
        &[(2, true, true), (0, true, false)],
    ];
    for (order, events) in orders.into_iter().enumerate() {
        let ray = Ray::at(5, false);
        let windows = Windows::at(20, false);
        let mut coordinator = coordinator(&ray, windows.clone(), true, true, false);
        coordinator.reconcile_startup().await.unwrap();
        assert_eq!(windows.writes(), 0);
        for &(volume, muted, mute_changed) in events {
            computer_change(&mut coordinator, &windows, (volume, muted), mute_changed).await;
        }
        coordinator.finish_local_adjustment().await.unwrap();

        assert_eq!(ray.state(), (0, false), "order {order}");
        if order < 2 {
            assert!(
                !ray.mutes().contains(&true),
                "order {order}: {:?}",
                ray.mutes()
            );
        }
        // The settle read leaves Windows' own mute alone.
        assert_eq!(windows.state(), local(0, true), "order {order}");
        assert_eq!(windows.writes(), 0, "order {order}");
        // So do a later event and a later poll of the same speaker state.
        assert!(
            coordinator
                .on_sonos_event(s(0), MuteState(false))
                .await
                .unwrap()
        );
        assert!(coordinator.poll_once().await.unwrap());
        assert_eq!(windows.state(), local(0, true), "order {order}");
        assert_eq!(windows.writes(), 0, "order {order}");
        let confirmed = coordinator.confirmed_state().unwrap();
        assert_eq!(
            (confirmed.volume, confirmed.muted),
            (s(0), MuteState(false))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn regression_ray_tap_up_after_windows_reaches_zero_steps_to_two() {
    let ray = Ray::at(5, false);
    let windows = Windows::at(20, false);
    let mut coordinator = coordinator(&ray, windows.clone(), true, true, false);
    coordinator.reconcile_startup().await.unwrap();
    computer_change(&mut coordinator, &windows, (0, true), true).await;
    coordinator.finish_local_adjustment().await.unwrap();

    let (volume, muted) = ray.tap_up();
    coordinator.on_sonos_event(volume, muted).await.unwrap();
    assert_eq!(ray.state(), (2, false));
    assert_eq!(windows.state(), local(8, false));
}

#[tokio::test(start_paused = true)]
async fn speaker_mute_at_zero_never_reaches_windows() {
    // (synchronize mute, mute speaker at zero volume)
    let settings = [(true, false), (false, false), (true, true)];
    // (Windows, speaker) at the start.
    let starts = [
        ((0, true), (0, false)),
        ((0, false), (0, true)),
        ((1, true), (0, false)),
    ];
    for (synchronize_mute, mute_at_zero) in settings {
        for ((volume, muted), (speaker, speaker_muted)) in starts {
            let case = format!(
                "synchronize mute {synchronize_mute}, mute at zero {mute_at_zero}, \
                 windows ({volume}, {muted}), speaker ({speaker}, {speaker_muted})"
            );
            let ray = Ray::at(speaker, speaker_muted);
            let windows = Windows::at(volume, muted);
            let mut coordinator =
                coordinator(&ray, windows.clone(), synchronize_mute, true, mute_at_zero);
            // Startup, and every restart such as a settings save, starts here.
            coordinator.reconcile_startup().await.unwrap();
            assert_eq!(windows.state(), local(volume, muted), "{case}");
            // The measured sequence: the Sonos app mutes the speaker at 0, then a
            // touch of volume down unmutes it. One of the two events always carries
            // a mute that differs from Windows'.
            for step in 0..2 {
                let (changed, changed_muted) = if step == 0 {
                    ray.set(0, true);
                    (s(0), MuteState(true))
                } else {
                    ray.tap_down()
                };
                assert!(
                    coordinator
                        .on_sonos_event(changed, changed_muted)
                        .await
                        .unwrap(),
                    "{case}, event {step} was not taken"
                );
                assert_eq!(
                    windows.state(),
                    local(volume, muted),
                    "{case}, event {step}"
                );
                assert_eq!(windows.writes(), 0, "{case}, event {step}");
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn mute_above_speaker_zero_still_travels_both_ways() {
    let ray = Ray::at(12, false);
    let windows = Windows::at(40, false);
    let mut coordinator = coordinator(&ray, windows.clone(), true, true, false);
    coordinator.reconcile_startup().await.unwrap();

    // The mute key at 40%.
    computer_change(&mut coordinator, &windows, (40, true), true).await;
    assert_eq!(ray.state(), (12, true));
    coordinator.finish_local_adjustment().await.unwrap();
    assert_eq!(windows.state(), local(40, true));
    // The Sonos app unmutes, then mutes again.
    ray.set(12, false);
    coordinator
        .on_sonos_event(s(12), MuteState(false))
        .await
        .unwrap();
    assert_eq!(windows.state(), local(40, false));
    ray.set(12, true);
    coordinator
        .on_sonos_event(s(12), MuteState(true))
        .await
        .unwrap();
    assert_eq!(windows.state(), local(40, true));
}

#[tokio::test(start_paused = true)]
async fn a_muted_computer_dragged_through_zero() {
    let ray = Ray::at(12, true);
    let windows = Windows::at(40, true);
    let mut coordinator = coordinator(&ray, windows.clone(), true, true, false);
    coordinator.reconcile_startup().await.unwrap();

    // A slider moves while the output stays muted: volume-only changes.
    computer_change(&mut coordinator, &windows, (20, true), false).await;
    assert_eq!(ray.state(), (5, true));
    computer_change(&mut coordinator, &windows, (0, true), false).await;
    assert_eq!(ray.state(), (0, false));
    coordinator.finish_local_adjustment().await.unwrap();
    assert_eq!(windows.state(), local(0, true));
    computer_change(&mut coordinator, &windows, (30, true), false).await;
    assert_eq!(ray.state(), (9, true));
}

#[tokio::test(start_paused = true)]
async fn mute_speaker_at_zero_volume_still_mutes_at_zero_and_keeps_the_firmware_jump() {
    for synchronize_mute in [true, false] {
        let ray = Ray::at(5, false);
        let windows = Windows::at(20, false);
        let mut coordinator = coordinator(&ray, windows.clone(), synchronize_mute, true, true);
        coordinator.reconcile_startup().await.unwrap();

        computer_change(&mut coordinator, &windows, (0, true), true).await;
        assert_eq!(
            ray.state(),
            (0, true),
            "synchronize mute {synchronize_mute}"
        );
        // The Windows mute key at 0 unmutes the computer; the option keeps the
        // speaker muted, and the settle read leaves the computer unmuted.
        computer_change(&mut coordinator, &windows, (0, false), true).await;
        assert_eq!(
            ray.state(),
            (0, true),
            "synchronize mute {synchronize_mute}"
        );
        coordinator.finish_local_adjustment().await.unwrap();
        assert_eq!(
            windows.state(),
            local(0, false),
            "synchronize mute {synchronize_mute}"
        );
        // Muted at 0 by choice, the Ray still jumps on a touch of volume up.
        let (volume, muted) = ray.tap_up();
        coordinator.on_sonos_event(volume, muted).await.unwrap();
        assert_eq!(
            windows.state(),
            local(45, false),
            "synchronize mute {synchronize_mute}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn one_way_sends_an_unmuted_zero_and_ignores_the_speaker() {
    let ray = Ray::at(5, false);
    let windows = Windows::at(0, true);
    let mut coordinator = coordinator(&ray, windows.clone(), true, false, false);
    // The one-way start: read the speaker, then push the computer's state.
    coordinator.reconcile_startup().await.unwrap();
    coordinator
        .on_local_event(windows.state(), LocalOrigin::User, true)
        .await
        .unwrap();
    assert_eq!(ray.state(), (0, false));
    assert!(!ray.mutes().contains(&true), "{:?}", ray.mutes());
    coordinator.finish_local_adjustment().await.unwrap();

    let (volume, muted) = ray.tap_up();
    assert!(coordinator.on_sonos_event(volume, muted).await.unwrap());
    assert_eq!(windows.state(), local(0, true));
    // A new output at the same state is pushed again.
    coordinator
        .reconcile_output_change(local(0, true))
        .await
        .unwrap();
    assert_eq!(ray.state(), (0, false));
    assert!(!ray.mutes().contains(&true), "{:?}", ray.mutes());
}

#[tokio::test(start_paused = true)]
async fn an_unobservable_output_takes_the_speakers_mute_at_zero() {
    let ray = Ray::at(0, true);
    let output = Blind::default();
    let mut coordinator = coordinator(&ray, output.clone(), true, true, false);
    coordinator.reconcile_startup().await.unwrap();
    assert_eq!(*output.0.lock().unwrap(), [local(0, true)]);
    ray.set(0, false);
    coordinator
        .on_sonos_event(s(0), MuteState(false))
        .await
        .unwrap();
    assert_eq!(*output.0.lock().unwrap(), [local(0, true), local(0, false)]);
}
