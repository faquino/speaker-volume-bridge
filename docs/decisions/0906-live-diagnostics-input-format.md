# ADR 0906: Read the speaker input format again while Diagnostics is shown

**Status:** Accepted (fork decision, 2026-11-19)

Fork ADRs are numbered from 0900 so they never collide with upstream records.

## Context

- **The input format is read only on request.** Diagnostics shows the speaker input format from
  DeviceProperties `GetZoneInfo` (`HTAudioIn`). The window reads it on a full refresh (at load, on
  focus, on a page change and after writes), on opening the technical details and after **Use TV
  audio**. No speaker event that the app subscribes to reports it.
- **The format follows the audio.** On the target PC the speaker shows PCM 2.0 while the computer
  plays, PCM 2.0 no audio as soon as playback stops, and No input about 10 minutes later. The
  tester watched the row while starting audio in another app. The settings window had no focus, so
  the row kept the format of its last refresh.
- **Each redraw reset the row.** Every full redraw of the window wrote "Unavailable" in the row, and
  only a full refresh wrote the format back. A redraw after `configuration-changed`, sent when
  another account saves or when the service stores a learned address (ADR 0905), left "Unavailable"
  until the next refresh.
- **The page is not told when Settings closes.** Closing Settings only hides the window
  (`src-tauri/src/lib.rs`). Hiding a window does not hide its webview (`WindowMessage::Hide` in
  `tauri-runtime-wry` sets only the native window's visibility), so the page cannot rely on its own
  visibility to know.

## Decision

In `ui/src/diagnostics-readings.ts` and `ui/src/main.ts`:
- **Periodic reading.** Diagnostics is read again while all of these hold:
  - the Diagnostics page is the active page;
  - the page is visible;
  - the native window is visible and not minimized. The window is asked through `isVisible` and
    `isMinimized`, which `core:default` allows.

  One reading runs at a time, 3 s (`DIAGNOSTICS_POLL_MS`) after the previous periodic reading
  ended. The pause is measured on the monotonic clock (`performance.now()`), so setting the system
  clock back does not stop the readings. The check rides the existing one-second status poll. Focus
  is not needed. If the window cannot be asked, no periodic reading starts. While Settings is closed
  or minimized, the window is still asked every 3 to 4 s whether it is shown; that sends nothing to
  the service or the speaker.
- **Ordering.** Every Diagnostics reading is numbered when it starts: full refresh, periodic,
  technical details, **Use TV audio**. The one that started last is shown, so an older reading that
  ends late cannot bring back an old format (`DiagnosticsReadings.accept`).
- **Technical details and redraws.** While the technical details are expanded, each reading shown
  also replaces their report. The newest format and report are kept, and every redraw draws them.
  Text is written only when it changed. WebKit replaces the text, and any selection in it, even
  when the same text is written again; Chromium, and so WebView2, keeps it.
- **Failures.** A failed periodic, full refresh or **Use TV audio** reading shows "Unavailable", as
  a failed full refresh already did. Before this change, a failed reading after **Use TV audio**
  kept the old text. A failed reading on opening the technical details still shows a notice and
  leaves the row, as before; the next periodic reading replaces it. A reading fails only when the
  command itself fails, for example when the service turns a request away. An unreachable speaker
  is a successful reading without a format, and so is the report a tray builds while the service
  cannot be reached.

## Consequences

- The row follows the speaker within about 4 s: the 3 s pause, up to 1 s until the next status poll
  tick, and the reading itself.
- While the page is shown, each periodic reading costs what any Diagnostics reading costs:
  - the speaker's device description from the stored address, plus `GetZoneInfo`, about every 3 to
    4 s;
  - with the speaker unreachable, up to 3 s waiting for the stored address and 2 s of discovery,
    then the 3 s pause.

  In machine-wide mode the request goes through the pipe as a read, and the service answers it.
- With Settings closed or minimized, or on another page, the window does not read Diagnostics on its
  own.
- When Settings is shown again, the row keeps the reading from before until a new one lands. That
  is usually 1 to 3 s, and at most about 4 s plus one reading:
  - the refresh on focus waits for speaker discovery, about 2 s;
  - the periodic reading starts 0 to 4 s after the window is shown.

  On the target PC the old format showed first and the current one within a few seconds.
- Windows does not report a window that other windows cover, that sits on another virtual desktop,
  or whose session is locked or switched away from. Such a window still counts as shown and keeps
  reading. On the target PC, with Settings left open on Diagnostics in both accounts, the service
  answers both, one reading each every 3 to 4 s.
- On Linux under Wayland, a minimized window is not reported as minimized, so it keeps reading too.
  The fork builds only for Windows.
- **Not changed:** the five-second backup refresh of speaker settings keeps its own check of the
  page's visibility. Closing Settings does not change that visibility (see Context), so it probably
  keeps reading the speaker settings while Settings is closed, as upstream does.
- **Not changed:** with the technical details expanded, every redraw of the window still reads
  Diagnostics once, also while Settings is closed. The details are drawn open, which reports a
  toggle, and the toggle reads them, as upstream does. While Settings is closed, a redraw comes from
  a change saved in the other account, a learned speaker address or an update check.

**Tests:**
- `ui/src/diagnostics-readings.test.mjs`: ordering, one periodic reading at a time, the pause after
  each, and no periodic reading while the page is not shown.
- `ui/tests/diagnostics-refresh.spec.ts`, on each platform's styling:
  - a format change shows without focus;
  - the expanded technical details follow it too;
  - a redraw after `configuration-changed` keeps the format;
  - with the native window hidden, Diagnostics is not read for 5 s, and once the window is shown
    again it is read again.
- The browser tests were run against the code without this change, and all of them failed. The
  hidden-window test also failed with only the window check removed.

**Upstream-file hooks:**
- `ui/src/main.ts`:
  - the import and the kept reading (`diagnosticsReadings`, `audioInputText`, `diagnosticPayload`);
  - the Diagnostics template draws the kept format and report;
  - `pollDiagnostics` in the `startStatusPolling` interval;
  - `refreshAudioInputFormat`, `refreshDiagnostics` and `refreshAllSettings` show their reading
    through `showDiagnostics`;
  - the new `pollDiagnostics`, `settingsWindowShown` and `showDiagnostics`.
- `ui/src/demo-backend.ts`: `preview_set_input_format` and `preview_diagnostics_reads`.
- `ui/src/preview.ts`: the native window's visibility (`plugin:window|is_visible`,
  `plugin:window|is_minimized`) and `preview_set_window_visible`.
