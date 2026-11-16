//! Fork: keeps the stored speaker address current (ADR 0905).
//!
//! When the router gives the speaker a new address, the stored one stops
//! answering. Every connection and every speaker read then waits for it to
//! time out before discovery finds the speaker, about 5 s in all. A session
//! that finds the speaker somewhere else saves that address, so the next
//! connection and every later read go straight to it.
use crate::{config::AppConfiguration, host::SyncHost};
use url::Url;

/// The generation's configuration with the address saved since it started,
/// so a reconnect in the same generation does not try the old one first.
pub(super) fn with_saved<H: SyncHost>(
    app: &H,
    configuration: &AppConfiguration,
) -> AppConfiguration {
    let mut current = configuration.clone();
    if let Ok(live) = app.app_state().configuration.lock()
        && live.selected_sonos_id == configuration.selected_sonos_id
        && live.last_known_sonos_address.is_some()
    {
        current
            .last_known_sonos_address
            .clone_from(&live.last_known_sonos_address);
    }
    current
}

/// The speaker address a settings save stores. While the same speaker stays
/// selected, it is the one the runtime learned: the form's copy may come from
/// a search made before the speaker moved, and the save may have been checked
/// against the revision before the runtime stored the new address. A newly
/// chosen speaker brings the address the form found it at. Either way, an
/// address the runtime would not save is not stored: the runtime finds the
/// speaker by discovery instead.
pub(crate) fn keep_learned(configuration: &mut AppConfiguration, current: &AppConfiguration) {
    if configuration.selected_sonos_id == current.selected_sonos_id
        && current.last_known_sonos_address.is_some()
    {
        configuration
            .last_known_sonos_address
            .clone_from(&current.last_known_sonos_address);
    }
    if configuration
        .last_known_sonos_address
        .as_deref()
        .is_some_and(|address| !Url::parse(address).is_ok_and(|url| may_save(&url)))
    {
        configuration.last_known_sonos_address = None;
    }
}

/// Whether an address may be stored. An address of this computer never is:
/// any account here can answer discovery from it, and a stored address is
/// tried first on every later connection. Link-local addresses are not
/// stored either: they are not the speaker's network address, and an IPv6
/// one cannot be matched without its zone. The demo speaker and test speakers
/// run on this computer, so the check is skipped for them.
fn may_save(location: &Url) -> bool {
    if skips_address_check() {
        return true;
    }
    let Some(ip) = host_ip(location) else {
        return false;
    };
    !is_link_local(ip) && !is_this_computer(ip)
}

#[cfg(not(test))]
const fn skips_address_check() -> bool {
    cfg!(feature = "ui-demo")
}

#[cfg(test)]
fn skips_address_check() -> bool {
    !tests::CHECKS_ADDRESSES.with(std::cell::Cell::get)
}

fn host_ip(location: &Url) -> Option<std::net::IpAddr> {
    location
        .host_str()?
        .trim_matches(|c| c == '[' || c == ']')
        .parse()
        .ok()
}

fn is_link_local(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => ip.is_link_local(),
        std::net::IpAddr::V6(ip) => ip.is_unicast_link_local(),
    }
}

/// Loopback, or the address of one of this computer's network interfaces.
fn is_this_computer(ip: std::net::IpAddr) -> bool {
    ip.is_loopback()
        || if_addrs::get_if_addrs()
            .is_ok_and(|interfaces| interfaces.iter().any(|interface| interface.ip() == ip))
}

/// Saves the address the selected speaker answered at, when it is not the one
/// the session started with. Synchronization keeps running: the save waits
/// for the configuration gate in a task of its own.
pub(super) fn remember<H: SyncHost>(app: &H, configuration: &AppConfiguration, location: &Url) {
    let address = location.to_string();
    if configuration.last_known_sonos_address.as_deref() == Some(address.as_str()) {
        return;
    }
    if !may_save(location) {
        tracing::warn!(
            "the speaker answered at an address of this computer or a link-local address; not saving it"
        );
        return;
    }
    let Some(selected) = configuration.selected_sonos_id.clone() else {
        return;
    };
    let app = app.clone();
    tokio::spawn(async move { save(&app, &selected, address).await });
}

/// Under the gate every configuration write takes, and only while the same
/// speaker is still selected. Only the address changes, so nothing restarts.
async fn save<H: SyncHost>(app: &H, selected: &str, address: String) {
    let state = app.app_state();
    let _gate = state.speaker_gate.lock().await;
    let Ok(mut configuration) = state.configuration.lock().map(|current| current.clone()) else {
        return;
    };
    if configuration.selected_sonos_id.as_deref() != Some(selected)
        || configuration.last_known_sonos_address.as_deref() == Some(address.as_str())
    {
        return;
    }
    configuration.last_known_sonos_address = Some(address);
    if let Err(error) = state.store.save(&configuration) {
        tracing::warn!(%error, "could not save the speaker's new network address");
        return;
    }
    if let Ok(mut current) = state.configuration.lock() {
        current
            .last_known_sonos_address
            .clone_from(&configuration.last_known_sonos_address);
    }
    if let Ok(mut snapshot) = state.snapshot.lock() {
        snapshot.configuration.last_known_sonos_address = configuration.last_known_sonos_address;
    }
    // The address itself stays out of the log, like every device identifier.
    tracing::info!("saved the speaker's new network address");
    let _ = app.emit("configuration-changed", ());
}

