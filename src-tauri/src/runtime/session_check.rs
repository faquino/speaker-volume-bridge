//! Fork: checks, while a session runs, that it still reaches the selected
//! speaker, and that the speaker's events can still reach this computer
//! (ADR 0907).
//!
//! A session finds the speaker once, by its UDN, and then sends every request
//! to the address the speaker answered at. If the router later gives that
//! address to another speaker, the session's reads and writes would reach that
//! one. So the session's speaker port asks the address who it is before a
//! read or write when a minute has passed since the last check (5 s after one
//! that got no answer), or the computer was away (a clock moved on while the
//! session waited), and after a read whose volume or mute changed, before that
//! read is used. A new subscription in the same session is also preceded by a
//! check.
//!
//! The event listener is bound to this computer's address toward the speaker.
//! If that address is no longer this computer's, the speaker's events go
//! nowhere while the status still says synchronized. The session checks that
//! when nothing local is in progress, so a key press is never dropped.
//!
//! Either change ends the session. The supervisor then connects again: the
//! speaker is found by its UDN, its new address is saved (ADR 0905), and a new
//! listener binds to the current address. A check whose request fails proves
//! nothing about identity; reads and writes already end the session when the
//! speaker stops answering.
use super::RuntimeError;
use speaker_volume_bridge_domain::{MuteState, SonosVolume};
use speaker_volume_bridge_integration::IntegrationError;
use speaker_volume_bridge_sonos::{SonosClient, SonosError, SonosId};
use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use tokio::time::Instant;
use url::Url;

/// How often a running session checks the speaker's identity.
const INTERVAL: Duration = Duration::from_secs(60);
/// How soon a check whose request failed is tried again.
const RETRY: Duration = Duration::from_secs(5);
/// A changed read this soon after a check that got an answer is not checked
/// again.
const FRESH: Duration = Duration::from_secs(1);

/// The port error that ends a session whose address now belongs to another
/// speaker. It maps to "speaker unavailable", not to a generic error.
pub(super) const OTHER_SPEAKER: &str = "another speaker answers at the selected speaker's address";

/// What one identity check found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    /// The selected speaker answered.
    Same,
    /// Something else answered at the address: another speaker, or an answer
    /// that is no description of the selected speaker.
    Moved,
    /// Nothing answered: a timeout or a connection that failed.
    Inconclusive,
}

/// The selected speaker's identity at the session's address, shared by the
/// session's speaker port and its event loop.
pub(super) struct SpeakerIdentity {
    client: SonosClient,
    /// The description address the speaker answered at when the session began.
    location: Url,
    speaker: SonosId,
    state: Mutex<State>,
}

struct State {
    checked_at: Instant,
    checked_wall: SystemTime,
    wait: Duration,
    last_read: Option<(SonosVolume, MuteState)>,
}

impl SpeakerIdentity {
    /// For a session that has just found `speaker` at `location`: it counts as
    /// checked now.
    pub(super) fn new(client: SonosClient, location: Url, speaker: SonosId) -> Arc<Self> {
        Arc::new(Self {
            client,
            location,
            speaker,
            state: Mutex::new(State {
                checked_at: Instant::now(),
                checked_wall: SystemTime::now(),
                wait: interval(),
                last_read: None,
            }),
        })
    }

    /// When the next check is due on the monotonic clock.
    pub(super) fn next_at(&self) -> Instant {
        self.state
            .lock()
            .map_or_else(|_| Instant::now(), |state| state.checked_at + state.wait)
    }

    /// Before every read or write: checks when a check is due, so a session
    /// that runs again after the computer was away asks who answers before it
    /// reads or writes anything. GENA requests do not come through here.
    pub(super) async fn before_request(&self) -> Result<(), IntegrationError> {
        if self.due() && self.check().await == Outcome::Moved {
            return Err(IntegrationError::Sonos(OTHER_SPEAKER.to_owned()));
        }
        Ok(())
    }

