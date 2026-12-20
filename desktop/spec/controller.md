# Alo desktop port: controller, plumbing and installer spec

Source of truth: `helper/main.py`, `hotkey.py`, `config.py`, `remote.py`, `live.py`, `updater.py`,
`winutil.py`, `keepalive.py`, `logbook.py`, `selftest.py`, `tray.py`, `tour.py`, `alerts.py`,
`offline.py`, `__main__.py`, `run_helper.pyw`; server `worker/src/index.ts`, `live.ts`, `util.ts`, `db.ts`;
`installer/Alo.iss`, `build.ps1`, `publish.py`, `setup_rustdesk.ps1`; `.github/workflows/build-windows.yml`.
Read on 14 Dec 2026. Everything below is what the Python does today, including its bugs (listed in section 15).

User-facing strings are referenced by `words.t` key (`words.py` is specced elsewhere). The English text is
given in brackets for the keys main.py uses, for orientation only. Strings that live outside words.py
(tray, tour, selftest, notification titles sent to the family, installer) are copied verbatim.

---

## 0. Process model and threading (read first)

- One process, Qt main ("screen") thread owns every window. Everything else runs on daemon threads and talks
  back to the UI thread via Qt signals (`Controller._show_answer` etc.). In Tauri: Rust core owns state and
  threads; UI updates go out as events to the Svelte webview.
- Shared mutable state (`session`, `listening`, `holding`, `follow_up_until`, `missed_until`, `paused_until`,
  `done_now`, `by_voice`, `preshot`, `last_answer*`) is read and written from several threads with **no locks**.
  The port should put it behind one mutex / actor (see bugs).
- Threads that exist in a normal run:
  | Thread | Owner | What |
  |---|---|---|
  | UI thread | Qt | timers below, all windows |
  | `tidy` | Controller init | log prune + keep-alive task, once |
  | `ui-watchdog` | UiWatchdog | 100 ms loop, logs UI stalls |
  | `help-key` | HelpKey | Win32 hotkey message loop or Right-Ctrl poll |
  | `live-link` | LiveLink | WebSocket loop |
  | `update-check` | Updater | one per check |
  | scanner thread(s) | ScamScanner (other spec) | periodic screenshot + decide |
  | wake / stop watchers | WakeWatcher, StopWatcher (other spec) | background listening |
  | ad hoc | Controller | `_listen_then_ask`, `_run_session`, `_keep_her_company`, `_listen_for_follow_up`, `_handle_heard`, `_wait_for_internet`, settings push, device report, self-test, weekly summary, close-scam-page |
  | Speaker worker | voice.Speaker (other spec) | TTS queue |

### UI-thread timers (all intervals exact)

| Timer | Interval | Fires |
|---|---|---|
| `minute_timer` | 60 000 ms repeating | `_every_minute` |
| `label_timer` | 150 ms repeating | `_update_label` |
| `state_timer` | 80 ms repeating | `_tick` |
| `UiWatchdog.timer` | 100 ms repeating | heartbeat |
| `summary_timer` | 3 600 000 ms (1 h) repeating | `maybe_weekly_summary` |
| one-shot | 60 000 ms after Controller init | `maybe_weekly_summary` |
| `rescue_timer` | 30 000 ms repeating | `button.rescue()` (put Alo back on a visible screen) |
| one-shot | 1500 ms after screenAdded/screenRemoved/primaryScreenChanged | `button.rescue()` |
| one-shot | 1500 ms after the button is moved by hand / moved via menu | `_save_spot` |
| one-shot | 4000 ms after Controller init, only if `cfg.help_key_push` | `_push_help_key` |
| one-shot | 6000 ms after start_helper, if `!cfg.tour_done` | `show_tour` |
| one-shot | 20 000 ms after start_helper | `report_devices` |
| Updater first check | 3 min (180 000 ms) after start (frozen only) | `Updater.check` |
| Updater periodic | 6 h (21 600 000 ms) | `Updater.check` |
| Updater idle poll | 60 000 ms, only while an update is pending | `_try_install` |
| WaitingWindow poll | 3000 ms | `GET /api/device/config` |
| `begin` retry | 10 000 ms | re-run pairing/start after a network failure |

---

## 1. Startup order

### 1.1 Entry points
- `python -m helper` -> `helper/__main__.py`: `sys.exit(main())`.
- `run_helper.pyw` (the PyInstaller entry script; built exe is `Alo.exe`):
  1. Put its own folder on `sys.path`.
  2. If argv contains `--keep-alive`: import only `helper.keepalive.should_start` (no Qt, no models). If it
     returns false, exit 0 immediately. Otherwise fall through and start normally.
  3. `sys.exit(helper.main.main())`.
- So `Alo.exe` takes these flags: `--keep-alive` (scheduled-task check), `--install-startup`,
  `--remove-startup`. No args = normal start.

### 1.2 `main()` step by step
1. Logging: `RotatingFileHandler(data_dir()/"helper-debug.log", maxBytes=1_000_000, backupCount=1, utf-8)`,
   level INFO, format `"%(asctime)s %(levelname)s %(name)s: %(message)s"`. Loggers `faster_whisper` and
   `phonemizer` set to WARNING.
2. `_crash_log()` (section 11).
3. Create `QApplication`, load fonts, app stylesheet (scrollbar) and UI font. `setQuitOnLastWindowClosed(False)`.
4. If `--install-startup` or `--remove-startup` in argv: compute command
   - frozen: `"<sys.executable>"` (quoted),
   - source: `"<dir of python>\pythonw.exe" "<repo>\run_helper.pyw"`,
   then `winutil.set_startup(enabled = "--install-startup" in argv, command)`; return 0.
5. Single instance: `QLockFile(data_dir()/"running.lock")`, `tryLock(100 ms)`. If that fails:
   `winutil.stop_old_installs()` (kill Alo.exe processes running from `%ProgramFiles%\Alo` or
   `%ProgramFiles(x86)%\Alo`), and only if it killed something: `removeStaleLockFile()` then `tryLock(3000)`.
   If any of those fail -> return 0 ("already running"). Note: the lock is only taken over when an *old
   Program Files* copy was running; another per-user copy wins and this one exits.
6. `winutil.hold_mutex("Local\\AloRunning")` and keep the handle for the process lifetime (the keep-alive
   check looks for it).
7. Delete `data_dir()/"updating"` if present (an update finished).
8. `cfg = config.load()` (section 3; this also writes config.json back).
9. Language: `words.set_language(words.windows_language() if words.setting(cfg.language) == "auto" else words.setting(cfg.language))`.
   `windows_language()` = "zh" iff `GetUserDefaultUILanguage() & 0x3FF == 0x04`, else "en".
10. If `cfg.server_url` is empty: modal critical box, title `Helper setup`, text
    `This copy of the helper doesn't know its server address.\nReinstall it, or set HELPER_SERVER_URL.`; return 1.
11. `remote = Remote(cfg.server_url, load_token())`; `remote_mod.set_current(remote)` (process-global).
12. `begin()` (1.3), then `app.exec()`.
13. After the event loop ends: if the controller exists and `wants_restart`: `lock.unlock()`, spawn a new
    copy detached (`[sys.executable]` frozen, else `[pythonw.exe, run_helper.pyw]`, `close_fds=True`,
    `DETACHED_PROCESS`). Return the exit code.

### 1.3 `begin()` (pairing / first run / session start), runs on the UI thread
```
begin():
  if remote.token is None:                      # never paired, or token forgotten
      window = waiting_window(); window.show(); processEvents()
      try reg = remote.register()               # BLOCKING on UI thread, up to 20 s
      except any:
          log warning; window.info.text = t("no_internet_yet"); retry begin() in 10 s; return
      remote.token = reg["token"]; save_token(reg["token"]); state.first_run = true
  try settings = remote.device_config()         # BLOCKING on UI thread, up to 20 s
  except e:
      if e is HTTP 401:                         # revoked/unknown token: start over
          forget_token(); remote.token = None; singleShot(0, begin); return
      log warning "server unreachable, using saved settings"
      settings = None
      if not config_path().exists() or state.first_run:   # (config.json always exists, see bugs)
          retry begin() in 10 s; return
  if settings and settings.status == "pending":
      state.first_run = true; wait_for_family()  # WaitingWindow.start(): show + poll every 3 s
  else:
      start_helper(settings)                    # settings may be None (offline, saved config)
```
`no_internet_yet` = "I can't reach the internet yet. Please check the Wi-Fi is on. I'll keep trying."

### 1.4 WaitingWindow (pairing card; stays on top)
- Title `t("setup_title")`, headline `t("almost")`, body `t("getting_ready")`, a big code label initially
  `"··· ···"`, note `t("nothing_else")` (hidden).
- `start()`: show, poll immediately, then every 3000 ms. Poll is skipped while one is in flight; each poll
  runs `remote.device_config()` on a thread.
- Result handling: exception -> body = `t("no_internet_yet")`. `status == "active"` -> stop timer, close,
  emit `ready(settings)` -> `start_helper(settings)`. Otherwise show `match_code` as `"123 456"` (first 3,
  space, rest), restyle the code box (amber 3px border, ink text), body = `t("add_pc")`.
- A 401 (PC revoked while pending) is shown as "no internet" forever (bug).

