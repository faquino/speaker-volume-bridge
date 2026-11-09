//! The local pipe between machine-wide synchronization and the tray of each
//! account: length-prefixed JSON frames, one protocol version, and the Win32
//! pieces that keep the pipe local, owned by the service and attributable.
use crate::{config::AppConfiguration, night_schedule::ScheduleStatus, state::UiSnapshot};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL: u32 = 1;
/// Service messages carry snapshots and configurations.
pub const MAX_SERVER_FRAME: usize = 1 << 20;
/// Client requests are small; a low limit keeps a hostile client from making
/// the service hold much memory per connection.
pub const MAX_CLIENT_FRAME: usize = 64 << 10;

/// Commands a tray client sends to the service instead of running them. Every
/// other command stays in the tray; `client::tests` checks that each
/// registered command is in exactly one list.
pub const FORWARDED: [&str; 15] = [
    "save_configuration",
    "reset_configuration",
    "save_night_schedule",
    "enable_night_schedule",
    "set_schedule_notifications",
    "set_disable_loudness_during_night_schedule",
    "diagnostics",
    "export_diagnostics",
    "discover_sonos",
    "list_audio_outputs",
    "test_volume",
    "get_speaker_settings",
    "set_speaker_setting",
    "set_speaker_level",
    "use_tv_audio",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    /// Acts on the speaker or local audio; only the console session may.
    Act,
    /// Also changes the machine configuration; needs the current revision.
    Configure,
}