    /// After every read: a volume or mute that changed since the last read is
    /// checked before it is used, so another speaker's volume never reaches
    /// this computer.
    pub(super) async fn after_read(
        &self,
        read: (SonosVolume, MuteState),
    ) -> Result<(), IntegrationError> {
        let (changed, fresh) = self.state.lock().map_or((true, false), |state| {
            (
                state.last_read.is_some_and(|last| last != read),
                state.checked_at.elapsed() < FRESH && state.wait > retry(),
            )
        });
        if changed && !fresh && self.check().await == Outcome::Moved {
            return Err(IntegrationError::Sonos(OTHER_SPEAKER.to_owned()));
        }
        if let Ok(mut state) = self.state.lock() {
            state.last_read = Some(read);
        }
        Ok(())
    }

    /// Asks the address who it is now, whether or not a check is due.
    pub(super) async fn check(&self) -> Outcome {
        let outcome = match self.client.retrieve_device(self.location.clone()).await {
            Ok(found) if found.device.id == self.speaker => Outcome::Same,
            Err(SonosError::Http(_) | SonosError::Network(_)) => Outcome::Inconclusive,
            // Another speaker, or an answer that is no speaker description.
            Ok(_) | Err(_) => Outcome::Moved,
        };
        match outcome {
            Outcome::Moved => tracing::warn!(
                "another device now answers at the selected speaker's address; finding the selected speaker again"
            ),
            Outcome::Inconclusive => {
                tracing::debug!("the selected speaker did not answer the identity check");
            }
            Outcome::Same => {}
        }
        if let Ok(mut state) = self.state.lock() {
            state.checked_at = Instant::now();
            state.checked_wall = SystemTime::now();
            state.wait = if outcome == Outcome::Inconclusive {
                retry().min(interval())
            } else {
                interval()
            };
        }
        outcome
    }

    fn due(&self) -> bool {
        #[cfg(test)]
        if tests::FORCED.with(|forced| forced.replace(false)) {
            return true;
        }
        self.state.lock().map_or(true, |state| {
            due_at(
                state.checked_at,
                state.checked_wall,
                state.wait,
                Instant::now(),
                SystemTime::now(),
            )
        })
    }
}

/// The address the session's event listener is bound to.
pub(super) struct CallbackRoute {
    peer: SocketAddr,
    callback_ip: IpAddr,
}

impl CallbackRoute {
    pub(super) fn new(peer: SocketAddr, callback_ip: IpAddr) -> Self {
        Self { peer, callback_ip }
    }

    /// Ends the session when the listener's address is no longer this
    /// computer's. Only `idle` sessions are ended: a key press in progress is
    /// sent first, and the next check comes soon enough. A new subscription
    /// waits for the same, so `may_subscribe` is only called when idle.
    ///
    /// A different route alone is no reason: with two network connections
    /// Windows can prefer the other one, while the listener's address still
    /// receives the speaker's events.
    pub(super) async fn ensure(&self, idle: bool) -> Result<(), RuntimeError> {
        if !idle {
            return Ok(());
        }
        match route_ip(self.peer).await {
            Some(ip) if ip != self.callback_ip && !is_this_computer(self.callback_ip) => {
                tracing::info!(
                    "this computer's address toward the speaker changed; reconnecting so the speaker's events reach the new one"
                );
                Err(RuntimeError::SonosUnavailable)
            }
            // The same route, or none at all: reads and writes already end a
            // session that cannot reach the speaker.
            _ => Ok(()),
        }
    }
}

/// Before a new subscription in a running session: the address must still be
/// the selected speaker's and the listener's address this computer's.
/// `Ok(false)` waits, as a failed SUBSCRIBE does.
pub(super) async fn may_subscribe(
    identity: &SpeakerIdentity,
    route: &CallbackRoute,
) -> Result<bool, RuntimeError> {
    match identity.check().await {
        Outcome::Moved => Err(RuntimeError::SonosUnavailable),
        Outcome::Inconclusive => Ok(false),
        Outcome::Same => route.ensure(true).await.map(|()| true),
    }
}

/// At the next due check (`SpeakerIdentity::next_at`): the interval after the
/// last check, or the retry delay after one that got no answer, whether or not
/// requests ran since. The identity is always checked; the route only when
/// `idle`.
pub(super) async fn when_idle(
    identity: &SpeakerIdentity,
    route: &CallbackRoute,
    idle: bool,
) -> Result<(), RuntimeError> {
    if identity.check().await == Outcome::Moved {
        return Err(RuntimeError::SonosUnavailable);
    }
    route.ensure(idle).await
}