### 1.5 `start_helper(settings)`
1. If settings: `cfg.apply_server(settings)`; `config.save(cfg)`.
2. If `words.setting(cfg.language) != "auto"`: `words.set_language(that)`.
3. First time only (`"ear" not in state`): `Ear(choice=lambda: cfg.mic_device)`, `voice.init_ear(ear)`, `ear.start()`.
4. `voice.init_listener(cfg.stt_model, models_dir(), words.setting(cfg.language))`.
5. `controller = Controller(cfg, remote.claude())` (Anthropic client pointed at the worker, section 5.4).
6. `LiveLink(remote.live_url(), remote.token, controller._live.emit).start()`.
7. `Updater(cfg.server_url, alo_is_idle).start()`, where
   `alo_is_idle = controller.can_hear_wake_word() and none of (panel, confirm, warning) isVisible()`.
   `controller.updater = updater`.
8. If `state.first_run`: `speaker.say(t("hello_first"))`.
9. If `!cfg.tour_done`: tour after 6000 ms.
10. `report_devices()` after 20 000 ms.

---

## 2. Controller

### 2.1 Constants
```
FOLLOW_UP_SECONDS = 8      # listen timeout for the follow-up after a spoken answer
UNSURE = -1.0              # listener.last_confidence (avg log-prob) below this -> "Did you say...?"
COMPANY_AFTER = 7.0        # seconds of silence in a long job before "Still working on it"
CORRECTION = r"^\s*(?:no|nope|not quite|不是|不对)\b[,，.!\s]*(?:i said|i meant|i asked|我说的是|我是说|我问的是)?[,，:\s]*"  (case-insensitive)
EVENING = "21:00-07:00"    # hard-coded, for night_quieter
```
Spoken settings (checked only if the utterance is <= 60 chars; first match wins, `re.search`, case-insensitive):
```
slower : ^\W*(?:please\W+)?(?:talk|speak|go)\W+(?:a\W+bit\W+|more\W+)?slow(?:er|ly)|^\W*slow\W+down|说慢(?:一)?点|慢(?:一)?点说
faster : ^\W*(?:please\W+)?(?:talk|speak|go)\W+(?:a\W+bit\W+)?(?:faster|quicker)|^\W*speed\W+up|说快(?:一)?点
louder : ^\W*(?:please\W+)?(?:talk|speak)?\W*(?:a\W+bit\W+)?louder|^\W*i\W+can'?t\W+hear\W+you|大声(?:一)?点|声音大(?:一)?点
quieter: ^\W*(?:please\W+)?(?:talk|speak)?\W*(?:a\W+bit\W+)?(?:quieter|softer|more\W+(?:quietly|softly))|^\W*too\W+loud|小声(?:一)?点|声音小(?:一)?点
```
Effects: slower `speech_speed = max(0.6, round(speed-0.1, 2))`; faster `min(1.4, round(speed+0.1, 2))`;
louder `alo_volume = min(1.5, round(vol+0.2, 2))`; quieter `max(0.3, round(vol-0.2, 2))`. Then chime "heard",
`change_settings({key: value})` (deferred 0 ms), say `t("<what>_ok")` (deferred 50 ms); for louder with
`auto_volume`, also `fix_sound(mic=False, at_least=0.5)` on a thread.
`slower_ok` "Okay, I'll talk more slowly." / `faster_ok` "Okay, I'll talk a bit faster." / `louder_ok`
"Okay, is this better?" / `quieter_ok` "Okay, I'll speak more softly."

`in_hours(window, now)`: regex `\s*(\d{1,2}):(\d{2})\s*-\s*(\d{1,2}):(\d{2})\s*` (fullmatch). No match
("off", empty, junk) -> false. a = start minutes, b = end minutes, cur = local h*60+m.
`a <= b ? a <= cur < b : cur >= a || cur < b`. (Equal from/to -> never.)

### 2.2 State held
`session` (HelpSession or None), `last_answer`, `last_question`, `last_answer_at`, `listening`, `holding`,
`done_now`, `by_voice`, `follow_up_until`, `missed_until`, `paused_until`, `preshot` ((time, screenshot) or
None), `covered`, `setup_running`, `wants_restart`, `_waiting_for_internet`, `_night` (evening-quieter
currently applied), `wake`/`stop_word` watchers (or None), `settings_window`, `voice_setup_win`, `tour`,
`updater`, `ear` (=voice.ear()), `echo` (EchoCanceller), `logbook` = `Logbook(data_dir())`.

### 2.3 Construction (`__init__`) order
1. Logbook, Speaker(tts_voice, speech_speed, voice_zh=tts_voice_zh), HelpButton, AnswerPanel, PointerOverlay,
   ConfirmWindow(wait_quiet=speaker.wait_quiet), ScamWarning, ScamCover(lang=current).
2. Cover signals: `close_page_wanted -> _close_scam_page`, `call_helper_wanted -> call_helper`, `dismissed -> _uncover`.
3. panel/confirm/warning follow the button (`card.alo = button`; `button.moved -> follow()` on each).
4. `protect_windows(button, panel, overlay, confirm, warning, cover)` (SetWindowDisplayAffinity
   WDA_EXCLUDEFROMCAPTURE = 0x11 on each; returns whether all succeeded) -> passed into `Bridge`.
5. `HelpKey(on_tap=_hotkey.emit, on_hold_start=_hotkey_hold.emit, on_hold_end=_hotkey_release.emit)`.
6. ListeningPill (level = ear.level). Tray (signals: ask->on_help, settings->open_settings,
   voice_setup->open_voice_setup, self_test->open_settings(page=4, self_test=True), pause->pause,
   tour->show_tour); `tray.show()`.
7. minute_timer; `_push_help_key` after 4 s if `help_key_push`.
8. Wire signals: button.pressed->on_help; panel.asked->ask; panel.repeat->say(last_answer) if any;
   panel.call_helper->call_helper; pill.clicked(s) -> s=="listen" ? finish_talking : stop_now;
   button.hide_wanted->pause(True); button.hold_start->on_hold; button.hold_end->holding=False;
   button.menu_wanted->show_menu; speaker.on_sentence -> panel.highlight; hotkey tap->on_help,
   hold->on_hold, release->holding=False.
9. label_timer, UiWatchdog, state_timer. `ear.on_change -> _on_mic_state`, `ear.quiet = lambda: speaker.idle`.
10. `apply_local()`.
11. ScamScanner(cfg, client, logbook, on_warning, is_busy=session!=None, on_cover, is_covered=covered);
    start it if `cfg.scan_enabled`. (Note: later settings changes do not start/stop the scanner.)
12. summary_timer + 60 s one-shot.
13. `button.restore(logbook.get_state("alo_spot"))`; rescue timer and screen-change hooks.
14. Start `tidy` thread; `button.show()`; `speaker.warm(...)` pre-synthesises `greet` and `looking_say`
    in both languages.

### 2.4 Face state (`_tick`, every 80 ms)
Priority: `listening` -> "listening" (and `button.set_level(ear.level)`); else now < `missed_until` ->
"missed"; else speaker not idle -> "talking"; else session -> "thinking"; else "idle". Only set on change.
`button.ear_on = wake != None && ear.state == "ok"` (repaint on change).
Ducking: if speaker talking and `monotonic - ear.talk_over_at < 0.6` -> `speaker.duck = 0.3`; else ramp
`duck = min(1.0, duck + 0.08)` per tick.

### 2.5 Button label (`_update_label`, every 150 ms)
`listening && !holding` -> mode "done"; speaker not idle -> "speaking"; else "idle". `button.set_mode(mode)`.

### 2.6 User entry points
- **on_help()** (button click, hotkey tap, tray Ask, tray icon click, wake word without a question):
  1. session active -> `stop_now()`; return.
  2. listening -> `finish_talking()` (sets `done_now = True` if not holding); return.
  3. speaker talking -> `speaker.stop()`, `follow_up_until = 0`; return.
  4. `panel.show_heard("")`, `panel.show_text(t("listening_now"))` ["Listening... go ahead."], show panel
     near button, spawn `_listen_then_ask()`.
- **on_hold()** (press-and-hold button, hotkey held >= 0.35 s): session -> `stop_now()` (and continue);
  listening -> return; `holding = True`; `speaker.stop()`; same panel text; spawn `_listen_then_ask(hold=True)`.
- **stop_now()** (Stop, spoken "stop", pill stop): `session.cancelled = True`; pill "off";
  `follow_up_until = 0`; `speaker.stop()`; `overlay.clear()`; status `t("stopped")` ["Stopped."].
  Does not stop an in-progress recording.
- **on_interrupt(text)** (StopWatcher heard a new question over Alo's answer; only when cfg.interrupt and no
  session and speaker talking): if session -> ignore; `speaker.stop()`; `follow_language()`; spawn
  `_handle_heard(text)`.
- **on_wake(rest)** (WakeWatcher heard "Hey Alo [rest]"): ignore if session or listening.
  `logbook.add("wake_word", with_question=bool(rest))`; spawn `_grab_screen` (pre-screenshot while she
  speaks); `follow_language()`; if `is_question(rest)` (>= 2 words, or >= 3 CJK chars): chime "heard",
  show heard text, pill "think", `ask(rest, by_voice=True)`; else `on_help()`.
- **finish_talking()**: if listening and not holding: `done_now = True`.

### 2.7 Listening pipeline
**`_listen_then_ask(hold=False)`** (worker thread):
```
if !cfg.voice_input: return
listening = true; heard = None
try:
  if _check_mic():
    if cfg.chimes: sleep(chime("listening") + 0.05)     # chime returns its duration in s
    else: speaker.say(t("greet"), wait=True)             # "Yes? What can I help with?"
    if hold and !holding: return                          # let go during the chime
    pill <- hold ? "hold" : "listen"
    done_now = false
    heard = listen_once(timeout=8, phrase_limit= hold ? 60 : 25,
                        live=heard_text.emit, until= hold ? (lambda: !holding) : None,
                        finish=lambda: done_now)
finally:
  listening = false; holding = false; pill <- heard ? "think" : "off"
follow_language()
_handle_heard(heard)
```
Note: the early `return` inside try still runs finally but skips `_handle_heard`.

