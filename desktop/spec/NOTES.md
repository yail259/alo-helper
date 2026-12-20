# Port notes

## system

Deviations from contract.md / controller.md (also documented at the top of each file):
- `remote`: calls return `Result<_, RemoteError>` (std error; `?` into anyhow works). `RemoteError::Unauthorized`
  = HTTP 401 (start pairing again); `.status()`, `.is_network()`. `register(&self)` saves the token itself and
  returns `Registration { token, match_code }`. `Remote::current()` is None while unpaired; use
  `Remote::current_any()` / `Remote::from_saved()` + `Remote::set_current()` for the pairing flow.
  `Remote::server_url()` = current Remote's, else server.json / HELPER_SERVER_URL, else saved config, else
  `https://alo.blueprintlab.workers.dev`. Extra: `alert() -> bool`, `activity()`, `decide()`, `claude_base_url()`,
  `remote::block_on(fut)` for worker threads (safe inside a runtime too).
- Bug 10 (core): use `Remote::save_settings(body) -> Value` (server answer `{ok, settings}`) and clear
  `cfg.help_key_push` when `settings.help_key == cfg.help_key`.
- `config`: `apply_server`/`set_json` type-check values (Python assigned as-is). `load()` never panics: corrupt
  file -> `config.json.bad` + defaults; atomic save. `config::bundled_server_url()`, `Config::pc_editable_of()`.
- `live`: also `live::start(remote) -> LiveLink { messages, stop() }`. Bug 9 partly fixed here: a 403/401 on the
  WebSocket upgrade checks `/api/device/config`; a 401 there also yields `{"type":"revoked"}`.
- `updater`: `check()` returns the pending update if one is downloaded; checks never overlap (bug 5);
  `check_now()` for the family command; `start(is_busy, on_installing)` runs the 3 min / 6 h / 60 s schedule.
  Bug 4: `is_busy` must NOT include quiet hours or pause (session, listening, speaking, voice setup, a card on
  screen only). Off in debug builds unless `ALO_UPDATE_DEV=1`. Installer args: latest.json `update.args`
  (with `{log}`) if present, `.msi` -> msiexec /qn, else Inno flags. **Needs a decision**: which installer the
  Tauri build ships (Inno like before, or Tauri NSIS which wants `/S`: then publish `"args": ["/S"]`).
- `selftest`: `run(cfg, mic: Option<&dyn MicProbe>, voice_ready: bool, outputs: Vec<String>) -> Vec<Check>` (the
  audio/voice types didn't exist yet). Core: `impl selftest::MicProbe for audio::Ear` (device_name, silent,
  background) and pass `audio::list_outputs()`. `Check { name, key, ok, detail }`; `report(&[Check])`.
  Blocking (server check up to 20 s): call from a worker thread.
- `win`: `keepalive::ensure` returns bool; `window::work_area_at` returns (left, top, width, height);
  `keepalive::should_start()` for `--keep-alive`; `hold_running_mutex()` (hold `Local\AloRunning` so the old
  Python keep-alive task never starts the Python copy); `set_startup`, `seconds_since_input`, `computer_name`,
  `window::protect_all`. `stop_old_python_alo()` runs PowerShell (blocking ~1-2 s): call from a thread.
