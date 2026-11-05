use tokio::signal::windows::{CtrlBreak, CtrlC, CtrlClose, ctrl_break, ctrl_c, ctrl_close};

/// Release builds use the Windows GUI subsystem, so a machine-service command
/// borrows the console of the shell that started it, when there is one.
#[allow(unsafe_code)] // One Win32 call that only changes this process's console.
pub fn attach_parent() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: AttachConsole takes a process id by value and has no memory
    // preconditions; failure (no parent console, or already attached) is fine.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Ctrl+C, Ctrl+Break and closing the console window. While this value is
/// alive, Windows does not apply its default handler (ending the process) to
/// those events, so keep it until shutdown has finished.
pub struct Signals(Option<(CtrlC, CtrlBreak, CtrlClose)>);

impl Signals {
    pub fn listen() -> Self {
        if let (Ok(interrupt), Ok(break_key), Ok(close)) = (ctrl_c(), ctrl_break(), ctrl_close()) {
            Self(Some((interrupt, break_key, close)))
        } else {
            tracing::warn!("console stop signals unavailable");
            Self(None)
        }
    }

    /// Completes on the first event. Without a console (a scheduled task in
    /// session 0) it never completes; the process is then stopped from outside.
    pub async fn first(&mut self) {
        let Some((interrupt, break_key, close)) = &mut self.0 else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = break_key.recv() => {}
            _ = close.recv() => {}
        }
    }
}