**`_check_mic()`** -> bool:
- `sound_state(mic=True)` says muted: if `auto_volume` and `fix_sound(mic=True, at_least=0.3)` ok -> status
  `mic_unmuted`; else status `mic_muted`, return false.
- ear.state == "no_microphone" -> status `no_mic`, false. ear.state == "silent" -> status `mic_silent`
  (continue, true).

**`_handle_heard(heard, need_question=False)`**:
1. Empty: pill off; unless need_question: `missed_until = now+2`, chime "missed", status `didnt_catch`. Return.
2. strip; show heard text.
3. `_is_pardon(heard)`: requires last_answer, `now - last_answer_at <= 300`, <= 6 words, and
   `fullmatch(\W*(?:{t('pardon_words')})\W*(?:please)?\W*, heard.lower())`. If so: pill off, chime heard,
   `say(last_answer)`, return. (pardon_words en:
   `pardon|what|sorry\?|say (?:that|it) again|come again|repeat that|i didn't (?:hear|catch) (?:that|you)`.)
4. `_spoken_setting(heard)` true, or (need_question and not is_question) -> pill off, return.
5. chime heard.
6. If listener and `listener.last_confidence < -1.0` and `len(heard) > 2`: `heard = _check_heard_right(heard)`;
   None -> return.
7. `ask(heard, by_voice=True)`.

**`_check_heard_right(heard)`**: status + say(wait) `t("did_you_say", q=heard)`; listening=true, pill
"listen"; `reply = listen_once(timeout=6, phrase_limit=20, live=...)`; listening=false, pill "think".
- no reply -> return heard.
- `fixed = CORRECTION.sub("", reply).strip()`; if fixed non-empty, differs from reply, and is_question ->
  show and return fixed.
- `interpret_yes_no(reply)` is False -> say(wait) `say_again`, spawn `_listen_then_ask()`, return None.
- None and `is_question(reply)` -> return reply. Otherwise return heard.

### 2.8 Session lifecycle
**`ask(question, by_voice=False)`** (UI or worker thread):
```
if session: return
by_voice = by_voice
session = HelpSession(cfg, client, bridge, logbook, speak=speaker.say, by_voice)
if preshot and now - preshot.time < 30: session.preshot = preshot.image
preshot = None
last_question = question
if setting(cfg.language) == "auto" and has_chinese(question): set_language("zh")
busy(True)                                   # button busy face
show_answer(t("you_asked", q=question))
speaker.say(t("looking_say"))                # "Let me have a look."
spawn _run_session(session, question); spawn _keep_her_company(session)
```
**`_keep_her_company(session)`**: loop while `self.session is session && !session.cancelled`: sleep 0.5 s;
skip if confirm window open or speaker talking; if
`monotonic - max(speaker.last_sound_at, started) > 7.0 + 2*min(n,3)` say `t("working_{n%3+1}")`, n++.
(So gaps 7, 9, 11, 13, 13, ... s.) working_1 "Still working on it." working_2 "Nearly there." working_3
"Just a moment more."

**`_run_session(session, question)`**:
1. `_check_sound()` (errors swallowed): `sound_state()` -> (muted, vol). If muted or vol < 0.12: if
   `auto_volume` and `fix_sound(at_least=0.5)` -> status + say `sound_fixed`; else status `sound_off`.
2. `answer = session.ask(question)`, mapping errors:
   | Error | Answer key | Also |
   |---|---|---|
   | APIConnectionError (no network) | `_offline_help(question)` | |
   | AuthenticationError (401) | `disconnected` (helper=helper_name) | |
   | RateLimitError (429) whose message contains "cap" | `daily_cap` | server already told family |
   | other RateLimitError | `busy` | |
   | other APIStatusError | `error_mine` | log; notify title `Helper error`, message `API error {status}: {message}`, kind error |
   | any other exception | `error` | log; notify `Helper error`, `{ExceptionType}: {e}`, kind error |
3. finally: `session = None`; busy(False).
4. `last_answer = answer`, `last_answer_at = now`; show answer; clear status.
5. If not `session.answer_spoken` -> say(answer) (streamed replies were already spoken sentence by sentence).
6. If `by_voice && cfg.voice_input && !session.cancelled`: `follow_up_until = now + 60`; spawn
   `_listen_for_follow_up`.

The server's cap error text is `daily spending cap reached` (contains "cap"). Server errors on `/claude/*`
are Claude-shaped: `{"type":"error","error":{"type":"invalid_request_error","message":...}}`.

### 2.9 Follow-up listening
**`_listen_for_follow_up()`**: `speaker.wait_quiet(timeout=120)` (waits for idle then +0.35 s). Return if
session, listening, or `now > follow_up_until`. listening=true; status `still_listening`;
`heard = listen_once(timeout=8, phrase_limit=25, live=...)`; listening=false; clear status. Return if no
heard, session started, or `now > follow_up_until + 30`. `find_wake(heard)` -> use `rest` if the name was
said, else heard; `follow_language()`; `_handle_heard(text, need_question=True)` (so silence/TV produce no
"didn't catch" and non-questions are dropped).

### 2.10 Offline
**`_offline_help(question)`**: `offline.diagnose(server_url)`:
- Reads `netsh wlan show interfaces` -> "none" | "off" | "connected" | "disconnected" | "unknown"
  (English or Chinese output; regexes in offline.py). If "disconnected": for the first 3 saved profiles
  (`netsh wlan show profiles`, "All User Profile : X" / "所有用户配置文件 : X"): `netsh wlan connect name=X`,
  then up to 8 x 1 s checking `online()`; online -> "back". Re-read state.
- `online(url)` = TCP connect to url host (fallback `alo.blueprintlab.workers.dev`) port 443, 3 s timeout.
- Result: online -> "back"; else off->"wifi_off", disconnected->"not_connected", connected->"no_internet",
  none->"cable", other->"no_internet". netsh run with CREATE_NO_WINDOW (0x08000000), 10 s timeout, output
  decoded utf-8 then mbcs then gbk.
- "back" -> answer `offline_back`. Otherwise, if not already waiting, set `_waiting_for_internet` and spawn
  `_wait_for_internet(question, now)`; answer `offline_<problem>`.

**`_wait_for_internet(question, since)`**: every 10 s check `online()`; give up after 3600 s. On return clear
the flag. When back: minutes = elapsed/60; if >= 10: notify title `{person_name}'s internet was down`,
message `Alo couldn't reach the internet for about {minutes} minutes. It's back now.`, kind alert. If no
session and elapsed < 20 min: say(wait) `offline_resumed`, then `ask(question, by_voice=self.by_voice)`.
(Bug: the give-up `return` is inside try/finally so the notify is skipped, fine, but `by_voice` is whatever
the last ask set.)

### 2.11 Language
- `follow_language()`: `choice = setting(cfg.language)`; if "auto": `listener.last_language` or current.
  `voice.set_language(setting(cfg.language))` (listener gets "en"/"zh"/"auto"); `set_language(choice)`.
- `set_language(lang)`: if changed: `words.set_language`, emit `_relabel` -> `_retranslate()` (panel,
  confirm, warning retranslate; cover.retranslate; button tooltip `t("tooltip")`; `tray.relabel(lang)`).
- Called after every listen, on wake, on live settings, on settings change of `language`.

### 2.12 Local settings
**`apply_local()`**:
```
_night = cfg.night_quieter && is_evening()          # in_hours("21:00-07:00")
speaker.speed, .gap, .device = speech_speed, sentence_gap, speaker_device
speaker.volume = alo_volume * (_night ? 0.7 : 1.0)
ChannelGate.RATIO = clamp(float(speech_ratio or 2.5), 1.8, 3.5)
wake.set_aliases(cfg.wake_aliases)
speaker.echo = cfg.interrupt ? echo : None; ear.echo = speaker.echo
listener.end_pause = cfg.end_pause
help_key.set(cfg.voice_input ? cfg.help_key : "off")
update_wake_word()
if wake: wake.end_pause = lambda: cfg.end_pause
```
**`change_settings(values)`** (settings window, spoken settings): setattr each; if font_size changed and the
settings window exists -> `on_font_size()`; `config.save`; if mic_device changed -> `ear.switch_now()`;
`apply_local()`; if language changed -> `follow_language()`; keys in `PC_EDITABLE` are sent to the server on a
thread via `PATCH /api/device/settings` (failure only logged; the response is ignored).

**`update_wake_word()`**: want = `wake_word && voice_input && listener != None`.
want and none -> create `WakeWatcher(listener.transcribe, _woke.emit, can_hear_wake_word,
other_language=listener.other_language, confidence=lambda: listener.last_confidence,
speech_seconds=voice.speech_seconds)`, start; create `StopWatcher(listener.transcribe, _heard_stop.emit,
active=lambda: session or speaker talking, said=speaker.said_lately, on_interrupt=_interrupt.emit,
can_interrupt=lambda: cfg.interrupt && !session && speaker talking)`, start.
Not want and exists -> stop both, `wake = None` (stop_word reference is kept, see bugs).

**`can_hear_wake_word()`** = no session && !listening && speaker idle && !setup_running && !quiet_now().

### 2.13 Quiet hours, evening, pause
- `quiet_now()` = `now < paused_until` or `in_hours(cfg.quiet_hours)`. Only gates the wake word (and,
  through `can_hear_wake_word`, the updater). The button, hotkey and scanner keep working.
- `is_evening()` = `in_hours("21:00-07:00")`; with `night_quieter`, speech volume x0.7.
- `_every_minute()`: if paused and pause expired -> `pause(False)`; if `(night_quieter && is_evening()) != _night`
  -> `apply_local()`.
