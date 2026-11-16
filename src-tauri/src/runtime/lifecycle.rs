//! Fork: what the runtime supervisor keeps from one session, and how long it
//! waits before the next (ADR 0904).
//!
//! A cancelled session is dropped at its next await, so a stopped generation
//! never touches local audio again (ADR 0007). It therefore cannot release its
//! own speaker subscription. The session records the subscription here, and
//! the supervisor releases it once the session, and its local output, are
//! gone.
use super::{INITIAL_RECONNECT_DELAY, MAX_RECONNECT_DELAY, RuntimeError};
use crate::{config::AppConfiguration, host::SyncHost};
use speaker_volume_bridge_platform_audio::SystemAudioController;
use speaker_volume_bridge_sonos::{GenaClient, SonosDevice, Subscription};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::time::Instant;
use url::Url;

/// A SUBSCRIBE request the trace owns, so that a session cancelled while it
/// waits for the reply leaves the request here to finish and release.
type PendingSubscribe = Pin<Box<dyn Future<Output = Option<Subscription>> + Send>>;

/// How long a released subscription's UNSUBSCRIBE may take before it is abandoned.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(1);
/// A session whose event loop ran at least this long starts the delays over.
const STABLE_SESSION: Duration = MAX_RECONNECT_DELAY;
/// For the first minute of a generation, retries come this often instead of
/// backing off. At a computer start the network is not ready yet, and the
/// doubling delay would otherwise overshoot it by up to 16 s.
const FAST_RETRY: Duration = Duration::from_secs(2);
const FAST_WINDOW: Duration = Duration::from_secs(60);

/// What one session attempt leaves for the supervisor.
#[derive(Default)]
pub(super) struct SessionTrace {
    endpoint: Option<(GenaClient, SonosDevice)>,
    pending: Option<PendingSubscribe>,
    subscription: Option<Subscription>,
    established_at: Option<Instant>,
}

impl SessionTrace {
    /// Sends SUBSCRIBE. The speaker creates the subscription before it
    /// replies, so the request is kept here until the reply is read.
    pub(super) async fn subscribe(
        &mut self,
        gena: &GenaClient,
        device: &SonosDevice,
        callback: &Url,
        requested: Duration,
    ) -> Option<Subscription> {
        self.endpoint = Some((gena.clone(), device.clone()));
        let (gena, device, callback) = (gena.clone(), device.clone(), callback.clone());
        let request = self.pending.insert(Box::pin(async move {
            gena.subscribe(&device, &callback, requested).await.ok()
        }));
        let subscription = request.await;
        self.pending = None;
        self.subscription.clone_from(&subscription);
        subscription
    }

    /// At the top of every event loop pass. The first pass marks the session
    /// as established; later ones follow renewals, losses and new subscriptions.
    pub(super) fn in_loop(&mut self, subscription: Option<&Subscription>) {
        self.established_at.get_or_insert_with(Instant::now);
        if self.subscription.as_ref() != subscription {
            self.subscription = subscription.cloned();
        }
    }

    /// How long the session ran its event loop, if it got that far.
    pub(super) fn uptime(&self) -> Option<Duration> {
        self.established_at.map(|at| at.elapsed())
    }

    /// Sends UNSUBSCRIBE for a subscription the session still held, first
    /// reading the reply to a SUBSCRIBE the session was waiting for. Only the
    /// network is touched, for at most `RELEASE_TIMEOUT` in all; the speaker
    /// drops an unreleased subscription by itself when it expires.
    pub(super) async fn release(&mut self) {
        let Some((gena, device)) = self.endpoint.take() else {
            return;
        };
        let pending = self.pending.take();
        let held = self.subscription.take();
        let release = async {
            let subscription = match pending {
                Some(request) => request.await,
                None => held,
            }?;
            Some(gena.unsubscribe(&device, &subscription).await.is_ok())
        };
        match tokio::time::timeout(RELEASE_TIMEOUT, release).await {
            Ok(None) => {}
            Ok(Some(true)) => tracing::info!("released the speaker event subscription"),
            Ok(Some(false)) | Err(_) => {
                tracing::debug!("could not release the speaker event subscription");
            }
        }
    }
}

/// The wait before each reconnect attempt of one generation.
pub(super) struct Backoff {
    next: Duration,
    fast_until: Instant,
}

impl Backoff {
    pub(super) fn new() -> Self {
        Self {
            next: INITIAL_RECONNECT_DELAY,
            fast_until: Instant::now() + FAST_WINDOW,
        }
    }

    /// The wait after a session that ran its event loop for `uptime`.
    pub(super) fn after(&mut self, uptime: Option<Duration>) -> Duration {
        if uptime.is_some_and(|uptime| uptime >= STABLE_SESSION) {
            self.next = INITIAL_RECONNECT_DELAY;
        }
        if Instant::now() < self.fast_until {
            return FAST_RETRY;
        }
        let delay = self.next;
        self.next = (delay * 2).min(MAX_RECONNECT_DELAY);
        delay
    }
}

/// The session's local output: the platform's, or a test host's stand-in.
pub(super) fn attach_audio<H: SyncHost>(
    app: &H,
    configuration: &AppConfiguration,
) -> Result<Arc<dyn SystemAudioController>, RuntimeError> {
    #[cfg(test)]
    if let Some(attached) = app.local_audio_override(configuration) {
        return attached.map_err(RuntimeError::Local);
    }
    #[cfg(not(test))]
    let _ = app;
    super::create_audio(configuration)
}

#[cfg(test)]
mod tests;