- `logging::init()` then `win::crash::install()` (in that order, so last run's crash.log lands in the log).
- `hotkey`: a registered key that is taken falls back to polling; `set` with the same key retries if the thread
  died (bug 17). `HelpKey::key()`, `stop()`.
- Windows features appended: Win32_System_Registry, Win32_Globalization.

## ai

Public API (desktop/src-tauri/src/ai/, everything in contract.md plus the coordinator's additions):
- `SessionUi` (exact method list from the coordinator; no before/after-capture hooks). `Pointer { x: f64, y: f64, label }`.
- `HelpSession::new(cfg, Arc<Logbook>, Arc<dyn SessionUi>, by_voice) -> Arc<Self>`; `run(&self, q) -> SessionOutcome`
  (blocking, worker thread); `cancel()`, `cancelled()`, `set_preshot(Shot)`, `answer_spoken()`.
  `SessionOutcome { Answer, Error(final text), Offline, Cancelled }`. Error already notified the family
  (`Helper error`) where ai.md 0.7 says. `Offline` = connection error/timeout: controller runs `offline::diagnose`.
  Tests/other uses: `HelpSession::with_parts(SessionParts { settings, notebook, ui, by_voice, client, auth, hooks })`.
- `screen::{Shot (Clone+Send+Sync, cheap clone), capture(max_edge, max_tokens), MAX_EDGE, MAX_TOKENS, FULL_*, SCAN_*,
  resized_size, changed, from_image, round_half_even}`. Captures serialised by a global Mutex.
- `scanner::ScamScanner::start(cfg_fn, logbook, on_warning, on_cover, is_busy, is_covered)` (starts its thread),
  `set_enabled(bool)`, `enabled()`, `cover_closed()`, `stop()`, `check_once()`. NOTE: dropping the ScamScanner
  stops it, so keep it alive for the app's lifetime.
- `scam_cover::{close_scam_page() -> bool (blocking), cover_text(key, lang, helper), is_browser_title}`.
- `alerts::{notify(&Config, title, msg, urgent, kind) async -> bool, notify_bg(&Config, title, msg, kind),
  notify_blocking(Option<&WorkerAuth>, ...), activity_blocking, decide_blocking}`.
- `offline::{online(server_url) (3 s, blocking), diagnose(server_url) -> &'static str, diagnose_with(url, reconnect,
  stop_fn), offline_answer(q) -> Option<String>, wait_for_internet(url, stop_fn) -> Option<Duration>, wifi_state,
  known_networks}`.
- `weekly_summary(&Config, &[Value]) -> Result<String>` (blocking).
- `client::{ClaudeClient, ApiError, SseParser, MessageBuilder, runtime(), block(fut)}`, `safety::check`,
  `actions::execute`, `prompts::*` (all prompt text verbatim).

Design / dependencies:
- Config is read through `Config::to_json()` into `settings::AiSettings` (defaults for missing keys), so the area
  doesn't depend on Config's field types. Server URL + token come from `remote::Remote::{current, server_url,
  token}` via `settings::WorkerAuth` (Debug hides the token; nothing logs it). The area has its own 2-thread tokio
  runtime; `client::block` is safe from any thread. Worker calls (alert/activity/decide) are done in-area with the
  same request shape as Python (could switch to Remote's equivalents later; no behaviour difference).
- Client: POST `{server}/claude/v1/messages`, `x-api-key: <token>`, `anthropic-version: 2023-06-01`,
  `User-Agent: Alo/1.0 (Windows helper)`, `anthropic-beta: server-side-fallback-2026-07-01` + body
  `"fallbacks":"default"` for opus/sonnet/fable. Connect timeout 15 s, whole request 120 s, 2 retries (0.5 s
  doubling, honours retry-after <= 20 s) on connection errors, 408/409/429/5xx/529 and SSE overloaded errors before
  any content arrived. The daily-cap 429 is not retried (ai.md bug 12).

Bugs fixed (ai.md §11 numbering) and deliberate deviations:
- 1: "can't help" is now spoken (answer_spoken reset). Same reset for no_idea / too_many / errors.
- Cancel (§10, the 100 s hang): Stop interrupts the stream (HTTP dropped), a pending confirm (the session stops
  waiting at once; SessionUi::confirm runs on a helper thread, so the controller should close the confirm card on
  Stop), waits, glides, typing and settle sleeps. Tests prove < 1 s.
- 6: point_at with a point missing x/y skips it (error only if none are usable) instead of a KeyError.
- 7: a cancelled question is logged as `question_done` with answer `stopped_say` (activity not sent).
- 8: scan on/off applies live: `set_enabled` plus the config's `scan_enabled` re-read every round (cfg_fn).
- 10: decision-model fallback uses `main_model` (if it is a claude- model) instead of hard-coded Haiku.
- 11: a failed scan forgets `_last`, so the same screen is re-checked next round.
- 12: cap 429 not retried. 13: notes are read once per session, so `remember` no longer breaks the prompt cache
  mid-session (the model already knows the note it just saved).
- 17: `offline::diagnose_with` takes a stop callback; `wait_for_internet` too.
- Assistant turns are sent back unchanged except empty text blocks and null fields are dropped (the API rejects
  empty text blocks). Unknown block types round-trip.
- Not changed: 2 (expert isn't told about a refusal), 3 (escalation counts steps), 5 (red circle wording kept).
- Actions: pyautogui pauses (0.3 s) and fail-safe corners kept; scroll sends the raw wheel delta (amount*100) via
  SendInput like pyautogui; "+"/"-" (plus/minus) use the =/+ and -/_ virtual keys so ctrl+plus zooms; letters
  and digits use virtual keys; non-ASCII text is pasted and her clipboard restored; mouse moves use enigo absolute
  coordinates on the primary monitor (the only one captured).
- Thumbs for change detection use CatmullRom on the full-res grey image (Pillow BICUBIC equivalent).
- Weekly summary lines use serde_json compact JSON (Python used `", "`/`": "` separators): model-facing only.
- Needs from core: windows excluded from capture via SetWindowDisplayAffinity (the scanner never hides windows);
  on Stop, close any open confirm card; keep the ScamScanner alive; on `Offline` run diagnose + wait_for_internet
  (controller.md 2.10).

## ui

Svelte side (`desktop/src/**`). One route per window label: `/face /panel /pill /cover /settings /tour
/pointers /waiting`, plus `/gallery` (browser-only contact sheet) and `/` (index). Bridge: `src/lib/bridge.ts`
(listens to `state:<label>` and `level:<label>` BEFORE calling `ui_ready{label}`; the page stays invisible
(`html.booting`) until the first snapshot is rendered with its fonts loaded, so the first paint is final).

### Window sizes (CSS px = logical px; multiply by the scale factor for physical)

Formulas live in `src/lib/sizes.ts` (`windowSize(label, fs)`); every window lays itself out to fill
whatever size it gets, so these only need to be big enough. fs = `cfg.font_size`; checked with
`window.aloCheck()` on `/gallery` at 14/18/22/30/40 in both languages: nothing clips.

| fs | face | panel | pill | tour | settings | waiting (inner) |
|---|---|---|---|---|---|---|
| 14 | 136 × 149 | 548 × 432 | 621 × 94 | 612 × 390 | 1000 × 760 | 560 × 353 |
| 18 | 146 × 157 | 548 × 432 | 621 × 94 | 612 × 390 | 1000 × 760 | 560 × 391 |
| 22 | 173 × 170 | 570 × 490 | 699 × 106 | 612 × 434 | 1000 × 760 | 560 × 429 |
| 26 | 200 × 196 | 654 × 558 | 777 × 118 | 652 × 478 | 1040 × 780 | 560 × 467 |
| 30 | 227 × 222 | 738 × 626 | 855 × 130 | 732 × 522 | 1120 × 840 | 560 × 505 |
| 40 | 294 × 286 | 888 × 796 | 855 × 130 | 732 × 522 | 1120 × 840 | 720 × 600 |

- **face**: `facePx = max(104, 5·fs)`, `pillH = round(2.1·(fs+2))`, `pillW = ceil(4.6·(fs+2)) + pillH`,
  `w = max(facePx + 32, pillW + 12)`, `h = 16 + floor(0.86·facePx) + pillH + 10`. (16 px top / 16 px side
  room so the listening ring at full voice is not clipped, a change from ui.md §3.1.) The face is centred
  horizontally at top 16. `HAND_TIP` = `((w − facePx)/2 + 0.78·facePx, 16 + 0.26·facePx)`.
- **panel** (answer, confirm and scam warning share it): `textW = clamp(round(21·fs), 440, 780)`;
  card `textW + 56` × `clamp(round(17·fs) + 64, 380, 760)`; window = card + margins 26 L/R, 16 top, 36 bottom.
  For `place_beside` the visible card = window inset 26/16/26/36 (as in ui.md §12).
- **pill**: `f = clamp(fs, 18, 30)`; window `(round(19.5·f) + 270) × (3·f + 40)`; the pill is centred in it
  and has ONE width for listen/hold/think (widest word and chip stacked). Place the window centred on Alo's
  screen's work area, bottom 36 px above it (same as Python); no re-placing between states.
- **tour**: `f = clamp(fs, 18, 30)`, `textW = max(480, 20·f)`; window `(textW + 132) × (round(11·f) + 192)`.
- **settings**: `f = clamp(fs, 17, 28)`; window `max(1000, 40·f) × max(760, 30·f)`, fixed (not resizable).
  Computed when it opens; a text-size change while open reflows in place (no resize).
- **waiting**: framed, inner `max(560, round(18·fs)) × (round(9.5·fs) + 220)`, not resizable.
- **cover**: the virtual desktop. **pointers**: the primary screen.

### Per window: transparency, focus, clicks

| label | transparent | focus | clicks |
|---|---|---|---|
| face | yes | never (no-activate) | whole window; `hit_rects` sends the face square + pill if you want to pass clicks through the corners |
| panel | yes (card draws its own shadow in the margin) | shown without activating; must accept activation when she clicks the input; Esc handled in the page | normal |
| pill | yes | never | click-through except the chip: page sends `hit_rects{label:"pill", rects:[chip]}` (CSS px, window-relative; `[]` in hold) whenever it changes; the core polls the cursor and toggles `set_ignore_cursor_events` |
| cover | no (draws the 92 % sheet) | never; ignores keys | normal |
| pointers | yes | never | fully click-through |
| tour | yes | activate on show (keys: Enter/→ next, Esc skip) | normal |
| settings, waiting | no (framed) | normal | normal |

Exclude from capture as ui.md §11 says, **plus the pill** (§21 #9: the AI must not see "Thinking").
Capability needed: `core:window:allow-start-dragging` (face and panel drag), `core:event:default`,
`core:window:allow-outer-position`/`allow-on-moved` not needed (the core notices moves itself).

### Contract additions/changes the UI relies on (all optional fields; old snapshots still render)

- `invoke("hit_rects", {label, rects: [{x,y,w,h}]})` — new command, CSS px relative to the window.
- `state:face.visible?: boolean` — false fades the face out (180 ms); hide the native window ~200 ms later
  (fixes §21 #16, pause/unpause pop). Same for `state:panel.visible` and `state:cover.visible`: send the
  snapshot first, then show/hide the native window, so it never flashes stale content.
- `state:face.earOn?: boolean` — accepted, not drawn yet (§21 #15 left open: no design agreed).
- `state:face.level` must already be normalised 0..1 (dB mapping, §21 #3); the page smooths it.
- `state:cover.primary?: {x,y,w,h}` — the primary screen inside the cover window (CSS px); content centres
  there. Default: the whole window.
- `state:pointers.fontSize?: number` for the label size (default 22).
- `state:tour {lang, fontSize, step?}`; `tour_done{wantSetup}` as the coordinator specified.
- `state:waiting.error?: boolean` → shows `no_internet_yet` instead of `getting_ready`.
- `state:settings` extra fields read: `lang`, `fontSize`, `helper` (for "Only {helper} can change these"),
  `page?` (also `settings:page` event), `mic?: "ok"|"silent"|"no_microphone"|"starting"` (status dot + text),
  `hearTest?: {phase: "listening"|"partial"|"heard"|"nothing", text}` (the Test chip), `selftestRunning?`,
  `checkingUpdates?`. `selftest` names are keys of `selftest.W` (`mic`, `hearing`, …, `version`); details are
  shown under every row (plain text, already localised).
- `level:settings {rms}` ~20/s while Settings is open: the microphone level line (dB mapping in the page).
- Voice setup: the sheet opens on `settings:voice_setup` (true), on any `state:setup`, or when she presses
  "Set up my voice" (then it shows a local ready screen until a `state:setup` arrives). `state:setup` is
  rendered generically: `{title, eyebrow?, line?, phrase?, alt?, rings: ("wait"|"listen"|"hit"|"miss")[],
  heard: {ok, text}[] (text already formatted, e.g. "Heard: “Hey Alo”"), tips?, face, buttons:
  "ready"|"busy"|"done"|"done_ok", quiet: 0..1|null, meter: 0..1|null, nod?: number}` — bump `nod` to play the
  success nod. Heard lines sit beside each try's ring (fixes §21 #8). Buttons: Start / Try again →
  `voice_setup_start`, Try it now → `voice_setup_try`, Stop → `voice_setup_stop`, Close (and Esc) →
  `voice_setup_stop` then the sheet closes.
- `settings_action{name, args?}` names used: `find_mic`, `test_hear` (new: the 6 s hearing test),
  `test_voice` (Play a test sound, and preview after a speed/volume slider is released), `restart`,
  `check_updates`, `self_test`, `copy_details` (new: core builds the report and puts it on the clipboard),
  `tour`, `move_home` (args `{where}`, 8 spots), `voice_setup_start|try|stop`.
- `set_settings{values}`: one key per change (Reset sends the page's defaults in one call). Text size is
  sent on slider release; the Settings page itself reflows 450 ms later.
- `open_typing` is sent when "Ask another" (or the heard ✎ line) opens the typing row; the row also opens
  when `state:panel.typing` is true. `ask_text{text}` on Enter / Ask.
- `face_menu{x,y}`: physical screen px (screenX × devicePixelRatio). `face_moved{}` / `panel_moved{}` with no
  args, sent 350 ms after the window stops moving following a page-started drag.
- `face_click`, `face_hold_start` (450 ms, no 8 px move), `face_hold_end` (release or lost capture),
  `hide_hour` (the ×), middle button drags.

### Spec deviations (deliberate, to meet the owner's rules)

- Panel never resizes: long answers scroll inside with a soft fade at the bottom; the spoken sentence
  (`highlight`) is scrolled into view. Header keeps a one-line minimum so short states don't shift.
- Face label pill has one width (widest of Ask Alo/Stop/Done in both languages) and cross-fades text and colour.
- Card faces scale `max(64, 2.4·fs)` and use a crop that keeps the sound arcs (§21 #4).
- Voice setup title uses 1.7·fs (not 2·fs) and sits beside the face, so the sheet fits Settings at fs 28.
- Settings: SVG nav icons (§21 #5); section names drawn as eyebrows (§21 #6); quiet-hours times always shown,
  dimmed when off (no row growth); self-test rows pre-drawn; "where Alo sits" hover is paper, not amber
  (§21 #10); the lock note uses an SVG lock, not an emoji. About also has "Show me how Alo works".
- Scam cover headline in the display serif (§21 #12). Blink jitters 3–6 s (§21 #19). Tour steps soften (§21 #17).
- Tour buttons keep the width of their widest label (so "Next" is as wide as "Yes, set up my voice").
- Right-click menu and tray menu are native (core), so §21 #11/#18 are the core's call: offer the same 8 spots
  as Settings in "Move Alo" if possible.

## voice

Files: `src-tauri/src/audio/{mod,devices,dsp,play,aec}.rs`, `src-tauri/src/voice/{mod,text,models,listener,speaker,wake,setup}.rs`.
Crates added (area: voice): `fancy-regex` (lookaheads in the wake regexes), `realfft` (echo canceller).

Public API (contract.md + the coordinator's additions):
- `audio::Ear::start(choice) -> Arc<Ear>`; `state() -> MicState {Starting, Ok, Silent, NoMicrophone}` (Debug, Clone,
  Copy, PartialEq, Serialize; `.as_str()` gives the Python names), `level()` 0..1, `rms()`, `floor()`, `channel()`,
  `device_name()`, `device_names()`, `switch_now()`, `on_state_change(f)`, `set_echo(Option<Arc<EchoCanceller>>)`,
  `set_quiet(f)`, `set_speech_ratio(r)` (clamped 1.8..3.5), `talk_over_recent(secs) -> bool`, `voice_ago()`,
  `subscribe() -> Receiver<Arc<Frame>>` (bounded 400, dropped when full; drop the receiver to unsubscribe),
  `record_phrase(RecordOpts) -> Option<Vec<f32>>` (blocking), `stop()`. `Ear::offline()` + `feed()` for tests.
- `audio::{list_outputs, chime(kind, volume, device) -> f32 secs (non-blocking), now()}`,
  `audio::play::{OutStream, play_blocking}`, `audio::EchoCanceller::new()` (also re-exported as `voice::EchoCanceller`).
- `voice::Speaker::new(en, zh) -> Arc<Speaker>`: `say, say_wait, warm(&[String]), stop, idle, wait(Duration) -> bool,
  wait_quiet(Duration), quiet_for() -> Duration, said_lately, set(speed, gap, volume, device), set_voices,
  set_duck, duck, set_echo, on_sentence(f)`.
- `voice::Listener::new(ear, language) -> Arc<Listener>` (SenseVoice loads on thread "asr-load"): `ready()`,
  `wait_ready(Duration)`, `set_language(&Arc<Self>, lang)` (reloads the model in the background if it changed),
  `last_language()`, `last_confidence()`, `set_end_pause(s)`, `listen_once(ListenOpts) -> Option<String>`
  (blocking), `transcribe(audio, Option<lang>) -> Option<String>`, `transcribe_quick(audio)` (no side effects),
  `recognise(audio, lang) -> Option<Transcript{text, lang, confidence}>`.
- `voice::WakeWatcher::start(listener, ear, on_wake: Fn(String rest), can_listen: Fn() -> bool)`, `.stop()`;
  `voice::StopWatcher::start(listener, ear, on_stop, busy, alo_said, on_interrupt, can_interrupt)`, `.stop()`.
  Both also stop when dropped: keep them alive while wanted.
- `voice::{find_wake, set_aliases, is_question, interpret_yes_no, is_stop, echo_of}`; `voice::text::{unfinished,
  split_sentences, alias_from, gate_ratio, join_segments}`.
- `voice::setup::{SetupUi, run, try_now, cancel, SetupResult, Screen, initial_screen(cfg), last_setup_text(last, lang)}`.
  `run`/`try_now` are blocking (worker thread). `try_now` returns `Option<bool>` (None = cancelled). `run` returns
  None when cancelled or when there was no microphone (nothing to save). `SetupUi::chime` is expected to honour
  `cfg.chimes`/volume/device (the worker calls it for every chime); `say_and_wait` = speak then wait_quiet.

`state:setup` snapshot (`voice::setup::Screen`, serde JSON; matches what the ui notes above read):
`{ step: "ready"|"quiet"|"countdown"|"listen"|"hit"|"miss"|"done"|"try"|"try_result"|"no_mic", running: bool,
   lang, eyebrow, title, line, phrase, alt (""=hidden), quiet: 0..1|null, meter: 0..1|null (~10/s while shown),
   rings: ("wait"|"listen"|"hit"|"miss")[] (empty = hidden), heard: {ok, text}[] (text already formatted),
   tips (""=hidden), face: "idle"|"listening"|"worried", nod: number (bumped to play the nod),
   buttons: "ready"|"busy"|"done"|"done_ok" }`.

Behaviour changes vs audio.md (deliberate):
- Mic: cpal default host (WASAPI), device default format, all channels (≤ 8) resampled to 16 kHz (rubato).
  Stream errors / device gone / 3 s with no data -> rebuild (1 s wait, re-pick); never panics. Routine re-check
  (auto mode, every 120 s when quiet) runs on thread "ear-watch" and probes devices WITHOUT stopping hearing;
  it switches only if a better-scoring device appeared (bug 11 fixed). A fixed (non-auto) dead mic still stays
  "silent" (bug 12 kept: it's her explicit choice).
- Voiced = Silero VAD (sherpa VoiceActivityDetector `detected()`, threshold 0.5, min speech 0.1 s, min silence
  0.15 s) on the 200 Hz high-passed, AGC-boosted channel AND louder than the room floor × (1 + (ratio−1)·0.1)
  (1.15× at the default ratio 2.5; Silero does the speech decision now, and the owner's H6 puts her speech barely
  above the room) and ≥ 0.0008. The AGC envelope uses the mean of the last 5 blocks so a knock doesn't mute it.
  The 200 Hz high-pass is new: on the owner's H6 it took Silero from 0 to 146 speech frames on "Hey Alo" with the
  room recording staying at 0 (room rumble lives below 200 Hz). One VAD instance per channel (+1 for the
  echo-cancelled copy when interrupt is on).
- `level()` now moves with her voice on quiet mics: (high-passed RMS − 1.5 × floor) × AGC gain / 0.08, fast attack,
  ~0.85/frame release (Python's was 0 unless voiced and floor-relative).
- Playback: one output stream per burst of sentences (reopened when the device setting changes / after 2 s
  idle), at most 80 ms queued, `stop()` also clears the device queue directly -> silence within one device
  period. Echo reference times = now + queued time (closer to when it is heard than Python's open time).
  `recent`/said_lately is updated when a sentence starts PLAYING (bug 8).
- listen_once: live partials run every 0.7 s whether or not `live` is given, so the UNFINISHED 1.8× rule
  works (bug 5). Hold-to-talk pre-roll quirk (bug 3) and O(n²) on_audio (bug 4) fixed (growing buffer).
- Voice setup room level = median raw RMS of the chosen channel over 3 s (bug 1).
- Whisper prompts / `_ECHO` filter / two-language wake pass are gone (SenseVoice). SenseVoice's per-stream
  `language` option has no effect in sherpa-onnx 2.0.4 (measured), so `transcribe(.., Some(lang))` uses the
  loaded model's language; last_language comes from the transcript (CJK -> zh) when SenseVoice says yue/ja/ko.
- Wake word (voice/wake.rs `WakeDetector`, one thread "wake"): KWS (single stream, boost 1.5, threshold 0.25,
  keyword variants from models/test/kws/keywords.txt, own streaming AGC on the raw chosen channel) is decoded only
  while the room is active (high-passed RMS > 2× floor or voiced, + 1 s hold, with 0.5 s of buffered input fed
  when activity starts). Speech segments: start = 4 of 8 voiced frames (1 s pre-roll; 2.5 s if KWS fired first),
  end = Listener end_pause of unvoiced frames or 10 s; the first 4 s go to SenseVoice (the whole phrase too when
  she kept talking, for the rest of the question). A KWS hit wakes unless the transcript is clearly other words
  (> 1 word, and > 3 words or no name-like sound). sherpa-onnx 2.0.4 exposes no keyword score, so there is no
  "very high score, skip the check" shortcut.
- find_wake regexes are ported byte-for-byte, but the wake path calls `text::find_wake_transcript`, which first maps
  SenseVoice's spellings onto them ("黑阿洛" -> 嘿, "HEY HELLO/HELLOW/HLLOW/HELO", "HE ELE", "HY ALLOW" -> "hey alo";
  hello/ok/oh only with the less common spellings so "oh hello there" stays quiet) and only accepts the
  Whisper-era Mandarin spellings (阿罗, 阿乐 …) after a greeting or before a question/request (怎么, 帮, 几, 吗 …):
  this cuts "阿罗他们家住在楼下" while keeping "阿乐怎么把字变大" (how SenseVoice writes quiet 阿洛).
  Voice setup uses the same transcript path.

Measured (release build, this PC; test files in models/test):
- Wake benchmark (`cargo test --release --lib wake_benchmark -- --ignored --nocapture`, 31 clips, clean+quiet,
  H6 recordings with 1.5 s of the same room first): combined recall 28/30 (English 10/10, Mandarin 18/18),
  false wakes 0/29. KWS alone 22/30 (English 4/10), 0/29; VAD+SenseVoice alone 28/30, 0/29.
  Python baseline: KWS nearly all Mandarin, English 2/10, H6 0/2, 1/29 false wakes.
  Still missed: both H6 recordings: SenseVoice writes her name as "阿我"/"阿婆" and "HE ELE/TY TIME" at that level
  (whole-file read-back is otherwise fine: "现在几点了", "HOW DO I MAKE THE WRITING BIGGER"); KWS never fires on
  them either. Voice setup aliases can't learn "阿我" without a greeting. Next steps if the live test agrees:
  more mic gain, or learn a no-greeting zh alias in setup, or custom KWS keywords from her own recordings.
- CPU idle (quiet room, 2-channel mic): Ear 15 ms/s (high-pass + AGC + Silero per channel) + KWS 10 ms/s ≈ 2.5 %
  of one core; KWS ungated would be ~45 ms/s while decoding. SenseVoice only on segments.
- SenseVoice (int8, 2 threads): 3 s clip in 220-260 ms; 12 s clip ~0.75 s. Model load ~2 s.
- Kokoro fp16 RTF: 1 thread 1.26, 2 threads 0.79-0.86, 4 threads 0.55-0.58. Speaker uses min(4, cores−1).
- TTS read-back through SenseVoice: "我已经帮你把字放大了。" -> "我已经帮你把字放大了" (exact; lexicon-zh, no
  misaki needed); "I have made the writing bigger for you." -> "HAVE MADE THE WRITING BIGGER FOR YOU".
- H6 recordings: Silero on the raw channel finds 0 speech frames; on the 200 Hz high-passed + AGC copy it finds
  100-117 (room: 17 of 400 frames, all rejected by SenseVoice).

Left undone / needs others:
- Live microphone, speaker, device hot-plug and echo canceller (talk-over) are untested on real hardware (wav
  tests only). Ducking stays the controller's 80 ms tick using `ear.talk_over_recent(0.6)` + `speaker.set_duck`.
- `Listener::transcribe(.., Some(lang))` can't force a language per call (sherpa ignores the stream option); a
  language change reloads the model (~2 s, background). One model in memory (~240 MB).
- Voice setup counts a try as heard from the transcript only (not KWS), like Python.
- Chimes don't feed the echo canceller (as in Python).
- Speaker `on_sentence` fires when a sentence starts playing; synthesis of sentence n+1 overlaps playback of n.
- core: `impl selftest::MicProbe for audio::Ear` (system notes) — `device_name()`, `state() == MicState::Silent`,
  `floor()` exist for it.