- `pause(on)`: on -> `say(t("paused"), wait=False)`, `paused_until = now + 3600`, hide button and panel,
  pill off. off -> `paused_until = 0`, show button. Both -> `tray.set_paused(on)`.
  Sources: tray Pause/Come back, tray icon click while paused (resumes then asks), button `hide_wanted`,
  right-click menu "Hide for an hour". Pause does not persist across restarts.

### 2.14 Right-click menu (`show_menu(at)`)
Font size `clamp(cfg.font_size, 18, 28)` px; frameless translucent QMenu, stylesheet:
background `#fffaf2`, text `#2b2520`, border `1px solid #e6dccd`, radius 14px, padding 8px; items padding
`10px 30px 10px 18px`, radius 9px; selected `#ede5d8`; separator 1px `#e6dccd` margin `6px 10px`.
Items: `t("settings") + "…"` -> open_settings; submenu `t("move_alo")` with "↖" top-left, "↗" top-right,
"↙" bottom-left, "↘" bottom-right -> `button.move_home(where)` then save spot after 1500 ms; separator;
`t("hide_hour")` -> pause(True).

### 2.15 Settings window, voice setup, tour, self-test
- `open_settings(page=None, self_test=False)`: `report_devices()` first. Create the window once
  (`SettingsWindow(cfg, ear, speaker, listener, "", lang)`), wire `changed->change_settings`,
  `move_wanted->move_home + save`, `restart_wanted->restart`, `check_updates->check_updates`,
  `voice_setup_wanted->open_voice_setup`, `run_self_test=self.run_self_test`. Go to page if given; if
  self_test, `start_self_test` after 200 ms. show/raise/activate. (Tray "Check that Alo is working" = page 4.)
- `restart()`: `wants_restart = True`; `QApplication.quit()` (relaunch happens at the end of main()).
- `check_updates()`: spawn thread calling `updater._check()` directly; 4 s later refresh the settings
  window's version label `w("version", lang, v=...)`.
- `show_tour()`: new `Tour(lang, font_size)`, `finished(want_setup) -> _tour_done`.
  `_tour_done`: `tour_done = True`, save; if want_setup -> open_voice_setup.
- `open_voice_setup()`: if a visible one exists, raise and return. New `VoiceSetup(cfg, ear, listener, lang,
  chime=_chime, say=_say_and_wait, alo=button)`; `finished -> _voice_setup_done`; `closed -> setup_running=False`;
  `setup_running = True`; show.
- `_say_and_wait(text)`: say then `wait_quiet()`.
- `_voice_setup_done(result)`: empty -> nothing. Set `speech_ratio`, `wake_aliases`, `voice_setup_last =
  result.get("last","")`; update settings window label (ignore if closed); save; `apply_local()`.
- `run_self_test(send=False)`: `selftest.run(cfg, ear, lang, listener, remote)`; log
  `"self-test: key ok|FAIL; ..."`; if send: `POST /api/device/report {kind:"self_test", data: selftest.report(results)}`.
- `report_devices()` (thread): needs remote and ear. `POST /api/device/report` kind `devices`,
  data `{mics: [first 40 ear.devices names], speakers: list_outputs()[:40], using_mic: ear.device.name or "",
  using_speaker: cfg.speaker_device, version: current_version()}`. Errors logged at info.
- `_chime(kind)`: 0 if `!cfg.chimes`; else `chime(kind, alo_volume, output_index(speaker_device))` returning
  its duration. Kinds used: "listening", "heard", "missed".

### 2.16 Live messages (`_on_live(msg)`, UI thread)
| `type` | Action |
|---|---|
| `settings` with `status == "active"` | `cfg.apply_server(msg)`; save; `apply_local()`; `follow_language()` |
| `announce` | text = `str(msg.text)[:300]`; show + say |
| `command` | `run_command(msg)` |
| `revoked` (synthesised by LiveLink on close code 4001) | `forget_token()`; `scanner.stop()`; stop wake watcher; hide button and panel. Nothing else (tray, hotkey, updater keep running; no re-pairing until next start) |

**`run_command(msg)`** (`msg.name`):
| name | Action |
|---|---|
| `restart` | `restart()` after 500 ms |
| `find_mic` | `ear.switch_now()`; `report_devices()` after 4000 ms (only if ear exists) |
| `update` | `check_updates()` |
| `self_test` | `run_self_test(send=True)` on a thread |
| `say` | text = `str(msg.text).strip()[:300]`; if non-empty: who = `str(msg.from or helper_name)[:60]`; line = `t("msg_from", who, text)` ["A message from {who}: {text}"]; show + say |
Unknown names are ignored. `msg.id` is unused by the PC.

### 2.17 Call helper
`call_helper()` (panel button, scam cover button): message
```
{person_name} pressed “Call {helper_name}”.
[if last_question:]\nLast question: {last_question}\nHelper said: {last_answer}
\n\nOpen the app to connect, or give them a ring.
```
`notify(title="{person_name} would like your help", message, urgent=False, kind="call_helper")`;
`logbook.add("call_helper", sent=bool-list)`; show + say `t("sent_helper" if sent else "send_failed", helper=helper_name)`.
Runs on the UI thread and blocks for the HTTP call (up to 20 s).

### 2.18 Scam cover / warning
- `_display_cover(what, advice)` (scanner found a full-screen fake virus page and `cfg.scam_cover`): hide
  warning; `covered = True`; `cover.cover(lang)`; raise button; say `t("scam_say", advice=A, helper=helper_name)`
  where A = advice stripped, plus "." (or "。" if advice has Chinese) unless it already ends in `.。!！?？`;
  empty advice -> "".
- `_uncover()`: covered=false; hide cover. `_close_scam_page()`: uncover; thread:
  `logbook.add("scam_page_closed", closed=close_scam_page())` then always `scanner.cover_closed()`.
- `_display_warning(what, advice)`: `warning.warn(what, advice)`; same `scam_say` line.

### 2.19 Weekly summary
`maybe_weekly_summary()` (1 min after start, then hourly): skip if `!cfg.weekly_summary`. `last =
logbook.get_state("last_summary")` (ISO local datetime). None -> store now, return (first week is a
baseline). If `now - last < 7 days` return. Store now **before** sending. Thread:
`text = ai.weekly_summary(client, cfg, logbook.entries(since=last))`; `notify(title="Weekly helper summary
for {person_name}", text, kind="summary")`. Failures only logged (that week is lost).
`weekly_summary` prompt (main_model, max_tokens 4000, `output_config={"effort":"low"}`), verbatim:
```
Here is a week of activity from {person_name}'s computer helper. Write a short summary for {helper_name}: what they needed help with, anything worrying (scams, repeated confusion, blocked actions), and one or two suggestions (e.g. a setting to change, something to show them next visit). Plain text, under 200 words.\n\n{lines}
```
`lines` = entries as JSON lines (`ensure_ascii=False`), last 60 000 chars. No entries -> text
`{person_name} didn't use the helper this week.` (no API call).

### 2.20 Misc
- `_grab_screen()`: `bridge.before_capture()`, `preshot = (now, screen.capture())`, `bridge.after_capture()`;
  failures ignored. Used by `ask` if < 30 s old.
- `_on_mic_state()`: log state; if listening and state in (silent, no_microphone) -> status `mic_silent` / `no_mic`.
- `_save_spot()`: `logbook.set_state("alo_spot", button.remembered())`.
- `_tidy()` (thread at start): `logbook.prune(keep_days=90)`; if frozen `ensure_keep_alive(sys.executable)`.
- `_push_help_key()`: if remote and `help_key_push`: thread `PATCH /api/device/settings {"settings":{"help_key": cfg.help_key}}`.

### 2.21 UiWatchdog
`LIMIT = 0.4` s. UI timer updates `beat` every 100 ms; a thread wakes every 100 ms and, if
`monotonic - beat > 0.4` and this stall has not been reported, logs `screen thread stuck %.1fs, in:\n<last 5
frames of the main thread stack>`. Logging only. (Tauri: equivalent is a heartbeat from the UI event loop.)

---

## 3. config.py

### 3.1 File locations
| What | Path |
|---|---|
| data dir | `%APPDATA%\Alo` (fallback `~/.config/Alo`), created on access |
| config | `data_dir/config.json` (pretty JSON, indent 2, utf-8, every field written) |
| device token | `data_dir/device.key` (DPAPI blob) |
| activity log | `data_dir/activity.log` |
| small state | `data_dir/state.json` |
| debug log | `data_dir/helper-debug.log` (+ `.1`) |
| crash log | `data_dir/crash.log` |
| single-instance lock | `data_dir/running.lock` (QLockFile) |
| update marker | `data_dir/updating` (text = version) |
| updates | `data_dir/updates/` (`Alo-Update-x.y.z.exe`, `.part`, `tried.json`, `install.log`) |
| app dir | folder of `Alo.exe` (frozen) or repo root |
| server address | `app_dir/server.json` `{"server_url": "..."}` (utf-8-sig) |
| version | `app_dir/version.json` `{"version": "0.1.N"}` (utf-8-sig) |
| models | `models_dir()` (`app_dir/models` when installed; other spec) |
| RustDesk hand-off | `C:\ProgramData\Alo\rustdesk.json` |