pub fn access(op: &str) -> Option<Access> {
    Some(match op {
        "diagnostics"
        | "export_diagnostics"
        | "discover_sonos"
        | "list_audio_outputs"
        | "get_speaker_settings" => Access::Read,
        "test_volume" | "set_speaker_setting" | "set_speaker_level" | "use_tv_audio" => Access::Act,
        "save_configuration"
        | "reset_configuration"
        | "save_night_schedule"
        | "enable_night_schedule"
        | "set_schedule_notifications"
        | "set_disable_loudness_during_night_schedule" => Access::Configure,
        _ => return None,
    })
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ClientMessage {
    Hello {
        protocol: u32,
    },
    #[serde(rename_all = "camelCase")]
    Request {
        id: u64,
        op: String,
        #[serde(default)]
        args: Value,
        #[serde(default)]
        base_revision: Option<u64>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ServerMessage {
    /// The full state; sent after `Hello` and again whenever a client fell
    /// behind on events.
    Welcome {
        protocol: u32,
        revision: u64,
        snapshot: UiSnapshot,
        schedule: ScheduleStatus,
    },
    Incompatible {
        protocol: u32,
    },
    Response {
        id: u64,
        #[serde(default)]
        ok: Option<Value>,
        #[serde(default)]
        error: Option<String>,
        /// For a configuration change: the revision its result reflects.
        #[serde(default)]
        revision: Option<u64>,
    },
    /// A shell event, relayed under its usual name.
    Event {
        name: String,
        payload: Value,
    },
    Configuration {
        revision: u64,
        configuration: AppConfiguration,
    },
    /// A Night Mode toast, sent only to the console session's client.
    Notify {
        title: String,
        body: String,
    },
    Stopping,
}

pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &impl Serialize,
) -> io::Result<()> {
    let bytes = serde_json::to_vec(message).map_err(io::Error::other)?;
    let length = u32::try_from(bytes.len())
        .ok()
        .filter(|length| *length as usize <= MAX_SERVER_FRAME)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?;
    writer.write_all(&length.to_le_bytes()).await?;
    writer.write_all(&bytes).await?;
    writer.flush().await
}

/// Reads one frame of at most `limit` bytes; `None` at a clean end of stream.
/// Not cancel safe: read from one task and hand the messages over a channel.
pub async fn read_frame<R: AsyncRead + Unpin, T: DeserializeOwned>(
    reader: &mut R,
    limit: usize,
) -> io::Result<Option<T>> {
    let mut length = [0_u8; 4];
    match reader.read_exact(&mut length).await {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_le_bytes(length) as usize;
    if length > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    // Grow with the data that arrives, not with what the header claims.
    let mut bytes = Vec::new();
    reader.take(length as u64).read_to_end(&mut bytes).await?;
    if bytes.len() != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// One pipe per build identity; debug builds never talk to a release service.
pub fn pipe_name(identifier: &str) -> String {
    let suffix = if cfg!(debug_assertions) { "-dev" } else { "" };
    format!(r"\\.\pipe\{identifier}.sync.v1{suffix}")
}

pub mod win32 {
    use std::{
        ffi::c_void,
        fs::OpenOptions,
        io,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle, io::IntoRawHandle},
        time::Duration,
    };
    use tokio::net::windows::named_pipe::{
        NamedPipeClient, NamedPipeServer, PipeMode, ServerOptions,
    };
    use windows::Win32::{
        Foundation::{HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
                SDDL_REVISION_1, SE_KERNEL_OBJECT,
            },
            IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
            SECURITY_ATTRIBUTES, WinBuiltinAdministratorsSid, WinLocalServiceSid,
            WinLocalSystemSid,
        },
        System::{
            Pipes::{
                GetNamedPipeClientSessionId, GetNamedPipeServerProcessId,
                GetNamedPipeServerSessionId,
            },
            RemoteDesktop::WTSGetActiveConsoleSessionId,
        },
    };
    use windows::core::w;

    pub const NO_CONSOLE_SESSION: u32 = u32::MAX;
    const ERROR_PIPE_BUSY: i32 = 231;

    // Deny network and anonymous logons; full access for SYSTEM,
    // administrators and the pipe's owner (the service account, which creates
    // the further instances); read and write for interactive users, without
    // FILE_CREATE_PIPE_INSTANCE (0x4), so they cannot add server instances.
    const PIPE_SDDL: windows::core::PCWSTR =
        w!("D:P(D;;GA;;;NU)(D;;GA;;;AN)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12019b;;;IU)");

    // Within the IU grant: FILE_READ_DATA | FILE_WRITE_DATA |
    // FILE_READ_ATTRIBUTES | SYNCHRONIZE. tokio's client asks for
    // GENERIC_WRITE, which includes the withheld FILE_APPEND_DATA bit.
    // READ_CONTROL (0x2_0000) lets the client read the pipe's owner.
    const CLIENT_ACCESS: u32 = 0x0001 | 0x0002 | 0x0080 | 0x0002_0000 | 0x0010_0000;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    // Lets the service identify the client, not impersonate it.
    const SECURITY_IDENTIFICATION: u32 = 1 << 16;

    /// The pipe's self-relative security descriptor, copied out of the
    /// LocalAlloc buffer so it can travel with the accept loop.
    pub struct PipeSecurity(Vec<u8>);

    impl PipeSecurity {
        #[allow(unsafe_code)] // SDDL conversion with a LocalAlloc buffer freed here.
        pub fn new() -> io::Result<Self> {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            let mut size = 0_u32;
            // SAFETY: both out-pointers are live locals; on success Windows
            // returns a LocalAlloc'd self-relative descriptor of `size` bytes,
            // which is copied and then freed exactly once.
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    PIPE_SDDL,
                    SDDL_REVISION_1,
                    &raw mut descriptor,
                    Some(&raw mut size),
                )
                .map_err(io::Error::other)?;
                let bytes =
                    std::slice::from_raw_parts(descriptor.0.cast::<u8>(), size as usize).to_vec();
                LocalFree(Some(HLOCAL(descriptor.0)));
                Ok(Self(bytes))
            }
        }

        /// Creates one server instance. Only the first may claim the name:
        /// if anyone already holds it, this fails instead of sharing it.
        #[allow(unsafe_code)] // CreateNamedPipeW with a descriptor owned by `self`.
        pub fn create(&mut self, name: &str, first: bool) -> io::Result<NamedPipeServer> {
            let mut attributes = SECURITY_ATTRIBUTES {
                nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
                lpSecurityDescriptor: self.0.as_mut_ptr().cast::<c_void>(),
                bInheritHandle: false.into(),
            };
            // SAFETY: `attributes` is a valid SECURITY_ATTRIBUTES whose
            // descriptor points into `self.0`, alive for the whole call.
            unsafe {
                ServerOptions::new()
                    .first_pipe_instance(first)
                    .reject_remote_clients(true)
                    .pipe_mode(PipeMode::Byte)
                    .create_with_security_attributes_raw(
                        name,
                        (&raw mut attributes).cast::<c_void>(),
                    )
            }
        }
    }

    /// Opens the service pipe with only the rights interactive users hold.
    /// `NotFound` means no service is listening.
    #[allow(unsafe_code)] // Hands an owned overlapped pipe handle to tokio.
    pub async fn connect(name: &str) -> io::Result<NamedPipeClient> {
        for _ in 0..40 {
            match OpenOptions::new()
                .access_mode(CLIENT_ACCESS)
                .custom_flags(FILE_FLAG_OVERLAPPED)
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(name)
            {
                Ok(file) => {
                    // SAFETY: the handle comes from a successful overlapped
                    // open of a pipe and is owned by nothing else.
                    return unsafe { NamedPipeClient::from_raw_handle(file.into_raw_handle()) };
                }
                Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "pipe busy"))
    }

    /// The Windows session of a connected client, fixed for the connection.
    #[allow(unsafe_code)] // Read-only query on a live pipe handle.
    pub fn client_session(pipe: &NamedPipeServer) -> io::Result<u32> {
        let mut session = 0_u32;
        // SAFETY: the handle is borrowed from a live server instance and
        // `session` is a writable local.
        unsafe { GetNamedPipeClientSessionId(HANDLE(pipe.as_raw_handle()), &raw mut session) }
            .map_err(io::Error::other)?;
        Ok(session)
    }

    /// Whether the pipe belongs to a service account or the administrators.
    /// A standard user's process, even one running in session 0, cannot make
    /// either the owner of what it creates.
    #[allow(unsafe_code)] // Owner lookup on a live pipe handle.
    pub fn server_owned_by_system(pipe: &NamedPipeClient) -> io::Result<bool> {
        let mut owner = PSID::default();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the handle is borrowed from a live client opened with
        // READ_CONTROL; both out-pointers are live locals, and the descriptor
        // Windows allocates (which `owner` points into) is freed once below,
        // after the last use of `owner`.
        unsafe {
            GetSecurityInfo(
                HANDLE(pipe.as_raw_handle()),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(&raw mut owner),
                None,
                None,
                None,
                Some(&raw mut descriptor),
            )
            .ok()
            .map_err(io::Error::other)?;
            let trusted = [
                WinLocalSystemSid,
                WinLocalServiceSid,
                WinBuiltinAdministratorsSid,
            ]
            .into_iter()
            .any(|kind| IsWellKnownSid(owner, kind).as_bool());
            LocalFree(Some(HLOCAL(descriptor.0)));
            Ok(trusted)
        }
    }

    /// The Windows session of the server a client connected to.
    #[allow(unsafe_code)] // Read-only query on a live pipe handle.
    pub fn server_session(pipe: &NamedPipeClient) -> io::Result<u32> {
        let mut session = 0_u32;
        // SAFETY: the handle is borrowed from a live client and `session` is
        // a writable local.
        unsafe { GetNamedPipeServerSessionId(HANDLE(pipe.as_raw_handle()), &raw mut session) }
            .map_err(io::Error::other)?;
        Ok(session)
    }

    /// The process that serves the pipe a client connected to.
    #[allow(unsafe_code)] // Read-only query on a live pipe handle.
    pub fn server_process_id(pipe: &NamedPipeClient) -> io::Result<u32> {
        let mut process = 0_u32;
        // SAFETY: the handle is borrowed from a live client and `process` is
        // a writable local.
        unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &raw mut process) }
            .map_err(io::Error::other)?;
        Ok(process)
    }

    #[allow(unsafe_code)] // Argument-free session query.
    pub fn console_session() -> u32 {
        // SAFETY: takes no arguments and only returns an identifier.
        unsafe { WTSGetActiveConsoleSessionId() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_round_trip() {
        let (mut a, mut b) = tokio::io::duplex(4096);
        let message = ClientMessage::Request {
            id: 7,
            op: "test_volume".into(),
            args: serde_json::json!({}),
            base_revision: Some(3),
        };
        write_frame(&mut a, &message).await.unwrap();
        drop(a);
        let read: ClientMessage = read_frame(&mut b, MAX_CLIENT_FRAME).await.unwrap().unwrap();
        assert!(matches!(
            read,
            ClientMessage::Request {
                id: 7,
                base_revision: Some(3),
                ..
            }
        ));
        assert!(
            read_frame::<_, ClientMessage>(&mut b, MAX_CLIENT_FRAME)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn oversized_frames_are_refused() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let length = u32::try_from(MAX_CLIENT_FRAME + 1).unwrap();
        a.write_all(&length.to_le_bytes()).await.unwrap();
        let error = read_frame::<_, ClientMessage>(&mut b, MAX_CLIENT_FRAME)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn unknown_fields_and_messages_are_refused() {
        for text in [
            r#"{"type":"hello","protocol":1,"extra":true}"#,
            r#"{"type":"shutdown"}"#,
            r#"{"type":"request","id":1,"op":"x","admin":true}"#,
        ] {
            assert!(
                serde_json::from_str::<ClientMessage>(text).is_err(),
                "{text}"
            );
        }
        assert!(serde_json::from_str::<ClientMessage>(r#"{"type":"hello","protocol":1}"#).is_ok());
    }

    #[test]
    fn every_forwarded_command_has_an_access_level() {
        for op in FORWARDED {
            assert!(access(op).is_some(), "{op}");
        }
        assert_eq!(access("get_update_status"), None);
    }
}
