//! Manual Windows session-0 Core Audio spike probe.
//!
//! Checks whether `WindowsAudioController` works from a non-interactive service
//! context (SYSTEM or LocalService in session 0). Everything is written to a log
//! file because a scheduled task running as SYSTEM has no console. See
//! `docs/fork/session0-spike.md` for the runbook and go/no-go criteria.
//!
//! ```text
//! windows_session0_probe --list [--log <path>]
//! windows_session0_probe --device <endpoint-id> [--seconds N] [--log <path>] [--no-write]
//! windows_session0_probe --follow-default [--seconds N] [--log <path>] [--no-write]
//! ```

#![allow(unsafe_code)]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    probe::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("windows_session0_probe must be run on Windows.");
}

#[cfg(windows)]
mod probe {
    use speaker_volume_bridge_domain::{LocalAudioState, LocalOrigin, NormalizedVolume};
    use speaker_volume_bridge_platform_audio::{
        AudioDeviceSelection, SystemAudioController, SystemAudioEvent,
        windows::{WindowsAudioController, list_output_devices},
    };
    use std::{
        fmt::Display,
        fs::{File, OpenOptions},
        io::Write,
        path::PathBuf,
        process::ExitCode,
        sync::{Mutex, OnceLock},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };
    use tokio::sync::broadcast::{self, error::RecvError};
    use windows::{
        Win32::{
            Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia, eRender},
            System::Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
        },
        core::HSTRING,
    };

    const USAGE: &str = "usage: windows_session0_probe (--list | --device <endpoint-id> | --follow-default) [--seconds N] [--log <path>] [--no-write]";
    const DEFAULT_SECONDS: u64 = 300;
    const POLL_INTERVAL: Duration = Duration::from_secs(1);
    const HEARTBEAT_EVERY: u32 = 60;
    const TICK_GAP_WARNING: Duration = Duration::from_secs(5);
    const WRITE_DELTA: u8 = 5;
    const WRITE_HOLD: Duration = Duration::from_secs(2);
    const READ_BACK_DELAY: Duration = Duration::from_millis(300);
    const DEVICE_STATE_ACTIVE: u32 = 0x1;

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
    enum Mode {
        List,
        Fixed(String),
        FollowDefault,
    }

    #[derive(Debug)]
    struct Options {
        mode: Mode,
        seconds: u64,
        log: Option<PathBuf>,
        write: bool,
    }

    fn parse_options() -> Result<Options, String> {
        let mut mode = None;
        let mut seconds = DEFAULT_SECONDS;
        let mut log = None;
        let mut write = true;
        let mut arguments = std::env::args().skip(1);
        while let Some(argument) = arguments.next() {
            let next = match argument.as_str() {
                "--list" => Some(Mode::List),
                "--follow-default" => Some(Mode::FollowDefault),
                "--device" => Some(Mode::Fixed(
                    arguments.next().ok_or("--device needs an endpoint id")?,
                )),
                "--seconds" => {
                    seconds = arguments
                        .next()
                        .and_then(|value| value.parse().ok())
                        .ok_or("--seconds needs a whole number")?;
                    None
                }
                "--log" => {
                    log = Some(PathBuf::from(
                        arguments.next().ok_or("--log needs a file path")?,
                    ));
                    None
                }
                "--no-write" => {
                    write = false;
                    None
                }
                other => return Err(format!("unknown argument {other:?}")),
            };
            if let Some(next) = next {
                if mode.is_some() {
                    return Err("choose only one of --list, --device, --follow-default".to_owned());
                }
                mode = Some(next);
            }
        }
        Ok(Options {
            mode: mode.ok_or("one of --list, --device or --follow-default is required")?,
            seconds,
            log,
            write,
        })
    }

    pub fn main() -> ExitCode {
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

        log!("START windows_session0_probe {options:?}");
        log_identity();
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                log!("FAIL cannot build async runtime: {error}");
                return ExitCode::FAILURE;
            }
        };
        let result = match options.mode {
            Mode::List => list(),
            Mode::Fixed(ref device_id) => runtime.block_on(observe(
                AudioDeviceSelection::Fixed {
                    device_id: device_id.clone(),
                },
                &options,
            )),
            Mode::FollowDefault => {
                runtime.block_on(observe(AudioDeviceSelection::FollowDefault, &options))
            }
        };
        match result {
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

    fn log_identity() {
        log!(
            "IDENTITY pid={} session={} console_session={} user_sid={}",
            std::process::id(),
            identity::process_session_id().map_or_else(|error| error, |id| id.to_string()),
            identity::console_session_id(),
            identity::token_user_sid().unwrap_or_else(|error| error)
        );
    }

    fn list() -> Result<(), String> {
        let snapshot = endpoint_snapshot(None);
        log!(
            "DEFAULT render/multimedia {}",
            display(&snapshot.default_id)
        );
        let devices = list_output_devices().map_err(|error| error.to_string())?;
        log!("LIST {} active render endpoint(s)", devices.len());
        for device in devices {
            log!(
                "ENDPOINT id={} name={:?} writable_volume={}",
                device.id,
                device.name,
                device.writable_volume
            );
        }
        Ok(())
    }

    async fn observe(selection: AudioDeviceSelection, options: &Options) -> Result<(), String> {
        let fixed_id = match &selection {
            AudioDeviceSelection::Fixed { device_id } => Some(device_id.clone()),
            AudioDeviceSelection::FollowDefault => None,
        };
        let mut attachment = Attachment::start(&selection)?;
        let original = attachment
            .controller
            .current_state()
            .await
            .map_err(|error| format!("G1 initial current_state failed: {error}"))?;
        log!("G1 ATTACH ok initial {}", state_text(original));

        if options.write {
            write_round_trip(&attachment.controller, original).await;
        } else {
            log!("G2 WRITE skipped (--no-write)");
        }

        log!("OBSERVE for {}s; press volume keys now", options.seconds);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(options.seconds);
        let mut ticker = tokio::time::interval(POLL_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut monitor = Monitor::default();
        let mut ticks = 0_u32;
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => break,
                _ = ticker.tick() => {}
            }
            ticks = ticks.wrapping_add(1);
            let snapshot = {
                let id = fixed_id.clone();
                tokio::task::spawn_blocking(move || endpoint_snapshot(id.as_deref()))
                    .await
                    .map_err(|error| format!("endpoint snapshot task failed: {error}"))?
            };
            let state = attachment.controller.current_state().await;
            let returned =
                monitor.observe(&snapshot, &state, ticks.is_multiple_of(HEARTBEAT_EVERY));
            if returned {
                log!("G4 REATTACH restarting controller after the endpoint returned");
                drop(attachment);
                attachment = Attachment::start(&selection)?;
                match attachment.controller.current_state().await {
                    Ok(state) => log!("G4 REATTACH ok {}", state_text(state)),
                    Err(error) => log!("G4 REATTACH current_state failed: {error}"),
                }
            }
        }
        log_identity();
        Ok(())
    }

    /// One running controller plus the task that logs its events as they arrive.
    struct Attachment {
        controller: WindowsAudioController,
        logger: tokio::task::JoinHandle<()>,
    }

    impl Attachment {
        fn start(selection: &AudioDeviceSelection) -> Result<Self, String> {
            let controller = WindowsAudioController::start(selection.clone())
                .map_err(|error| format!("WindowsAudioController::start failed: {error}"))?;
            let logger = tokio::spawn(log_events(controller.subscribe()));
            log!("CONTROLLER started {selection:?}");
            Ok(Self { controller, logger })
        }
    }

    impl Drop for Attachment {
        fn drop(&mut self) {
            self.logger.abort();
        }
    }

    async fn log_events(mut events: broadcast::Receiver<SystemAudioEvent>) {
        loop {
            match events.recv().await {
                Ok(SystemAudioEvent::StateChanged { state, origin }) => {
                    log!("EVENT origin={} {}", origin_text(origin), state_text(state));
                }
                Ok(SystemAudioEvent::DefaultOutputChanged) => {
                    log!("EVENT default output changed (controller reattached)");
                }
                Ok(SystemAudioEvent::DeviceUnavailable { device_id }) => {
                    log!("EVENT device unavailable {device_id:?}");
                }
                Err(RecvError::Lagged(skipped)) => log!("EVENT lagged, {skipped} event(s) lost"),
                Err(RecvError::Closed) => {
                    log!("EVENT bus closed: the Core Audio worker exited");
                    return;
                }
            }
        }
    }

    async fn write_round_trip(controller: &WindowsAudioController, original: LocalAudioState) {
        let current = original.volume.get();
        let target = if current <= 100 - WRITE_DELTA {
            current + WRITE_DELTA
        } else {
            current - WRITE_DELTA
        };
        let Ok(target) = NormalizedVolume::new(target) else {
            log!("G2 WRITE skipped: target {target} is out of range");
            return;
        };
        set_and_read_back(controller, target, "target").await;
        tokio::time::sleep(WRITE_HOLD).await;
        let restored = set_and_read_back(controller, original.volume, "restore").await;
        log!(
            "G2 WRITE round-trip {}",
            if restored == Some(original.volume) {
                "restored the original volume"
            } else {
                "DID NOT restore the original volume"
            }
        );
    }

    async fn set_and_read_back(
        controller: &WindowsAudioController,
        volume: NormalizedVolume,
        label: &str,
    ) -> Option<NormalizedVolume> {
        let started = Instant::now();
        let result = controller
            .set_volume(volume, LocalOrigin::Application)
            .await;
        log!(
            "G2 WRITE {label} set_volume({}) -> {result:?} in {} ms",
            volume.get(),
            started.elapsed().as_millis()
        );
        tokio::time::sleep(READ_BACK_DELAY).await;
        match controller.current_state().await {
            Ok(state) => {
                log!("G2 WRITE {label} read back {}", state_text(state));
                Some(state.volume)
            }
            Err(error) => {
                log!("G2 WRITE {label} read back failed: {error}");
                None
            }
        }
    }

    /// Tracks polled values and logs only transitions, plus a periodic heartbeat.
    #[derive(Default)]
    struct Monitor {
        last_wall: Option<SystemTime>,
        console_session: Option<u32>,
        default_id: Option<Result<String, String>>,
        fixed_state: Option<Result<u32, String>>,
        local_state: Option<Result<LocalAudioState, String>>,
    }

    impl Monitor {
        /// Returns true when the fixed endpoint just became active again.
        fn observe(
            &mut self,
            snapshot: &EndpointSnapshot,
            state: &Result<LocalAudioState, impl Display>,
            heartbeat: bool,
        ) -> bool {
            let now = SystemTime::now();
            if let Some(gap) = self
                .last_wall
                .and_then(|last| now.duration_since(last).ok())
                .filter(|gap| *gap > TICK_GAP_WARNING)
            {
                log!(
                    "G5 GAP {:.1}s since the previous poll (sleep/resume or stall)",
                    gap.as_secs_f64()
                );
            }
            self.last_wall = Some(now);

            let console = identity::console_session_id();
            if self.console_session.replace(console) != Some(console) {
                log!("G5 CONSOLE session is now {console}");
            }
            if self.default_id.as_ref() != Some(&snapshot.default_id) {
                log!(
                    "G7 DEFAULT render/multimedia {}",
                    display(&snapshot.default_id)
                );
                self.default_id = Some(snapshot.default_id.clone());
            }
            let mut returned = false;
            if let Some(fixed_state) = &snapshot.fixed_state
                && self.fixed_state.as_ref() != Some(fixed_state)
            {
                log!("G4 DEVICE state {}", device_state_text(fixed_state));
                returned = self.fixed_state.is_some() && fixed_state == &Ok(DEVICE_STATE_ACTIVE);
                self.fixed_state = Some(fixed_state.clone());
            }
            let state = state.as_ref().copied().map_err(ToString::to_string);
            if self.local_state.as_ref() != Some(&state) {
                log!("POLL current_state {}", display_state(&state));
                self.local_state = Some(state);
            }
            if heartbeat {
                log!(
                    "HEARTBEAT console={console} default={} device={} state={}",
                    display(&snapshot.default_id),
                    snapshot
                        .fixed_state
                        .as_ref()
                        .map_or_else(|| "n/a".to_owned(), device_state_text),
                    self.local_state
                        .as_ref()
                        .map_or_else(|| "n/a".to_owned(), display_state)
                );
            }
            returned
        }
    }

    struct EndpointSnapshot {
        default_id: Result<String, String>,
        fixed_state: Option<Result<u32, String>>,
    }

    /// Reads the default render endpoint and, optionally, a fixed endpoint's state
    /// on the calling thread with its own COM apartment.
    fn endpoint_snapshot(fixed_id: Option<&str>) -> EndpointSnapshot {
        // SAFETY: COM is uninitialized below exactly once when this succeeds.
        if !unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
            let error = "CoInitializeEx failed".to_owned();
            return EndpointSnapshot {
                default_id: Err(error.clone()),
                fixed_state: fixed_id.map(|_| Err(error)),
            };
        }
        let snapshot = match unsafe {
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        } {
            Ok(enumerator) => EndpointSnapshot {
                default_id: default_render_id(&enumerator).map_err(|error| error.to_string()),
                fixed_state: fixed_id.map(|id| {
                    unsafe { enumerator.GetDevice(&HSTRING::from(id)) }
                        .and_then(|device| unsafe { device.GetState() })
                        .map(|state| state.0)
                        .map_err(|error| error.to_string())
                }),
            },
            Err(error) => EndpointSnapshot {
                default_id: Err(error.to_string()),
                fixed_state: fixed_id.map(|_| Err(error.to_string())),
            },
        };
        // SAFETY: `CoInitializeEx` succeeded on this thread above.
        unsafe { CoUninitialize() };
        snapshot
    }

    fn default_render_id(enumerator: &IMMDeviceEnumerator) -> windows::core::Result<String> {
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia)? };
        let id = unsafe { device.GetId()? };
        let result = unsafe { id.to_string() };
        // SAFETY: `IMMDevice::GetId` returns a CoTaskMem allocation owned by this caller.
        unsafe { CoTaskMemFree(Some(id.0.cast())) };
        Ok(result.unwrap_or_else(|_| "<invalid UTF-16>".to_owned()))
    }

    fn device_state_text(state: &Result<u32, String>) -> String {
        match state {
            Ok(0x1) => "ACTIVE".to_owned(),
            Ok(0x2) => "DISABLED".to_owned(),
            Ok(0x4) => "NOTPRESENT".to_owned(),
            Ok(0x8) => "UNPLUGGED".to_owned(),
            Ok(other) => format!("0x{other:x}"),
            Err(error) => format!("error: {error}"),
        }
    }

    fn origin_text(origin: LocalOrigin) -> &'static str {
        match origin {
            LocalOrigin::Application => "Application",
            LocalOrigin::User => "User",
            LocalOrigin::Unknown => "Unknown",
        }
    }

    fn state_text(state: LocalAudioState) -> String {
        format!("volume={} muted={}", state.volume.get(), state.muted.0)
    }

    fn display_state(state: &Result<LocalAudioState, String>) -> String {
        match state {
            Ok(state) => state_text(*state),
            Err(error) => format!("error: {error}"),
        }
    }

    fn display(value: &Result<String, String>) -> String {
        match value {
            Ok(value) => value.clone(),
            Err(error) => format!("error: {error}"),
        }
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

    /// Minimal Win32 bindings for process identity, declared here so the crate's
    /// `windows` feature set stays unchanged.
    mod identity {
        use std::ffi::c_void;

        type Handle = *mut c_void;
        const TOKEN_QUERY: u32 = 0x0008;
        const TOKEN_USER: i32 = 1;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> Handle;
            fn GetCurrentProcessId() -> u32;
            fn ProcessIdToSessionId(process_id: u32, session_id: *mut u32) -> i32;
            fn WTSGetActiveConsoleSessionId() -> u32;
            fn CloseHandle(handle: Handle) -> i32;
            fn LocalFree(memory: *mut c_void) -> *mut c_void;
            fn GetLastError() -> u32;
        }

        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
            fn GetTokenInformation(
                token: Handle,
                class: i32,
                information: *mut c_void,
                length: u32,
                returned: *mut u32,
            ) -> i32;
            fn ConvertSidToStringSidW(sid: *mut c_void, string: *mut *mut u16) -> i32;
        }

        fn last_error(call: &str) -> String {
            // SAFETY: reads the calling thread's last-error value.
            format!("{call} failed (Win32 error {})", unsafe { GetLastError() })
        }

        pub fn process_session_id() -> Result<u32, String> {
            let mut session = 0;
            // SAFETY: `session` is a valid out pointer for the duration of the call.
            if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &raw mut session) } == 0 {
                return Err(last_error("ProcessIdToSessionId"));
            }
            Ok(session)
        }

        pub fn console_session_id() -> u32 {
            // SAFETY: takes no arguments; 0xFFFFFFFF means no console session is attached.
            unsafe { WTSGetActiveConsoleSessionId() }
        }

        /// Returns the token user as a string SID only, never an account name.
        pub fn token_user_sid() -> Result<String, String> {
            let mut token: Handle = std::ptr::null_mut();
            // SAFETY: the pseudo process handle needs no closing; `token` is a valid out pointer.
            if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0 {
                return Err(last_error("OpenProcessToken"));
            }
            let result = sid_of_token(token);
            // SAFETY: `token` was opened above and is closed exactly once.
            unsafe { CloseHandle(token) };
            result
        }

        fn sid_of_token(token: Handle) -> Result<String, String> {
            let mut needed = 0_u32;
            // SAFETY: a null buffer with zero length only reports the required size.
            unsafe {
                GetTokenInformation(token, TOKEN_USER, std::ptr::null_mut(), 0, &raw mut needed);
            }
            if needed == 0 {
                return Err(last_error("GetTokenInformation(size)"));
            }
            let words = (needed as usize).div_ceil(size_of::<usize>());
            let mut buffer = vec![0_usize; words];
            // SAFETY: `buffer` is pointer-aligned and at least `needed` bytes long.
            if unsafe {
                GetTokenInformation(
                    token,
                    TOKEN_USER,
                    buffer.as_mut_ptr().cast(),
                    needed,
                    &raw mut needed,
                )
            } == 0
            {
                return Err(last_error("GetTokenInformation"));
            }
            // TOKEN_USER starts with SID_AND_ATTRIBUTES, whose first field is the SID pointer.
            // SAFETY: `buffer` holds a TOKEN_USER written by the call above.
            let sid = unsafe { buffer.as_ptr().cast::<*mut c_void>().read() };
            let mut text: *mut u16 = std::ptr::null_mut();
            // SAFETY: `sid` points into `buffer`, which outlives this call.
            if unsafe { ConvertSidToStringSidW(sid, &raw mut text) } == 0 {
                return Err(last_error("ConvertSidToStringSidW"));
            }
            let mut length = 0;
            // SAFETY: the returned string is NUL-terminated.
            while unsafe { *text.add(length) } != 0 {
                length += 1;
            }
            // SAFETY: `length` UTF-16 units were just verified to be readable.
            let sid_text =
                String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
            // SAFETY: `ConvertSidToStringSidW` allocates with LocalAlloc.
            unsafe { LocalFree(text.cast()) };
            Ok(sid_text)
        }
    }
}