### 3.2 Fields (name: type = default)
Server-set (also in SERVER_KEYS unless noted):
```
person_name: str = "Grandma"
helper_name: str = "your helper"
main_model: str = "claude-haiku-5-5"
expert_model: str = "claude-opus-5-5"
watch_model: str = "typesafe/jev-1.14"
effort: str = "low"
scan_enabled: bool = True
scan_interval_seconds: int = 60
ask_before_acting: bool = True
voice_yes_for_low_risk: bool = True
speech_speed: float = 0.9
font_size: int = 22
share_questions: bool = True
wake_word: bool = True
chimes: bool = True
alo_volume: float = 1.0
end_pause: float = 0.8
interrupt: bool = True
auto_volume: bool = True
help_key: str = "rctrl"            # off | rctrl | f8 | f9 | pause | media
help_key_v2: bool = False          # migration flag (local)
help_key_push: bool = False        # migration push pending (local)
sentence_gap: float = 0.25
quiet_hours: str = "off"           # "HH:MM-HH:MM"
night_quieter: bool = True
```
Local only:
```
server_url: str = ""
max_steps_per_question: int = 30
voice_input: bool = True
tts_voice: str = "af_heart"
tts_voice_zh: str = "zf_xiaoxiao"
voice_zh_v2: bool = False          # migration flag
stt_model: str = "small"
remote_help_tool: str = "RustDesk"
weekly_summary: bool = True
language: str = "en"               # en | zh | auto  (server-set too)
mic_device: str = "auto"           # (server-set too)
speaker_device: str = "auto"       # (server-set too)
tour_done: bool = False
speech_ratio: float = 2.5
wake_aliases: list = []
voice_setup_last: str = ""         # e.g. "3/3 2026-12-13"
scam_cover: bool = True
```
`SERVER_KEYS` = person_name, helper_name, main_model, expert_model, watch_model, effort, scan_enabled,
scan_interval_seconds, ask_before_acting, voice_yes_for_low_risk, speech_speed, font_size, share_questions,
wake_word, language, chimes, alo_volume, end_pause, interrupt, auto_volume, help_key, sentence_gap,
mic_device, speaker_device, quiet_hours, night_quieter.

`PC_EDITABLE` (client and server lists are identical) = language, wake_word, speech_speed, font_size, chimes,
alo_volume, end_pause, interrupt, auto_volume, help_key, sentence_gap, mic_device, speaker_device,
quiet_hours, night_quieter.

### 3.3 `apply_server(values)`
For each key in SERVER_KEYS present in values: if key is `help_key` and `help_key_push` is true -> if the
server value equals the local help_key, clear `help_key_push`; either way skip (the PC's key wins until the
server echoes it). Otherwise assign the value as-is (no type checking; server validates). Keys not in
SERVER_KEYS (e.g. `status`, `type`, `decision_model`, `scan_model`) are ignored.

### 3.4 `load()`
1. Defaults. If config.json exists, parse it (no try/except: a bad file raises) and copy known keys.
2. If `app_dir/server.json` exists: `server_url = json["server_url"].rstrip("/")`.
3. Env `HELPER_SERVER_URL` overrides; rstrip "/".
4. Migration `voice_zh_v2`: if false -> if `tts_voice_zh == "zf_xiaobei"` set `"zf_xiaoxiao"`; set flag true.
5. Migration `help_key_v2`: if false -> if help_key in (f8, f9): `help_key = "rctrl"`, `help_key_push = True`;
   set flag true.
6. `save(cfg)` (always) and return.
`save()` writes the full dataclass non-atomically.

### 3.5 Server-side validation (worker `SETTING_RULES`, applied on family PATCH and PC PATCH)
```
language one_of en|zh|auto          scan_enabled bool         ask_before_acting bool
voice_yes_for_low_risk bool         wake_word bool            share_questions bool
scan_interval_seconds int 20..3600  speech_speed float 0.6..1.4   font_size int 14..40
chimes bool    alo_volume float 0.3..1.5   end_pause float 0.5..2.0   interrupt bool   auto_volume bool
help_key one_of off|rctrl|f8|f9|pause|media   sentence_gap float 0..1
mic_device text<=200 (blank -> "auto")   speaker_device text<=200 (blank -> "auto")
quiet_hours "off" or ^([01]\d|2[0-3]):[0-5]\d-([01]\d|2[0-3]):[0-5]\d$ with from != to
night_quieter bool
```
Numbers are clamped; invalid strings -> HTTP 400 `"<key> is not valid"`. Only family-chosen keys are stored;
`settingsOf(d) = {...DEFAULT_SETTINGS, ...saved}`. Server defaults match the client defaults above, plus
`decision_model: "claude-opus-5-5"` (0.1.10 only) and `scan_model: "claude-haiku-5-5"` (0.1.9 and older).

---

## 4. Device token and DPAPI (remote.py, winutil.py)
- `save_token(t)`: `device.key` = `CryptProtectData(utf8(t), no entropy, no description, flags 0)`
  (current-user scope). `load_token()`: missing file -> None; `CryptUnprotectData` failure (OSError) -> None.
  `forget_token()`: delete file.
- Non-Windows: protect/unprotect are identity.
- Token format: server `newToken()` = 32 random bytes base64url without padding (43 chars). Server stores only
  `sha256(token)` hex.

---

## 5. HTTP contract with the worker

Common: base = `server_url` (no trailing slash). Headers `Content-Type: application/json`,
`User-Agent: Alo/1.0 (Windows helper)` (Cloudflare blocks the default urllib UA with error 1010), and
`Authorization: Bearer <token>` when a token is known. Default timeout 20 s. Body JSON; empty response -> `{}`.
Non-2xx -> exception (HTTPError with `.code`). Non-Claude server errors are `{"detail": "<message>"}`.
Auth failures: `deviceFromToken` -> 401 `missing device token` / `unknown device` (unknown or revoked);
403 `this PC hasn't been added to a family yet` (pending, for active-only endpoints).
Responses also carry `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`.

| Method + path | Auth | Request | Response | Server limits / notes |
|---|---|---|---|---|
| `POST /api/device/register` | none | `{computer_name: platform.node(), [rustdesk_id, rustdesk_password]}` (merged from `C:\ProgramData\Alo\rustdesk.json` if present; file deleted after the call regardless of outcome, errors logged) | `{token, match_code}` | 10/h per IP -> 429; code valid 24 h; computer_name cut to 80 |
| `GET /api/device/config` | token (pending OK) | - | pending: `{status:"pending", match_code}` (expired code is renewed here); active: `{status:"active", person_name, helper_name, ...settings}` | revoked/unknown -> 401. `helper_name` = family members' names (name or email local part) joined (`joinNames`), owners first |
| `PATCH /api/device/settings` | token, active | `{settings:{k:v}}` | `{ok:true, settings:{...defaults,...saved}}` | only PC_EDITABLE keys kept; 120/h; does NOT push a live `settings` message |
| `POST /api/device/alert` | token, active | `{title, message, urgent, kind}` | `{sent:true}` | 20/h; kind cut to 30. Client returns false on URLError/OSError/ValueError (HTTPError is a URLError) |
| `POST /api/device/activity` | token, active | `{question, answer}` | `{ok:true}` | 120/h; question 200, answer 1000 chars; called from ai.py if share_questions |
| `POST /api/device/decide` | token, active | `{image: "data:image/(jpeg|png);base64,...", question}` | `{yes: float}` | timeout 15 s client; 240/h; image <= 3 000 000 chars; question <= 1200; 503 if no OpenRouter key; 502 on upstream failure |
| `POST /api/device/report` | token, active | `{kind:"self_test"|"devices", data}` | `{ok:true}` | 60/h; lists <= 40 items, strings <= 200; self_test failures create a family event |
| `GET /api/device/ws` | Bearer header | WebSocket upgrade | see 6 | not upgrade -> 426; unknown/not active -> 403 `unknown device` |
| `POST /claude/v1/messages` | Bearer or `x-api-key` | Anthropic Messages body | Anthropic response / SSE stream passthrough | see 5.4 |
| `GET /download/latest.json`, `/download/<file>` | none | - | see 8 | |

self_test `data` = `{results:[{check, ok, detail}], at: unix_seconds}`; devices `data` see 2.15.

### 5.4 Claude pass-through
Client = `anthropic.Anthropic(base_url=f"{server_url}/claude", api_key=token)` so the SDK sends
`x-api-key: <token>` to `<server>/claude/v1/messages`. Server rules: model must be one of
`claude-opus-5-5`, `claude-haiku-5-5`, `claude-sonnet-5-5`; integer `max_tokens <= 16000`; `stream` boolean if
present; no `mcp_servers`, `container`, `speed`; tools must be custom (no `type`, or `type:"custom"`); the only
allowed `anthropic-beta` is `server-side-fallback-2026-07-01`; `anthropic-version` forwarded (default
`2023-06-01`). Daily cap: if today's cost >= `daily_cap_usd` -> 429 `daily spending cap reached` (family told
once a day); at >= 80% a once-a-day warning event. Passthrough headers: `request-id`, `retry-after`,
`content-type`. Usage is logged per device/day/model.

---

## 6. WebSocket live line (live.py + worker live.ts)

URL: `server_url` with `https://` -> `wss://` (or `http://` -> `ws://`) + `/api/device/ws`.
Connect with header `Authorization: Bearer <token>`, open timeout 20 s, default TLS context for wss.

Client loop (`live-link` thread):
```
delay = 2.0
while not stopped:
  try connect:
     delay = 2.0; last_ping = now
     loop: raw = recv(timeout=5s) (timeout -> none)
           if raw: on_message(json.loads(raw))   # exceptions logged, line kept
           if now - last_ping > 30: send text "ping"; last_ping = now
  on ConnectionClosed: if close code received == 4001: revoked = true; on_message({"type":"revoked"}); EXIT thread
                       else log
  on InvalidStatus (e.g. 403): log
  on any other error: log
  wait(delay); delay = min(delay*2, 120)
```
Backoff: 2, 4, 8, ... capped at 120 s, reset to 2 after any successful connect.

