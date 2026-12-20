# Contract between the areas

Rust edition 2024, crate `alo_lib`. Every area exposes exactly this (more is fine). Blocking calls are
fine inside an area's own threads; anything the controller calls must return quickly or be documented
as blocking (the controller calls blocking things from worker threads, never from its event loop).
Shared helpers: `crate::paths`, `crate::words` (t, tn, tf, fill, setting, has_chinese, set_language).

## system area

```rust
// config.rs  — %APPDATA%\Alo\config.json, every field from controller.md §3 with serde defaults,
// unknown fields kept (serde flatten into `extra: Map`), migrations run in load().
pub struct Config { pub person_name: String, pub helper_name: String, pub language: String, pub font_size: u32,
   pub help_key: String, pub voice_input: bool, pub wake_word: bool, pub chimes: bool, pub alo_volume: f32,
   pub speech_speed: f32, pub end_pause: f32, pub interrupt: bool, pub auto_volume: bool, pub sentence_gap: f32,
   pub quiet_hours: String, pub night_quieter: bool, pub tts_voice: String, pub tts_voice_zh: String,
   pub mic_device: String, pub speaker_device: String, pub speech_ratio: f32, pub wake_aliases: Vec<String>,
   pub voice_setup_last: String, /* …all other fields in the spec… */ }
pub fn load() -> Config;                 // never panics: corrupt file → defaults (+ keep a .bad copy)
pub fn save(c: &Config) -> anyhow::Result<()>;   // atomic write (tmp + rename)
impl Config { pub fn apply_server(&mut self, v: &serde_json::Value); pub fn to_json(&self) -> serde_json::Value;
              pub fn set_json(&mut self, key: &str, v: &serde_json::Value) -> bool; }
pub fn in_hours(window: &str, now: chrono::NaiveTime) -> bool;

// logging.rs
pub fn init();                           // helper-debug.log (rotating 2 MB × 3) + stderr in debug; `log` macros
// logbook.rs  — same file format as Python (DPAPI-encrypted lines + state.json)
pub struct Logbook; impl Logbook { pub fn open() -> Self; pub fn add(&self, kind: &str, data: serde_json::Value);
  pub fn entries(&self, since: chrono::DateTime<chrono::Local>) -> Vec<serde_json::Value>;
  pub fn get_state(&self, k: &str) -> Option<serde_json::Value>; pub fn set_state(&self, k: &str, v: serde_json::Value);
  pub fn prune(&self, keep_days: u32) -> usize; }   // Logbook: Send + Sync (internally locked)

// win/mod.rs (Windows-only bodies; non-Windows stubs compile)
pub mod dpapi { pub fn protect(b: &[u8]) -> anyhow::Result<Vec<u8>>; pub fn unprotect(b: &[u8]) -> anyhow::Result<Vec<u8>>; }
pub mod volume { // all COM on ONE dedicated thread; callers block ≤ 5 s
  pub fn sound_state(mic: bool) -> Option<(bool /*muted*/, f32)>; pub fn fix_sound(mic: bool, at_least: f32) -> bool; }
pub mod keepalive { pub fn ensure(exe: &std::path::Path); }   // Task Scheduler task as in the spec
pub mod crash { pub fn install(); }      // panic hook → crash.log with backtrace; SetUnhandledExceptionFilter → crash.dmp + crash.log line
pub mod window { pub fn exclude_from_capture(hwnd: isize) -> bool; pub fn no_activate(hwnd: isize);
                 pub fn work_area_at(x: i32, y: i32) -> (i32, i32, i32, i32); }
pub fn windows_language() -> &'static str;  // "zh" | "en"

// remote.rs — the worker contract (controller.md §4–5). Async (reqwest), token via DPAPI, same token file.
pub struct Remote; impl Remote {
  pub fn current() -> Option<std::sync::Arc<Remote>>; pub fn server_url() -> String;
  pub async fn register(...) ; pub async fn device_config(&self) -> anyhow::Result<serde_json::Value>;
  pub async fn patch_settings(&self, v: serde_json::Value) -> anyhow::Result<()>;
  pub async fn report(&self, kind: &str, data: serde_json::Value) -> anyhow::Result<()>;
  pub async fn notify(&self, subject: &str, text: &str, kind: &str) -> anyhow::Result<()>;
  pub fn token(&self) -> String;  pub fn forget_token(); }
// live.rs — WebSocket with reconnect/backoff; messages arrive on a channel
pub fn start_live(remote: Arc<Remote>) -> crossbeam_channel::Receiver<serde_json::Value>;
// updater.rs
pub fn current_version() -> String; pub async fn check() -> Option<Update>; pub fn install(u: Update) -> anyhow::Result<()>;
// hotkey.rs — polled lone-key help key (rctrl default), F8/F9 hook keys, "off"
pub struct HelpKey; impl HelpKey { pub fn new(on_tap: impl Fn()+Send+Sync+'static, on_hold_start: …, on_hold_end: …) -> Self;
   pub fn set(&self, key: &str); }
// selftest.rs — checks from §13, each returns (name, ok, detail) so the UI can show them
```