/// Speaker discovery; tests list the speakers it finds instead.
#[cfg(not(feature = "ui-demo"))]
pub(super) async fn discover(
    timeout: std::time::Duration,
) -> Result<Vec<Url>, speaker_volume_bridge_sonos::SonosError> {
    #[cfg(test)]
    if let Some(found) = tests::DISCOVERED.with(|found| found.borrow().clone()) {
        return Ok(found);
    }
    speaker_volume_bridge_sonos::discover(timeout).await
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    #[cfg(not(feature = "ui-demo"))]
    use std::cell::RefCell;

    #[cfg(not(feature = "ui-demo"))]
    thread_local! {
        /// What discovery finds on this test's thread, instead of the network.
        pub static DISCOVERED: RefCell<Option<Vec<Url>>> = const { RefCell::new(None) };
    }

    #[cfg(not(feature = "ui-demo"))]
    pub fn discovers(found: Vec<Url>) {
        DISCOVERED.with(|discovered| *discovered.borrow_mut() = Some(found));
    }

    thread_local! {
        /// Whether this test's thread checks addresses as a release build
        /// does. Off by default: test speakers run on this computer.
        pub static CHECKS_ADDRESSES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub fn checks_addresses() {
        CHECKS_ADDRESSES.with(|checks| checks.set(true));
    }

    fn with_address(speaker: &str, address: &str) -> AppConfiguration {
        AppConfiguration {
            selected_sonos_id: Some(speaker.into()),
            last_known_sonos_address: Some(address.into()),
            ..AppConfiguration::default()
        }
    }

    #[test]
    fn a_save_keeps_the_learned_address_of_the_same_speaker() {
        let current = with_address("uuid:RINCON_A", "http://192.168.1.20:1400/xml");
        // The form found the speaker before it moved.
        let mut form = with_address("uuid:RINCON_A", "http://192.168.1.10:1400/xml");
        keep_learned(&mut form, &current);
        assert_eq!(
            form.last_known_sonos_address,
            current.last_known_sonos_address
        );

        // Another speaker comes with the address the form found it at.
        let mut form = with_address("uuid:RINCON_B", "http://192.168.1.30:1400/xml");
        keep_learned(&mut form, &current);
        assert_eq!(
            form.last_known_sonos_address.as_deref(),
            Some("http://192.168.1.30:1400/xml")
        );

        // Nothing learned yet: the form's address stands.
        let mut form = with_address("uuid:RINCON_A", "http://192.168.1.10:1400/xml");
        keep_learned(
            &mut form,
            &AppConfiguration {
                last_known_sonos_address: None,
                ..current
            },
        );
        assert_eq!(
            form.last_known_sonos_address.as_deref(),
            Some("http://192.168.1.10:1400/xml")
        );
    }

    /// This computer's address on its way to the network, if it has one.
    fn own_address() -> Option<std::net::IpAddr> {
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?;
        let ip = socket.local_addr().ok()?.ip();
        (!ip.is_unspecified()).then_some(ip)
    }

    #[test]
    fn a_save_never_stores_an_address_of_this_computer() {
        checks_addresses();
        let current = with_address("uuid:RINCON_A", "http://192.168.1.20:1400/xml");
        let mut stored = vec!["http://127.0.0.1:5000/desc.xml".to_owned()];
        stored.push("http://[fe80::1]:1400/xml".into());
        stored.push("http://169.254.10.20:1400/xml".into());
        if let Some(own) = own_address() {
            stored.push(format!("http://{own}:5000/desc.xml"));
        }
        for address in stored {
            // Another account answered the search for a newly chosen speaker.
            let mut form = with_address("uuid:RINCON_B", &address);
            keep_learned(&mut form, &current);
            assert_eq!(form.last_known_sonos_address, None, "{address}");
        }
        let mut form = with_address("uuid:RINCON_B", "http://192.0.2.1:1400/xml");
        keep_learned(&mut form, &current);
        assert!(form.last_known_sonos_address.is_some());
    }

    #[test]
    fn addresses_of_this_computer_are_recognized() {
        let ip = |text: &str| text.parse::<std::net::IpAddr>().unwrap();
        assert!(is_this_computer(ip("127.0.0.1")));
        assert!(is_this_computer(ip("::1")));
        // A documentation address no computer has.
        assert!(!is_this_computer(ip("192.0.2.1")));
        if let Some(own) = own_address() {
            assert!(is_this_computer(own));
        }
        assert!(is_link_local(ip("169.254.1.2")));
        assert!(is_link_local(ip("fe80::1")));
        assert!(!is_link_local(ip("192.168.1.2")));
        // A host name is never stored.
        checks_addresses();
        assert!(!may_save(&Url::parse("http://localhost:1400/xml").unwrap()));
    }
}