Server (Durable Object `DeviceLink`, one per device id):
- On connect: closes any existing sockets for that device with `1000 "replaced by a newer connection"`; accepts;
  immediately sends the hello `{"type":"settings", ...deviceConfig}` (same shape as `GET /api/device/config`,
  always `status:"active"`).
- Every incoming message (the "ping") just updates `last_seen`. No reply is sent.
- `revoke()` closes all with `4001 "this PC was removed from the family"` (on family DELETE /api/devices/:id).
- Server -> PC messages (JSON text):
  - `{"type":"settings","status":"active","person_name","helper_name", ...all settings}` on connect, when a helper edits the device, when the device is claimed, and for family-wide changes (member names).
  - `{"type":"announce","text":"<name> is connecting to help you. You'll see the mouse move by itself. That's them."}` (name = helper name or `Your helper`).
  - `{"type":"command","id":"<10 chars>","name":"restart|find_mic|update|self_test|say","text"?: "...","from":"<helper name or email local part>"}`. Rate limit 60/h per device; say text required, <= 300 chars.
- A quiet PC (no `last_seen` for 48 h and no open socket) triggers a one-time "computer has been off" event (cron).

---

## 7. hotkey.py

Keys: registered via `RegisterHotKey(NULL, id=1, MOD_NOREPEAT=0x4000, vk)` on a dedicated message-loop thread:
`f8` 0x77, `f9` 0x78, `pause` 0x13, `media` 0xB3 (VK_MEDIA_PLAY_PAUSE). Polled: `rctrl` 0xA3 (VK_RCONTROL).
`off` = nothing. Non-Windows = nothing.
Constants: `HOLD_S = 0.35`, `TAP_MAX_S = 1.0`, `WM_HOTKEY 0x0312`, `WM_QUIT 0x0012`, `IGNORE = {0x11, 0xA2, 0xA3}`.

- `set(key)`: no-op if same key and (off or a thread exists). Else `stop()`, then start the right thread.
  For registered keys, waits up to 2 s for the thread to report registration. If registration fails, logs
  `help key %s is taken by another program` and the thread ends (no retry).
- `stop()`: polled -> set stop event, join 2 s. Registered -> `PostThreadMessageW(tid, WM_QUIT)`, join 2 s.
  The loop unregisters on exit.
- Registered key flow: on WM_HOTKEY run `watch_press(is_down = GetAsyncKeyState(vk) & 0x8000, ...)` on the
  message thread: poll every 20 ms while down; once held >= 0.35 s call `on_hold_start` (once); on release:
  held -> `on_hold_end`, "hold"; else `on_tap`, "tap". (Media key never reports held: always a tap.)
- Right Ctrl flow (`_poll`): every 25 ms; if Right Ctrl down: if any other key 0x01..0xFE except IGNORE is
  down (includes mouse buttons) -> it is part of a shortcut: wait for release, ignore. Else
  `watch_lone_key`: poll every 20 ms while down; if any other key goes down before the hold starts -> combo;
  at 0.35 s with no combo -> `on_hold_start`. On release: held -> `on_hold_end`; combo or held > 1.0 s ->
  ignored ("resting finger"); else `on_tap`.
- Callbacks come from the hotkey thread; the controller re-emits them as signals to the UI thread.
  Tap -> on_help, hold start -> on_hold, hold end -> `holding = False` (which ends the recording via `until`).
- Hotkey is "off" whenever `voice_input` is false.

---

## 8. updater.py (self-update)

Constants: `FIRST_CHECK_MS = 180 000` (3 min), `CHECK_EVERY_MS = 21 600 000` (6 h), `IDLE_POLL_MS = 60 000`,
`AWAY_SECONDS = 240` (no mouse/keyboard input for 4 min, via `GetLastInputInfo`/`GetTickCount`),
`RETRY_AFTER = 86 400` (do not retry the same version for 24 h).

- `current_version()`: `app_dir/version.json["version"]`, else `"0.0.0"`.
- `newer(a, b)`: compare dot-split int tuples; unparsable -> `(0,)`.
- `start()`: does nothing unless frozen. First check after 3 min, then every 6 h.
- `check()`: skip if a check is running or an update is pending; else `_check` on a thread.
- `fetch()`:
  1. `GET {server}/download/latest.json` (UA `Alo/1.0 (Windows helper)`, 30 s).
     latest.json = `{"version":"0.1.N","setup":{"file":"Alo-Setup.exe","size":n,"sha256":hex},
     "update":{"file":"Alo-Update-0.1.N.exe","size":n,"sha256":hex},"published":"YYYY-MM-DDTHH:MM:SSZ"}`.
  2. Stop unless version is newer, `update.file` set, and not tried in the last 24 h (`updates/tried.json`
     `{"version","at"}`).
  3. Delete other `Alo-Update-*.exe` in `data_dir/updates`. If the target exists with matching sha256, reuse.
     Else download `GET {server}/download/{file}` (120 s timeout) in 1 MiB chunks to `<file>.part`; sha256
     mismatch -> delete and raise; else rename to target.
  4. Emit ready(path, version) -> pending; start the 60 s idle poll.
- `_try_install()` (every 60 s): requires pending, `alo_is_idle()` (no session, not listening, speaker idle,
  no voice setup, **not quiet hours/paused**, no panel/confirm/warning visible) and `away() >= 240 s`. Then
  write tried.json, stop polling, clear pending, write `data_dir/updating` = version, and launch detached
  (`DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP` = 0x8|0x200, close_fds):
  `<installer> /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /LOG=<data_dir>\updates\install.log`.
  The installer kills Alo, swaps files and starts Alo again (section 13). On start Alo deletes `updating`.
- Server `/download/<file>`: only `Alo-Setup.exe`, `latest.json`, `Alo-Update-\d+.\d+.\d+.exe`; GET/HEAD;
  json `Cache-Control: no-cache`, exe `public, max-age=300` + `Content-Disposition: attachment`; missing -> 404.

---

## 9. winutil.py
| Function | Behaviour |
|---|---|
| `foreground_window_title()` | `GetWindowTextW(GetForegroundWindow())` |
| `exclude_from_capture(hwnd)` | `SetWindowDisplayAffinity(hwnd, 0x11)` -> bool |
| `protect/unprotect(bytes)` | DPAPI current user, raise OSError on failure, LocalFree the output |
| `set_startup(enabled, command)` | HKCU `Software\Microsoft\Windows\CurrentVersion\Run`, value `Alo` (REG_SZ) set or deleted |
| `hold_mutex(name)` | `CreateMutexW(NULL, FALSE, name)`, keep handle |
| `mutex_exists(name)` | `OpenMutexW(SYNCHRONIZE=0x00100000, FALSE, name)` non-null |
| `ensure_keep_alive(exe)` | writes task XML (UTF-16) to `%TEMP%\alo-keep-alive.xml`, runs `schtasks.exe /Create /F /TN "Alo keep-alive" /XML <path>` (CREATE_NO_WINDOW, 20 s), deletes the XML, returns success |
| `stop_old_installs()` | frozen only; if this exe is itself under `%ProgramFiles%\Alo` / `%ProgramFiles(x86)%\Alo` -> false. Else list processes via `powershell -NoProfile -Command "Get-Process Alo ... $_.Id.ToString() + '|' + $_.Path"`, `taskkill /PID <pid> /F` those under the old folders, sleep 1 s if any; return whether any were killed |

Constants: `RUNNING_MUTEX = "Local\\AloRunning"`, `SETUP_MUTEX = "AloSetup"`, `KEEP_ALIVE_TASK = "Alo keep-alive"`.

Task XML (verbatim, `{exe}` XML-escaped):
```xml
<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Alo again if it ever stops. Does nothing while Alo is running.</Description></RegistrationInfo>
  <Triggers>
    <TimeTrigger><StartBoundary>2026-01-01T00:00:00</StartBoundary><Enabled>true</Enabled>
      <Repetition><Interval>PT5M</Interval><StopAtDurationEnd>false</StopAtDurationEnd></Repetition></TimeTrigger>
  </Triggers>
  <Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <StartWhenAvailable>true</StartWhenAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <Enabled>true</Enabled><Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--keep-alive</Arguments></Exec></Actions>
</Task>
```

## 10. keepalive.py (`Alo.exe --keep-alive`, every 5 min)
`UPDATE_GRACE = 1800` s. `should_start()` false if any mutex exists: `Local\AloRunning`, `AloSetup`,
`Global\AloSetup`; or if `%APPDATA%\Alo\updating` mtime is < 30 min old. Otherwise true -> normal start
(which still takes the lock). Must stay cheap: no UI, no models. Startup at login is via the Startup-folder
shortcut the installer makes (and optionally the Run key via `--install-startup`).

## 11. Crash log
At start: if `data_dir/crash.log` is non-empty, log `Alo crashed last time:\n<last 6000 chars>` at ERROR.
Then open crash.log for writing (truncate) and `faulthandler.enable(file, all_threads=True)` so a native crash
writes every thread's Python stack there. Errors setting it up are logged as warnings. (Rust: a panic hook +
minidump/backtrace to crash.log, copied into the debug log on next start.)