## voice area

```rust
// audio/mod.rs
pub struct Ear;   // one mic stream; Arc<Ear>
impl Ear { pub fn start(choice: impl Fn() -> String + Send + Sync + 'static) -> Arc<Ear>;
  pub fn state(&self) -> MicState /* Starting|Ok|Silent|NoMicrophone */; pub fn level(&self) -> f32; // 0..1 for the face ring
  pub fn rms(&self) -> f32;  // raw rms of the chosen channel, for the pill bars
  pub fn device_name(&self) -> Option<String>; pub fn device_names(&self) -> Vec<String>;
  pub fn switch_now(&self); pub fn on_state_change(&self, f: impl Fn(MicState) + Send + Sync + 'static);
  pub fn set_echo(&self, e: Option<Arc<EchoCanceller>>); pub fn set_quiet(&self, f: …); }
pub fn list_outputs() -> Vec<String>;
pub fn chime(kind: &str /*listening|heard|missed*/, volume: f32, device: &str) -> f32; // seconds; non-blocking

// voice/mod.rs
pub struct Speaker; impl Speaker { pub fn new(voice_en: &str, voice_zh: &str) -> Arc<Speaker>;
  pub fn say(&self, text: &str); pub fn say_wait(&self, text: &str); pub fn warm(&self, texts: &[String]);
  pub fn stop(&self); pub fn idle(&self) -> bool; pub fn wait(&self, timeout: Duration) -> bool;
  pub fn wait_quiet(&self, timeout: Duration); pub fn said_lately(&self) -> String;
  pub fn set(&self, speed: f32, gap: f32, volume: f32, device: &str); pub fn set_voices(&self, en: &str, zh: &str);
  pub fn set_duck(&self, d: f32); pub fn duck(&self) -> f32; pub fn set_echo(&self, e: Option<Arc<EchoCanceller>>);
  pub fn on_sentence(&self, f: impl Fn(String) + Send + Sync + 'static); }
pub struct Listener; impl Listener { pub fn new(ear: Arc<Ear>, language: &str) -> Arc<Listener>; // loads models on its own thread
  pub fn ready(&self) -> bool; pub fn set_language(&self, lang: &str); pub fn last_language(&self) -> Option<String>;
  pub fn last_confidence(&self) -> f32; pub fn set_end_pause(&self, s: f32);
  /// blocking; called from a worker thread
  pub fn listen_once(&self, opts: ListenOpts) -> Option<String>;
  pub fn transcribe(&self, audio: &[f32], language: Option<&str>) -> Option<String>; }
pub struct ListenOpts { pub timeout: f32, pub phrase_limit: f32, pub live: Option<Box<dyn Fn(String)+Send+Sync>>,
  pub until: Option<Box<dyn Fn()->bool+Send+Sync>>, pub finish: Option<Box<dyn Fn()->bool+Send+Sync>>,
  pub end_pause: Option<f32>, pub cancelled: Option<Box<dyn Fn()->bool+Send+Sync>> }
pub struct WakeWatcher; // KWS + verify; WakeWatcher::start(listener, ear, on_wake: Fn(String rest), can_listen: Fn()->bool) ; .stop()
pub struct StopWatcher; // StopWatcher::start(listener, ear, on_stop, busy, alo_said, on_interrupt, can_interrupt) ; .stop()
pub fn set_aliases(a: &[String]); pub fn find_wake(text: &str) -> (bool, String);
pub fn is_question(text: &str) -> bool; pub fn interpret_yes_no(text: &str) -> Option<bool>;
pub struct EchoCanceller;
// voice/setup.rs — the voice setup worker: VoiceSetup::run(ear, listener, speaker, cfg snapshot, ui: impl SetupUi) -> SetupResult
```

