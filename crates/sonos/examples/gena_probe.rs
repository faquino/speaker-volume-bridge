//! Manual Sonos GENA probe for the session-0 spike.
//!
//! Subscribes to RenderingControl events with the same listener wiring as the
//! desktop runtime, logs every NOTIFY for a fixed time, polls volume and mute in
//! parallel, then unsubscribes. Everything is written to a log file because a
//! scheduled task running as SYSTEM has no console. See
//! `docs/fork/session0-spike.md` for the runbook and go/no-go criteria.
//!
//! ```text
//! gena_probe [--speaker <ip[:port]> | --location <url>] [--seconds N] [--poll-seconds N] [--log <path>]
//! ```

use speaker_volume_bridge_sonos::{
    CallbackListener, GenaClient, RenderingControlNotification, SonosClient, SonosDevice,
    Subscription, discover,
};
use std::{
    fmt::Display,
    fs::{File, OpenOptions},
    io::Write,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    process::ExitCode,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::net::UdpSocket;
use url::Url;

const USAGE: &str = "usage: gena_probe [--speaker <ip[:port]> | --location <url>] [--seconds N] [--poll-seconds N] [--log <path>]";
const SONOS_TIMEOUT: Duration = Duration::from_secs(3);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(3);
const REQUESTED_SUBSCRIPTION: Duration = Duration::from_secs(300);
const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(5);
const HEARTBEAT: Duration = Duration::from_secs(60);
const DEFAULT_SECONDS: u64 = 300;
const DEFAULT_POLL_SECONDS: u64 = 2;
const SONOS_UDN_PREFIX: &str = "uuid:RINCON_";

static LOG: OnceLock<Logger> = OnceLock::new();

struct Logger {
    file: Option<Mutex<File>>,
    started: Instant,
}

macro_rules! log {
    ($($argument:tt)*) => {
        log_line(format_args!($($argument)*))
    };
}

fn log_line(message: impl Display) {
    let Some(logger) = LOG.get() else {
        eprintln!("{message}");
        return;
    };
    let line = format!(
        "{} +{:>10.3}s {message}\n",
        utc_timestamp(SystemTime::now()),
        logger.started.elapsed().as_secs_f64()
    );
    print!("{line}");
    if let Some(file) = &logger.file
        && let Ok(mut file) = file.lock()
    {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}

#[derive(Debug)]
enum Target {
    Discover,
    Location(Url),
}

#[derive(Debug)]
struct Options {
    target: Target,
    seconds: u64,
    poll_seconds: u64,
    log: Option<PathBuf>,
}

fn parse_options() -> Result<Options, String> {
    let mut target = Target::Discover;
    let mut seconds = DEFAULT_SECONDS;
    let mut poll_seconds = DEFAULT_POLL_SECONDS;
    let mut log = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .ok_or_else(|| format!("{argument} needs a value"))
        };
        match argument.as_str() {
            "--speaker" => {
                let address = value()?;
                let address = if address.contains(':') {
                    address
                } else {
                    format!("{address}:1400")
                };
                target = Target::Location(
                    Url::parse(&format!("http://{address}/xml/device_description.xml"))
                        .map_err(|error| format!("invalid --speaker: {error}"))?,
                );
            }
            "--location" => {
                target = Target::Location(
                    Url::parse(&value()?)
                        .map_err(|error| format!("invalid --location: {error}"))?,
                );
            }
            "--seconds" => {
                seconds = value()?
                    .parse()
                    .map_err(|_| "--seconds needs a whole number")?;
            }
            "--poll-seconds" => {
                poll_seconds = value()?
                    .parse()
                    .map_err(|_| "--poll-seconds needs a whole number")?;
            }
            "--log" => log = Some(PathBuf::from(value()?)),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(Options {
        target,
        seconds,
        poll_seconds,
        log,
    })
}

fn main() -> ExitCode {
    let options = match parse_options() {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let file = match options.log.as_ref().map(|path| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| format!("cannot open log {}: {error}", path.display()))
    }) {
        Some(Ok(file)) => Some(Mutex::new(file)),
        Some(Err(error)) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
        None => None,
    };
    let _ = LOG.set(Logger {
        file,
        started: Instant::now(),
    });
    std::panic::set_hook(Box::new(|panic| log!("PANIC {panic}")));

    log!("START gena_probe pid={} {options:?}", std::process::id());
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            log!("FAIL cannot build async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(&options)) {
        Ok(()) => {
            log!("END ok");
            ExitCode::SUCCESS
        }
        Err(error) => {
            log!("END FAIL {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(options: &Options) -> Result<(), String> {
    let client = SonosClient::builder()
        .timeout(SONOS_TIMEOUT)
        .build()
        .map_err(|error| format!("cannot build Sonos client: {error}"))?;
    let device = resolve(&client, &options.target).await?;
    log!(
        "SPEAKER {:?} id={} model={:?} events={}",
        device.friendly_name,
        device.id.as_str(),
        device.model_name,
        device.rendering_control.event_url
    );

    // Same wiring as the desktop runtime: route-selected local address, peer-restricted listener.
    let peer = peer_address(&device)?;
    let bind = selected_local_bind(peer).await?;
    let listener = CallbackListener::bind(bind, peer.ip())
        .await
        .map_err(|error| format!("G6 cannot bind callback listener on {bind}: {error}"))?;
    log!("G6 LISTENER callback={}", listener.callback_url());
    let gena = GenaClient::new(SONOS_TIMEOUT, 64 * 1024)
        .map_err(|error| format!("cannot build GENA client: {error}"))?;
    let mut session = Session {
        client,
        device,
        gena,
        listener,
        subscription: None,
        last_polled: None,
        notifications: 0,
    };
    session.subscription = session.subscribe().await;
    session.observe(options).await;
    log!(
        "SUMMARY notifications={} arrivals={} (arrivals above notifications means NOTIFYs were rejected)",
        session.notifications,
        session.listener.arrival_revision()
    );
    if let Some(current) = session.subscription.take() {
        match session.gena.unsubscribe(&session.device, &current).await {
            Ok(()) => log!("G6 UNSUBSCRIBE ok"),
            Err(error) => log!("G6 UNSUBSCRIBE failed: {error}"),
        }
    }
    Ok(())
}

struct Session {
    client: SonosClient,
    device: SonosDevice,
    gena: GenaClient,
    listener: CallbackListener,
    subscription: Option<Subscription>,
    last_polled: Option<String>,
    notifications: u64,
}

impl Session {
    async fn observe(&mut self, options: &Options) {
        log!(
            "OBSERVE for {}s; change the volume on the speaker or in the Sonos app",
            options.seconds
        );
        let deadline = tokio::time::Instant::now() + Duration::from_secs(options.seconds);
        let mut renew_at = next_renewal(self.subscription.as_ref());
        let mut poll = tokio::time::interval(Duration::from_secs(options.poll_seconds.max(1)));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => break,
                notification = self.listener.recv() => {
                    let Some(notification) = notification else {
                        log!("G6 NOTIFY listener stopped");
                        break;
                    };
                    self.log_notification(&notification);
                }
                () = tokio::time::sleep_until(renew_at) => {
                    self.subscription = match self.subscription.take() {
                        Some(current) => self.renew(&current).await,
                        None => self.subscribe().await,
                    };
                    renew_at = next_renewal(self.subscription.as_ref());
                }
                _ = poll.tick(), if options.poll_seconds > 0 => self.poll().await,
                _ = heartbeat.tick() => {
                    log!(
                        "HEARTBEAT subscribed={} notifications={} arrivals={} polled={}",
                        self.subscription.is_some(),
                        self.notifications,
                        self.listener.arrival_revision(),
                        self.last_polled.as_deref().unwrap_or("n/a")
                    );
                }
            }
        }
    }

    fn log_notification(&mut self, notification: &RenderingControlNotification) {
        self.notifications += 1;
        let state = notification.volume_state.as_ref().map_or_else(
            || "none".to_owned(),
            |event| {
                format!(
                    "volume={} muted={}",
                    event.state.volume.get(),
                    event.state.muted.0
                )
            },
        );
        log!(
            "G6 NOTIFY #{} seq={:?} state={state} volume_changed={} settings_changed={} arrivals={}",
            self.notifications,
            notification.sequence,
            notification.volume_changed,
            notification.settings_changed,
            self.listener.arrival_revision()
        );
    }

    async fn subscribe(&self) -> Option<Subscription> {
        match self
            .gena
            .subscribe(
                &self.device,
                self.listener.callback_url(),
                REQUESTED_SUBSCRIPTION,
            )
            .await
        {
            Ok(subscription) => {
                log!(
                    "G6 SUBSCRIBE ok timeout={}s",
                    subscription.timeout.as_secs()
                );
                self.listener.set_subscription(&subscription);
                Some(subscription)
            }
            Err(error) => {
                log!("G6 SUBSCRIBE failed: {error}");
                None
            }
        }
    }

    async fn renew(&self, current: &Subscription) -> Option<Subscription> {
        match self
            .gena
            .renew(&self.device, current, REQUESTED_SUBSCRIPTION)
            .await
        {
            Ok(next) => {
                log!("G6 RENEW ok timeout={}s", next.timeout.as_secs());
                self.listener.set_subscription(&next);
                Some(next)
            }
            Err(error) => {
                log!("G6 RENEW failed: {error}");
                None
            }
        }
    }

    async fn poll(&mut self) {
        let volume = self.client.get_volume(&self.device).await;
        let muted = self.client.get_mute(&self.device).await;
        let polled = match (volume, muted) {
            (Ok(volume), Ok(muted)) => format!("volume={} muted={}", volume.get(), muted.0),
            (Err(error), _) | (_, Err(error)) => format!("error: {error}"),
        };
        if self.last_polled.as_ref() != Some(&polled) {
            log!("G6 POLL {polled}");
            self.last_polled = Some(polled);
        }
    }
}

async fn resolve(client: &SonosClient, target: &Target) -> Result<SonosDevice, String> {
    let locations = match target {
        Target::Location(location) => vec![location.clone()],
        Target::Discover => {
            let found = discover(DISCOVERY_TIMEOUT)
                .await
                .map_err(|error| format!("discovery failed: {error}"))?;
            log!("DISCOVER {} location(s)", found.len());
            found
        }
    };
    let mut selected = None;
    for location in locations {
        match client.retrieve_device(location.clone()).await {
            Ok(found) if found.device.id.as_str().starts_with(SONOS_UDN_PREFIX) => {
                log!(
                    "FOUND {:?} id={} at {location}",
                    found.device.friendly_name,
                    found.device.id.as_str()
                );
                selected.get_or_insert(found.device);
            }
            Ok(found) => log!("SKIP non-Sonos device {:?}", found.device.friendly_name),
            Err(error) => log!("SKIP {location}: {error}"),
        }
    }
    selected.ok_or_else(|| "no Sonos speaker found; pass --speaker <ip>".to_owned())
}

fn next_renewal(subscription: Option<&Subscription>) -> tokio::time::Instant {
    tokio::time::Instant::now()
        + subscription.map_or(RESUBSCRIBE_DELAY, |subscription| {
            subscription
                .timeout
                .mul_f32(0.8)
                .max(Duration::from_secs(1))
        })
}

fn peer_address(device: &SonosDevice) -> Result<SocketAddr, String> {
    let url = &device.rendering_control.event_url;
    let ip = url
        .host_str()
        .and_then(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().ok())
        .ok_or_else(|| format!("event URL host is not an IP address: {url}"))?;
    Ok(SocketAddr::new(
        ip,
        url.port_or_known_default().unwrap_or(1400),
    ))
}

async fn selected_local_bind(peer: SocketAddr) -> Result<SocketAddr, String> {
    let socket = UdpSocket::bind(match peer {
        SocketAddr::V4(_) => "0.0.0.0:0",
        SocketAddr::V6(_) => "[::]:0",
    })
    .await
    .map_err(|error| format!("cannot open route probe socket: {error}"))?;
    socket
        .connect(peer)
        .await
        .map_err(|error| format!("no route to {peer}: {error}"))?;
    let local = socket
        .local_addr()
        .map_err(|error| format!("cannot read route probe address: {error}"))?;
    Ok(SocketAddr::new(local.ip(), 0))
}

fn utc_timestamp(now: SystemTime) -> String {
    let since_epoch = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since_epoch.as_secs();
    let (year, month, day) = civil_from_days(seconds / 86_400);
    let of_day = seconds % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3_600,
        of_day % 3_600 / 60,
        of_day % 60,
        since_epoch.subsec_millis()
    )
}

/// Converts days since 1970-01-01 to a proleptic Gregorian date.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}