## 12. logbook.py (NOT sqlite)
There is no database. Two files in data_dir:
- `activity.log`: append-only, one entry per line. Line = base64( DPAPI( utf8( JSON ) ) ), ASCII.
  JSON = `{"time": local ISO seconds "YYYY-MM-DDTHH:MM:SS", "kind": "...", ...data}`. Writes are under a
  process lock.
  - `entries(since=None)`: decode all lines, skip damaged ones, filter `time >= since`.
  - `recent_questions(n=3, within_minutes=15)`: last n `question_done` entries in the window.
  - `recent(kind, n=6, within_minutes=15)`.
  - `prune(keep_days=90)`: drop entries older than 90 days and damaged lines; if anything changed write
    `activity.tmp` and atomically replace. Returns count removed.
  - Kinds written: `wake_word{with_question}`, `call_helper{sent}`, `scam_page_closed{closed}` (main.py);
    `question{text}`, `question_done{text, answer}`, `job_proposed{description, decision}`,
    `job_declined{description}`, `action_proposed{description, decision, reason}`,
    `action_declined{description}`, `action_done{description, result}`, `alert{message, urgent, sent}` (ai.py);
    `scan{first, second}` (scanner.py).
- `state.json`: plain JSON object, unencrypted, no lock, non-atomic. Keys: `alo_spot` (button position),
  `last_summary` (ISO datetime), `notes` (list of strings Alo remembers about the PC, max MAX_NOTES, ai.py).

## 13. selftest.py
No AI calls. `run(cfg, ear, lang, listener, remote)` returns list of
`{"check": localized name, "key", "ok": bool, "detail": str}` in this order:
1. `mic`: no ear/device -> fail `mic_none`; ear.state "silent" -> fail `mic_silent(d=name)`; else ok `mic_ok(d=name)`.
2. `hearing` (only if a device): background = min(gate.floor for ear._gates) else ear.level; ok iff < 0.03
   (`quiet_room` / `noisy_room`).
3. `speaker`: `list_outputs()` non-empty -> `spk_ok(n)` else `spk_none`.
4. `sound`: `sound_state(False)`; muted -> fail `sound_muted`; vol < 0.15 -> fail `sound_low(v=%)`; else ok
   `sound_ok(v=%)`; any error -> ok `sound_unknown`.
5. `internet`: TCP connect to server host:443 (or 1.1.1.1:53 if none), 3 s.
6. `server`: remote None -> fail `srv_unpaired`; if online: `device_config()` ok -> `srv_ok` else `srv_down`.
   (If offline, no server row at all.)
7. `voice`: listener present -> `voice_ok` else fail `voice_off`.
8. `version`: always ok, detail = current version.
`report(results)` = `{"results":[{check, ok, detail}], "at": int(unix seconds)}`.
Strings (verbatim, en / zh):
```
mic: Microphone / 麦克风          hearing: Hearing / 听力          speaker: Speaker / 扬声器
sound: Computer sound / 电脑声音   internet: Internet / 网络         server: Family link / 家人连接
voice: Voice recognition / 语音识别  version: Alo version / 阿洛版本
mic_ok: Using {d}. / 正在用 {d}。
mic_none: No microphone found. Plug one in. / 没有找到麦克风，请插上一个。
mic_silent: {d} sends no sound. Is it switched on? / {d} 没有声音进来。开了吗？
quiet_room: The room is quiet enough to hear you. / 房间够安静，听得清。
noisy_room: The room is noisy (TV or music?). Alo may miss its name. / 房间有点吵（电视或音乐？），阿洛可能听不到名字。
spk_ok: {n} speaker(s) found. / 找到 {n} 个扬声器。      spk_none: No speaker found. / 没有找到扬声器。
sound_ok: Sound is on ({v}%). / 声音开着（{v}%）。        sound_muted: Sound is muted. / 声音被静音了。
sound_low: Sound is very low ({v}%). / 声音很小（{v}%）。  sound_unknown: Couldn't check. / 没法检查。
net_ok: Connected. / 已连接。     net_down: No internet connection. / 没有网络连接。
srv_ok: Connected to the family. / 已经和家人连上了。   srv_down: Can't reach the family's server. / 连不上家人的服务器。
srv_unpaired: Not set up with a family yet. / 还没有和家人连接。
voice_ok: Ready. / 准备好了。     voice_off: Not loaded. Typing still works. / 没有加载，打字还可以用。
```

## 14. tray.py and tour.py

### Tray
Icon = face pixmap 64 px. Tooltip `Alo: click to ask for help` / `阿洛：点一下就可以提问`. No Quit item
(deliberate). Menu font `clamp(font_size, 18, 28)` px, background `#fffaf2`, text `#2b2520`, border
`1px solid #e6dccd` radius 10px padding 6px; items `8px 26px 8px 16px` radius 6px; selected `#ede5d8`;
separator margin `5px 8px`. Items in order:
1. `Ask Alo` / `问阿洛` -> ask
2. `Settings…` / `设置……` -> settings
3. `Set up my voice…` / `设置我的声音……` -> voice_setup
4. `Check that Alo is working` / `检查阿洛是否正常` -> self_test
5. `Show me how Alo works` / `告诉我怎么用阿洛` -> tour
6. separator
7. `Pause for an hour` / `暂停一小时`, or when paused `Come back now` / `现在回来` -> toggles paused, emits pause(paused)
Left click or double click on the icon: if paused, toggle pause off first; then emit ask.
`relabel(lang)` rebuilds the menu; `set_paused(p)` updates the pause item text.

### Tour (first launch, and from the tray)
Centered on the primary screen's available area; font `clamp(font_size, 18, 30)`. Four steps (face state,
title, text), en / zh verbatim:
1. idle — `Hello! I'm Alo.` / `您好！我是阿洛。` — `I live in the corner of your screen. I can see what's on it, explain it, and help you do things.` / `我住在屏幕的角落里。我能看到屏幕上的东西，给您讲解，还能帮您做事。`
2. listening — `Ask me anything` / `有问题就问我` — `Click me, or say “Hey Alo”, then ask. For example: “How do I make the writing bigger?”` / `点一下我，或者说“嘿，阿洛”，然后提问。比如：“怎么把字变大？”`
3. talking — `I always ask first` / `我做事前一定先问` — `Before I click or type anything for you, I'll ask. Say “stop” any time and I'll stop.` / `帮您点或打字之前，我都会先问您。随时说“停”，我就停下来。`
4. idle — `Right-click me for settings` / `右键点我可以打开设置` — `You can move me, make the text bigger, or change how I sound. Shall we check I can hear you?` / `可以移动我、把字变大，或者改我的声音。要不要试试我能不能听到您？`
Buttons: left `Skip` / `跳过` (last step `Maybe later` / `以后再说`), right `Next` / `下一步` (last step
`Yes, set up my voice` / `好，设置我的声音`). Dots row: one `●` per step, current amber, others line colour.
Title and text heights are fixed to the tallest step (no layout jump). Keys: Enter/Return/Right = next,
Escape = skip. Next on the last step -> hide, `finished(True)`; Skip -> hide, `finished(False)`.

---

## 15. Installer, build, publish, CI

### Alo.iss (Inno Setup 6), one script, two outputs
- `Alo-Setup.exe` (first install: app + voice models + RustDesk) and `Alo-Update.exe` (compiled with
  `/DUpdate`: app only; Alo runs it silently).
- AppId `{3C8E5D7A-91F2-4B6E-A0D4-7F2C9B1E6A53}`; `AppVersion` from `/DAppVersion` (default 0.1.0).
- **Per-user install**: `DefaultDirName={localappdata}\Programs\Alo`, `PrivilegesRequired=lowest` (updates
  need no UAC). All wizard pages disabled except progress/finish. `CloseApplications=force`,
  `RestartApplications=no`, `SetupMutex=AloSetup,Global\AloSetup`, x64compatible, lzma2/ultra64 solid, setup
  logging on, output `..\dist`.
- `[InstallDelete]`: delete `{app}\_internal` (old PyInstaller libs) before copying.
- `[Files]`: setup only: `rustdesk.msi` and `setup_rustdesk.ps1` (dontcopy, extracted for the admin step),
  `build\models\*` -> `{app}\models`, `RUSTDESK-LICENSE.txt` -> `{app}`. Both: `dist\Alo\*` -> `{app}`,
  `build\server.json`, `build\version.json` -> `{app}`.
- `[Icons]`: `{userstartup}\Alo` -> `{app}\Alo.exe` (this is how Alo starts at login), `{userprograms}\Alo`.
- `[UninstallRun]`: `schtasks.exe /Delete /TN "Alo keep-alive" /F`; `taskkill.exe /IM Alo.exe /F`.
  (Uninstall does not remove `%APPDATA%\Alo`, the Run key value, RustDesk or `C:\ProgramData\Alo`.)
- `PrepareToInstall` -> `StopAlo()`: `schtasks /Change /TN "Alo keep-alive" /DISABLE`, `schtasks /End /TN
  "Alo keep-alive"`, then 3 x (`taskkill /IM Alo.exe /F`, sleep 800 ms). Alo re-creates the task enabled
  when it next starts.
- `ssPostInstall`: (setup only) `AdminStep()`; then start `{app}\Alo.exe` (no wait) from code, so it also
  runs after a silent update.
- `AdminStep()` (setup only): skip if RustDesk is installed (`{commonpf64}\RustDesk\rustdesk.exe`) and no
  old install (`{commonpf64}\Alo\unins000.exe`). Status text `Setting up remote help, so your family can help
  from afar...`, filename label `Windows will ask if this is OK. Press Yes.`. Runs elevated (`runas`)
  `powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "{tmp}\setup_rustdesk.ps1"
  -Owner "<USERDOMAIN>\<user>" [-Msi "{tmp}\rustdesk.msi"] [-OldAlo "{commonpf64}\Alo"]`, waits; failure is
  only logged.