## ai area

```rust
pub trait SessionUi: Send + Sync {        // implemented by the controller
  fn status(&self, text: &str); fn answer_so_far(&self, text: &str); fn notice(&self, text: &str);
  fn show_pointers(&self, points: Vec<Pointer>); fn clear_pointers(&self);
  fn confirm(&self, description: &str, allow_voice: bool) -> bool;   // blocks the session ≤ 100 s, returns early on cancel
  fn acting(&self, at: Option<(i32, i32)>); fn done_acting(&self); fn move_alo(&self, where_: &str);
  fn speak(&self, text: &str); fn speaker_idle(&self) -> bool; }
pub struct HelpSession; impl HelpSession {
  pub fn new(cfg: Config, logbook: Arc<Logbook>, ui: Arc<dyn SessionUi>, by_voice: bool) -> Arc<Self>;
  pub fn run(&self, question: &str) -> SessionOutcome;   // blocking, on a worker thread
  pub fn cancel(&self); pub fn cancelled(&self) -> bool; pub fn set_preshot(&self, s: screen::Shot); }
pub enum SessionOutcome { Answer(String), Error(String /*already a words key's text*/), Cancelled }
pub mod screen { pub struct Shot; pub fn capture(max_edge: u32, max_tokens: u32) -> anyhow::Result<Shot>; } // one at a time
pub mod scanner { pub struct ScamScanner; /* start(cfg_getter, logbook, on_warning, on_cover, is_busy, is_covered); stop; set_enabled */ }
pub mod scam_cover { pub fn close_scam_page() -> bool; }
pub mod offline { pub fn online() -> bool; pub fn offline_answer(q: &str) -> Option<String>; }
pub mod alerts { pub async fn notify(...); }
pub fn weekly_summary(cfg: &Config, entries: &[serde_json::Value]) -> anyhow::Result<String>;
```

## UI (Svelte) ⇄ core (Rust)

Windows (labels): `face`, `panel`, `pill`, `cover`, `settings`, `tour`, `pointers`, `waiting`.
Each window loads `/<label>` and calls `invoke("ui_ready", {label})` when mounted; the core then sends
that window's full current state (so a reload never shows stale UI). State events are whole snapshots
(not deltas), named `state:<label>`:

```ts
// state:face
{ state: "idle"|"listening"|"thinking"|"talking"|"missed", mode: "idle"|"done"|"speaking"|"busy",
  level: number /*0..1*/, hideShown: boolean, lang: "en"|"zh", fontSize: number, holding: boolean, acting: boolean }
// state:panel   (visible=false hides the window)
{ visible: boolean, status: string, heard: string, text: string, highlight: string, typing: boolean,
  helper: string, canRepeat: boolean, lang, fontSize,
  confirm?: { description: string, allowVoice: boolean } , warning?: { title: string, text: string } }
// state:pill
{ state: "off"|"listen"|"hold"|"think", lang, fontSize }
// level:pill   ~30/s while listening: { rms: number }
// state:cover   { visible: boolean, lang, fontSize, helper: string }
// state:pointers { points: {x,y,label}[] }   (physical px)
// state:settings { config: object, devices: { mics: string[], speakers: string[], using_mic: string }, version: string,
//                  selftest?: {name,ok,detail}[], setup?: SetupState, lastSetup: string, paired: boolean }
// state:waiting  { code: string, url: string, lang, fontSize }
```

Commands (`invoke(name, args)`):
`ui_ready{label}`, `face_click`, `face_hold_start`, `face_hold_end`, `face_menu{x,y}`, `face_moved{x,y}`
(after a drag; core saves the spot), `hide_hour`, `finish_talking`, `stop_now`, `ask_text{text}`,
`repeat`, `call_helper`, `panel_close`, `panel_moved{dx,dy}`, `confirm_answer{yes}`, `warning_ack`,
`cover_close_page`, `cover_call_helper`, `cover_dismiss`, `open_settings{page?}`, `set_settings{values}`,
`settings_action{name}` (find_mic | test_voice | restart | check_updates | self_test | voice_setup_start |
voice_setup_stop | voice_setup_try | move_home{where}), `tour_done`, `resize_self{w,h}` is NOT allowed:
windows have fixed sizes chosen by the core (`windows.rs`), computed from font size.

The face window never takes focus; the pill and pointers ignore the cursor except the pill's chip.
