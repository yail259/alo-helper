# Alo desktop (Tauri)

The PC app: a Rust core with Svelte windows. It replaced an earlier Python app (not in this
repository).

Why: the Python app crashed inside `ctypes` (Windows calls from several threads, no traceback),
froze its windows while Whisper ran, and was slow to start. In Rust the Windows calls are typed and
thread rules are checked when it builds; a panic is caught and logged; a native crash writes a dump.

## Layout

```
desktop/
  src/                 Svelte 5 (SvelteKit SPA): one route per window
    routes/face        Alo's face, label, hide ×  (small, transparent, always on top, never takes focus)
    routes/panel       the answer card, permission card and warnings
    routes/pill        the listening pill at the bottom of the screen
    routes/cover       the full-screen scam cover
    routes/settings    Settings (normal window), incl. voice setup and self-test
    routes/tour        first-launch tour
    lib/               design tokens, the face drawing, words (EN/中文), the bridge to Rust
  src-tauri/src/       the Rust core
    lib.rs             start-up, windows, tray, commands
    controller.rs      the state machine: idle → listening → thinking → talking, sessions, follow-ups
    config.rs          %APPDATA%\Alo\config.json (same file and fields as the Python app)
    audio.rs           microphone (cpal), channel choice, levels, playback, chimes
    voice.rs           sherpa-onnx: Silero VAD, wake word (KWS zh-en), speech-to-text, Kokoro voice
    ai.rs              the Claude agent loop through the worker, tools, safety rules
    screen.rs          screenshots (one at a time), scaling
    actions.rs         clicks and typing for her (enigo)
    scanner.rs         scam watch
    remote.rs          the worker: pairing, settings, reports, live WebSocket
    win.rs             Windows-only: DPAPI secrets, volume (one COM thread), keep-alive, crash dumps
    logbook.rs         sqlite log (same file as the Python app)
```

## Rules

- **Nothing blocks the screen.** Windows draw in WebView2; every model, network call and Windows
  call runs on its own thread or task, and talks to the windows by events.
- **One thread owns each native thing.** The microphone stream, the voice models, COM (volume),
  screenshots: each lives on one thread and is reached by a channel.
- **A crash leaves evidence.** Panics go to `crash.log` with a backtrace; a native fault writes
  `%APPDATA%\Alo\crash.dmp`.
- **Same files as the Python app.** Config, the device token, the logbook and the voice setup's
  learned words are read from the same places, so moving to this build keeps her setup.
- **Windows never change size while open** and labels never swap width: see `docs/BRAND.md`.

## Build

```powershell
cd desktop
pnpm install
pnpm tauri dev          # run with live reload
pnpm tauri build        # installer in src-tauri/target/release/bundle
```

Models (wake word, speech-to-text, the voice) are fetched by `scripts/models.ps1` into
`src-tauri/models` and bundled with the installer.