- `setup_rustdesk.ps1`: transcript to `C:\ProgramData\Alo\setup.log`. If -OldAlo: run its `unins000.exe
  /VERYSILENT /SUPPRESSMSGBOXES /NORESTART` and wait (this is the "uninstall of old versions": the earlier
  all-users Program Files install). If -Msi and RustDesk missing: `msiexec /i <msi> /qn
  CREATESTARTMENUSHORTCUTS="N" CREATEDESKTOPSHORTCUTS="N" INSTALLPRINTER="N"`. Wait up to 60 s for the
  RustDesk service, +3 s. Generate a 20-char password from
  `ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789` (CSPRNG, modulo), `rustdesk --password <pw>`,
  `rustdesk --option verification-method use-permanent-password`, read `--get-id` (10 tries, 2 s). Write
  `C:\ProgramData\Alo\rustdesk.json` `{"rustdesk_id","rustdesk_password"}` ASCII, ACL limited to SYSTEM,
  Administrators and the owner. Alo sends it on register and deletes it.
- Old-copy handling at runtime: `winutil.stop_old_installs()` kills a Program Files Alo still running.
- Installer `[Messages]` (verbatim): SetupWindowTitle `Setting up Alo`; SetupAppTitle `Alo`; WizardPreparing
  `Getting ready`; PreparingDesc `Getting this computer ready for Alo.`; WizardInstalling `Setting up Alo`;
  InstallingLabel `This takes a minute or two. You don't need to do anything.`; StatusExtractFiles `Copying
  Alo onto this computer...`; StatusCreateIcons `Adding Alo to the Start menu...`; StatusRunProgram
  `Starting Alo...`; WizardReady `Set up Alo`; ReadyLabel1 `Alo, the patient little helper, is ready to set
  up on this computer.`; ReadyLabel2b `Press Set up. It takes a minute or two, and Alo will say hello when
  it's done.`; ButtonInstall `&Set up`; FinishedHeadingLabel `Alo is ready`; FinishedLabel(NoIcons) `Alo is in
  the bottom corner of the screen. Press it, or say "Hey Alo", and ask anything.`; ClickFinish `Press Finish
  to close this window.`; ExitSetupTitle `Stop setting up Alo?`; ExitSetupMessage `Alo isn't set up yet. You
  can run this again any time.%n%nStop now?`.

### build.ps1
Params: `-ServerUrl` (required), `-RustDeskVersion 1.5.5`, `-WhisperModel small`, `-Version 0.1.0`.
Steps: venv + `pip install -r requirements.txt pyinstaller`; `python -m helper.models download build\models
<model>`; convert `openai/whisper-<model>` to CTranslate2 int8 in a throwaway venv (CPU torch,
`ctranslate2==<same version>`, transformers; copy tokenizer.json, preprocessor_config.json) replacing
`build\models\whisper-<model>`; write `build\server.json` `{"server_url": ...}` and `build\version.json`
`{"version": ...}` (ASCII); download RustDesk MSI
`https://github.com/rustdesk/rustdesk/releases/download/<v>/rustdesk-<v>-x86_64.msi` and its LICENCE (+ source
note); PyInstaller `--windowed --name Alo --icon installer\art\alo.ico` with collect-all for kokoro_onnx,
espeakng_loader, language_tags, faster_whisper, ctranslate2, onnxruntime, segments, misaki, jieba, pypinyin,
cn2an, proces, pycaw; collect-data phonemizer; sounddevice binaries; webrtcvad; `helper\fonts` data; entry
`run_helper.pyw`. Then ISCC twice (`/DAppVersion=<v>`, and with `/DUpdate`).

### publish.py (`python installer/publish.py <version>`)
Env `ALO_SERVER_URL`, `ALO_UPLOAD_TOKEN`. Endpoint base `<server>/upload/`, header `X-Upload-Token`,
UA `alo-build`, POST, 600 s timeout, 5 attempts with 5/10/15/20 s waits. Multipart R2 upload in 90 MiB parts:
`start?name=` -> `{id}`; `part?name=&id=&n=` (body = chunk) -> `{partNumber, etag}`; `done?name=&id=` (body =
JSON list of parts) -> `{size}` (must equal file size). Order: `Alo-Setup.exe`, then `Alo-Update.exe` as
`Alo-Update-<version>.exe`, then `put?name=latest.json` with `{"version","setup":{file,size,sha256},
"update":{file,size,sha256},"published"}` last, so a PC never sees a version whose file is missing. Server
accepts uploads only with a matching `UPLOAD_TOKEN` secret (timing-safe compare of SHA-256) and only the
three public file names.

### .github/workflows/build-windows.yml
Triggers: manual dispatch, tags `v*`. `windows-latest`, Python 3.12, `choco install innosetup`. Build:
`./installer/build.ps1 -ServerUrl "${{ vars.HELPER_SERVER_URL }}" -Version "0.1.${{ github.run_number }}"`.
Uploads artifact `Alo-Setup` (both exes). Publishes with publish.py only when ref is `refs/heads/main` or a
`v*` tag and the `ALO_UPLOAD_TOKEN` secret is set (note: push to main is not a trigger, so in practice
"main" publishing only happens on manual dispatch from main). Version scheme: `0.1.<run number>`.

---

## 16. Known bugs, races and TODOs (fix or consciously keep in the port)

1. **No locking on controller state.** `session`, `listening`, `holding`, `done_now`, `follow_up_until` are
   touched from the UI thread and 5+ worker threads. `on_help` sets nothing before spawning
   `_listen_then_ask`, which sets `listening = True` itself: two quick presses can start two recordings.
   `ask()` is check-then-set on `session` and is called from worker threads (`_handle_heard`,
   `_wait_for_internet`), so two sessions can start. Port: one state actor / mutex, set `listening` before
   spawning.
2. **Spoken settings may never apply.** `_spoken_setting` runs on a worker thread and uses
   `QTimer.singleShot(0/50, ...)`; a worker thread has no Qt event loop, so the change and the "Okay" reply
   likely never fire (verify on a real PC). Port: route through the core's command channel.
3. **`on_hold` during a session**: calls `stop_now()` (only sets `cancelled`) then listens immediately;
   `session` is still set until the session thread unwinds, so the new question is silently dropped by
   `ask()` if it finishes first.
4. **Updater blocked during quiet hours and pause.** `alo_is_idle` uses `can_hear_wake_word()`, which is
   false whenever `quiet_now()`; so a family with quiet hours 22:00-07:00 never gets night-time updates, the
   best time for them. Also blocked while voice setup is open.
5. **`check_updates()` bypasses guards**: calls `updater._check()` directly, ignoring `_busy`/`pending`, so a
   family "update" command during a scheduled check can download concurrently into the same `.part` file.
   It also works in source mode (start() is a no-op there but `_check` is not).
6. **Corrupt config = crash loop.** `config.load()` does not catch bad JSON and `save()` is not atomic; a
   truncated config.json crashes every start, and the keep-alive restarts it every 5 minutes. Same for
   `state.json` (`get_state` raises on bad JSON; written non-atomically, no lock, from UI and worker threads).
7. **Dead offline check in `begin()`**: `config_path().exists()` is always true because `load()` always saves.
   So an unpaired-but-offline PC on a later launch (not first_run in this process) starts the full helper with
   default settings; its Claude calls then fail with 403.
8. **Blocking network calls on the UI thread**: `remote.register()` and `remote.device_config()` in `begin()`
   (20 s timeout each) and `notify()` in `call_helper()` freeze the UI.
9. **Revocation is half-handled.** On live 4001: token deleted, scanner and wake stopped, button hidden, but
   the tray, hotkey (which still triggers listening), updater and stop watcher keep running, and nothing
   returns to pairing until restart. A revoked PC that reconnects later gets HTTP 403 on the WebSocket
   (not 4001) and retries with backoff forever. The WaitingWindow treats 401 as "no internet" forever.
10. **`help_key_push` rarely clears.** `PATCH /api/device/settings` does not trigger a live settings echo and
    the PATCH response is ignored, so the flag only clears on the next live hello (reconnect) with a matching
    key. Until then the push repeats on every start, and any family change to help_key is ignored.
11. **Weekly summary loses a week on failure** (timestamp stored before sending). The first run only sets a
    baseline.
12. `update_wake_word()` turning off does not clear `self.stop_word`; turning back on creates a new one (old
    one stopped, so harmless).
13. Scanner is started once at init from `cfg.scan_enabled`; its loop (`wait(cfg.scan_interval_seconds)`,
    skip while busy or covered) never re-reads `scan_enabled`, so the family turning the scam watch on or off
    takes effect only after a restart. After `revoked` it is stopped and never restarted.
14. `_wait_for_internet` resumes with `self.by_voice`, which reflects the most recent ask, not the original.
15. `_listen_for_follow_up` accepts a result up to 30 s after `follow_up_until` (odd but harmless).
16. `pause()` does not cancel an in-progress recording or session; `stop_now()` does not stop a recording.
17. `HelpKey.set`: if `RegisterHotKey` failed, `_thread` is non-None (dead), so setting the same key again
    never retries.
18. `restart()` relaunch uses `DETACHED_PROCESS` only; the RUNNING mutex is held until the old process exits,
    which is fine because the new process checks the lock file, not the mutex.
19. Right-Ctrl polling scans 254 virtual keys every 20-25 ms while Right Ctrl is down (cheap, but note it
    reads mouse buttons too, so a click while holding Right Ctrl counts as a combo, by design).
20. `_keep_her_company` reads `confirm._open` from a worker thread (benign race).
21. Config values from the server are assigned without type checks (`apply_server`); the server validates,
    but older stored rows may hold other keys (ignored) and `language` may be legacy ("English"), handled by
    `words.setting`.
22. UiWatchdog only logs; no recovery.