/// Whether a check is due: `wait` has passed on either clock. A computer that
/// slept may not advance the monotonic clock, and the wall clock can be set
/// back; a wall clock that went back counts as due.
fn due_at(
    checked_at: Instant,
    checked_wall: SystemTime,
    wait: Duration,
    now: Instant,
    wall: SystemTime,
) -> bool {
    now.saturating_duration_since(checked_at) >= wait
        || wall
            .duration_since(checked_wall)
            .map_or(true, |elapsed| elapsed >= wait)
}

/// This computer's source address toward the speaker, found as the session's
/// listener address was.
async fn route_ip(peer: SocketAddr) -> Option<IpAddr> {
    #[cfg(test)]
    if let Some(ip) = tests::ROUTE.with(std::cell::Cell::get) {
        return Some(ip);
    }
    super::selected_local_bind(peer)
        .await
        .ok()
        .map(|bind| bind.ip())
}

/// Whether `ip` is still an address of one of this computer's connected
/// interfaces. When the interfaces cannot be listed, it is assumed to be.
fn is_this_computer(ip: IpAddr) -> bool {
    #[cfg(test)]
    if let Some(owned) = tests::OWNED.with(std::cell::Cell::get) {
        return owned;
    }
    if_addrs::get_if_addrs().map_or(true, |interfaces| {
        interfaces
            .iter()
            .any(|interface| interface.ip() == ip && interface.is_oper_up())
    })
}

#[cfg(not(test))]
const fn interval() -> Duration {
    INTERVAL
}

#[cfg(not(test))]
const fn retry() -> Duration {
    RETRY
}

#[cfg(test)]
fn interval() -> Duration {
    tests::EVERY.with(std::cell::Cell::get)
}

#[cfg(test)]
fn retry() -> Duration {
    tests::RETRY_AFTER.with(std::cell::Cell::get)
}

#[cfg(test)]
#[cfg_attr(feature = "ui-demo", allow(dead_code))] // Its users need the loopback speaker.
pub(super) mod tests {
    use super::{Duration, IpAddr, SystemTime, due_at};
    use std::cell::Cell;
    use tokio::time::Instant;

    thread_local! {
        /// The identity check interval of sessions on this test thread.
        pub static EVERY: Cell<Duration> = const { Cell::new(super::INTERVAL) };
        /// How soon sessions on this test thread retry a check that got no answer.
        pub static RETRY_AFTER: Cell<Duration> = const { Cell::new(super::RETRY) };
        /// The next request checks, as after the computer was away.
        pub static FORCED: Cell<bool> = const { Cell::new(false) };
        /// The route address the check sees, in place of the real lookup.
        pub static ROUTE: Cell<Option<IpAddr>> = const { Cell::new(None) };
        /// Whether the listener's address is still this computer's.
        pub static OWNED: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// Sessions on this thread check the speaker every `every`.
    pub fn checks_every(every: Duration) {
        EVERY.with(|interval| interval.set(every));
    }

    /// Sessions on this thread retry a check that got no answer after `after`.
    pub fn retries_after(after: Duration) {
        RETRY_AFTER.with(|retry| retry.set(after));
    }

    /// The next request to the speaker checks first, as after a sleep.
    pub fn as_after_a_sleep() {
        FORCED.with(|forced| forced.set(true));
    }

    /// The route toward the speaker now leaves from `route`, and the
    /// listener's address is `owned` by this computer or not.
    pub fn routes_from(route: Option<IpAddr>, owned: Option<bool>) {
        ROUTE.with(|seen| seen.set(route));
        OWNED.with(|seen| seen.set(owned));
    }

    #[test]
    fn a_check_is_due_when_either_clock_has_moved_on_or_the_wall_clock_went_back() {
        let wait = super::INTERVAL;
        let at = Instant::now();
        let wall = SystemTime::now();
        let second = Duration::from_secs(1);
        assert!(!due_at(
            at,
            wall,
            wait,
            at + wait - second,
            wall + wait - second
        ));
        // Monotonic time passed, the wall clock did not (it was set back while
        // the session ran).
        assert!(due_at(at, wall, wait, at + wait, wall));
        // The wall clock passed, the monotonic clock did not (a computer whose
        // monotonic clock stops while it sleeps).
        assert!(due_at(at, wall, wait, at, wall + wait));
        // The wall clock went back.
        assert!(due_at(at, wall, wait, at, wall - second));
    }
}
