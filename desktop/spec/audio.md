# Alo audio, voice and wake-word spec (port from Python to Tauri / Rust)

Source modules (read 14 Dec 2026): `helper/audio.py`, `helper/voice.py`, `helper/wake.py`, `helper/aec.py`,
`helper/voice_setup.py`, `helper/models.py`, the voice parts of `helper/config.py`, plus the wiring in
`helper/main.py` that decides when these run (ducking, `can_listen`, settings application). Everything here
runs on the PC; no audio leaves the computer.

Conventions in this doc:
- "monotonic" = Python `time.monotonic()` (seconds, float). Use `std::time::Instant` in Rust.
- Strings and regexes in code blocks are VERBATIM; keep them byte-for-byte (curly quotes, CJK punctuation).
- Python `re` semantics: `\w`, `\W`, `\b` are Unicode-aware (CJK characters are `\w`). In Rust use the
  `regex` crate (Unicode by default) except where a lookbehind/lookahead appears: those need `fancy-regex`
  or a rewrite (noted per regex).
- `re.match` = anchored at start only; `re.fullmatch` = whole string; `re.search` = anywhere.

---------------------------------------------------------------------------------------------------------

## 0. Overview and threads

```
            +-------------------- Ear (thread "ear") --------------------+
mic (MME) ->| read 960 samples -> feed(): split into 480-sample frames     |
            |   per channel: RMS + ChannelGate (webrtcvad mode 3 + floor) |
            |   learn best channel; optional echo-cancelled "clean" copy  |
            |   state ok/silent; level 0..1; talk_over_at; voice_at       |
            |   fan out Frame to every subscriber queue (max 400, drop)   |
            +-------------------------------------------------------------+
                  |                 |                     |
         WakeWatcher ("wake")  StopWatcher ("talk-over")  listen_once (caller thread) / VoiceSetup worker
         record_phrase(3,10)   record_phrase(2,8,clean)   record_phrase(8,25|60, hold/finish)
                  |                 |                     |
              Whisper (faster-whisper "small", int8, CPU) — one shared model, loaded on thread "whisper-load"

Speaker: thread "speaker" (Kokoro TTS: text -> sentences -> samples) and thread "speaker-out" (playback,
50 ms chunks, feeds EchoCanceller reference). Chimes: one short-lived thread "chime" per chime.
Windows volume/mute (pycaw/COM): ALL calls on a single dedicated thread "volume".
UI tick (main.py, every 80 ms): face state, ear-on indicator, ducking.
```

Global singletons in Python: `voice._ear` (the Ear), `voice._listener` (the Listener). `main.py` creates
the Ear once (`Ear(choice=lambda: cfg.mic_device)`, `voice.init_ear`, `ear.start()`), then
`voice.init_listener(cfg.stt_model, models_dir(), words.setting(cfg.language))`.

---------------------------------------------------------------------------------------------------------

## 1. Config (voice-related fields of `config.py`)

Stored in `%APPDATA%\Alo\config.json` (JSON, indent 2, UTF-8). `data_dir()` = `%APPDATA%\Alo` (fallback
`~/.config/Alo`), created if missing. `app_dir()` = folder of Alo.exe when frozen, else project root.

| field | default | notes |
|---|---|---|
| `speech_speed` | `0.9` | Kokoro speed; 1.0 normal, lower calmer. Settings slider 0.6..1.4 step 0.05. Spoken "slower"/"faster" changes by 0.1, clamped 0.6..1.4 (rounded to 2 dp). |
| `wake_word` | `True` | "Hey Alo" listening on/off |
| `chimes` | `True` | little sounds for listening / got it |
| `alo_volume` | `1.0` | Alo's own loudness multiplier on top of Windows volume. Slider 0.3..1.5 step 0.05. Spoken "louder"/"quieter" +/-0.2 clamped 0.3..1.5. |
| `end_pause` | `0.8` | seconds of quiet = she's finished. Slider 0.5..2.0 step 0.1 |
| `interrupt` | `True` | talk over Alo; enables echo canceller and StopWatcher interrupts |
| `auto_volume` | `True` | Alo may unmute / raise PC speaker + mic |
| `sentence_gap` | `0.25` | pause between sentences (s). Slider 0.0..1.0 step 0.05. NOTE: Speaker's own default is 0.15 but apply_local always overwrites with this. |
| `quiet_hours` | `"off"` | `"22:00-07:00"`: no wake-word listening then (button still works) |
| `night_quieter` | `True` | 21:00-07:00: Alo volume x0.7 |
| `voice_input` | `True` | local only; if False no listening at all, help key off |
| `tts_voice` | `"af_heart"` | Kokoro English voice (e.g. `bf_emma` British) |
| `tts_voice_zh` | `"zf_xiaoxiao"` | Kokoro Mandarin voice (owner's blind pick, 14 Dec 2026) |
| `voice_zh_v2` | `False` | one-time migration flag: on load, if not set and `tts_voice_zh == "zf_xiaobei"` -> `"zf_xiaoxiao"`; then set True and save |
| `stt_model` | `"small"` | Whisper model; `"base"` lighter. A `.en` suffix is stripped at runtime |
| `language` | `"en"` | `"en"`, `"zh"` or `"auto"`; normalised by `words.setting()` (below) |
| `mic_device` | `"auto"` | mic name or "auto" (best working, switches by itself) |
| `speaker_device` | `"auto"` | speaker name or "auto" = Windows default (follows headphones) |
| `speech_ratio` | `2.5` | ChannelGate.RATIO learned by voice setup |
| `wake_aliases` | `[]` | how Whisper writes her "Alo" (voice setup); max 8 kept |
| `voice_setup_last` | `""` | e.g. `"3/3 2026-12-13"` |

Server-synced keys include `speech_speed, wake_word, language, chimes, alo_volume, end_pause, interrupt,
auto_volume, sentence_gap, mic_device, speaker_device, quiet_hours, night_quieter` (also editable on the PC).
`tts_voice*`, `stt_model`, `speech_ratio`, `wake_aliases`, `voice_setup_last` are local only.

`words.setting(value)`: lowercase+strip; `"zh","zh-cn","chinese","mandarin","中文","普通话"` -> `"zh"`;
`"auto"` -> `"auto"`; anything else -> `"en"`.

### apply_local (main.py) — run at start and after any settings change
```
night = cfg.night_quieter and in_hours("21:00-07:00")
speaker.speed = cfg.speech_speed; speaker.gap = cfg.sentence_gap; speaker.device = cfg.speaker_device
speaker.volume = cfg.alo_volume * (0.7 if night else 1.0)
ChannelGate.RATIO = clamp(float(cfg.speech_ratio or 2.5), 1.8, 3.5)      # global, all gates
wake.set_aliases(cfg.wake_aliases)
speaker.echo = shared EchoCanceller if cfg.interrupt else None
ear.echo = speaker.echo
listener.end_pause = cfg.end_pause
help_key.set(cfg.help_key if cfg.voice_input else "off")
update_wake_word()            # start/stop WakeWatcher + StopWatcher
wake.end_pause = lambda: cfg.end_pause
```
A minute timer re-runs apply_local when the evening state flips. Changing `mic_device` also calls
`ear.switch_now()`.

`in_hours(window)`: fullmatch `\s*(\d{1,2}):(\d{2})\s*-\s*(\d{1,2}):(\d{2})\s*`; no match ("off") -> False;
window may wrap midnight.

---------------------------------------------------------------------------------------------------------

## 2. `audio.py` — the Ear (one microphone stream)

### 2.1 Constants
```
SR = 16000                 # Hz, all input
FRAME = 480                # 30 ms: what webrtcvad works on
READ = FRAME * 2 = 960     # read 60 ms at a time (also the stream blocksize)
SILENT_RMS = 1e-5          # below this on every channel: dead/virtual input
DEAD_AFTER = 8.0           # s of total silence before looking for another mic (auto mode only)
REFRESH_EVERY = 120.0      # s: look for newly plugged-in devices when idle
```
Regexes (case-insensitive):
```
VIRTUAL    = r"steam streaming|vb-audio|cable output|voicemeeter|stereo mix|what u hear|loopback|wave out|virtual|sound mapper|primary sound capture"
LIKELY_MIC = r"microphone|mic\b|headset|array|webcam|camera|usb audio|rode|yeti|blue|shure|麦克风|耳机"
UNFINISHED = r"(?:\b(?:and|but|or|so|um+|uh+|er+|the|a|an|to|of|with|my|your|because|then|like|if|when|is|it's|can you|could you|how do i)|然后|那个|就是|还有|嗯|呃|和|跟|把)\W*$"
```
(UNFINISHED is applied with `search` to the live partial transcript: "she hasn't finished her sentence".)

### 2.2 Device enumeration (MME host API only)
- Uses PortAudio via `sounddevice`. Only devices whose host API is named exactly `"MME"` are considered
  (if no MME host API exists, all host APIs are allowed). In Rust: `cpal` has no MME; options are
  PortAudio bindings (`portaudio-rs`) to keep identical device names/indices, or WASAPI via cpal with name
  matching. Device NAMES are persisted in config and reported to the family dashboard, so MME-style names
  (truncated to 31 chars by MME) matter for compatibility with existing `mic_device` values.
- `list_inputs(probe=False)`:
  - `default_in = sd.default.device[0]` (or -1 on error).
  - For each device index `i` with `max_input_channels > 0` and on MME: `Device(index=i, name, channels=min(max_input_channels, 8), is_default = (i == default_in))`.
  - If `probe`: for each device, open an input stream (see 2.3), read `FRAME` samples and discard ("let it
    settle"), then read `int(SR*0.5)` = 8000 samples; `rms[c] = sqrt(mean(x[:,c]^2))` per channel. On any
    exception: `error = str(e)[:120]`.
  - Stable sort: default device first.
- `Device.dead` = no error AND rms non-empty AND `max(rms) < SILENT_RMS`.
- `Device.score()` (higher better): error -> `-1000`; dead -> `-500`; else start 0, VIRTUAL match `-200`,
  LIKELY_MIC match `+20`, is_default `+10`.
- `list_outputs()`: names of MME devices with `max_output_channels > 0`.
- `output_index(name)`: `None` if name empty or `"auto"` (= Windows default, follows headphones). Else first
  MME output device with exactly that name; result (including None) cached in `_out_cache` by name
  ("asking PortAudio can take a while; chimes need it at once").
- `_refresh_device_list()`: clears `_out_cache`, then `sd._terminate(); sd._initialize()` (PortAudio only
  sees devices that existed at init; restart to see new ones; device numbers change). Errors ignored.

### 2.3 Stream
`InputStream(device=index, samplerate=16000, channels=dev.channels, dtype=float32, blocksize=960)`.
`stream.read(960)` returns `(960, channels)` float32 (blocking).

### 2.4 Picking a device: `Ear.pick()`
```
devices = list_inputs(probe=True)
want = choice()                     # cfg.mic_device
if want and want != "auto":
    first device with name == want and no error -> return it
    else log.warning("chosen microphone %r not found; choosing automatically", want)
ranked = sort by score desc
return ranked[0] if ranked and ranked[0].score() > -500 else None
```
So a dead (-500) or erroring device is never auto-picked; a virtual input (-200 range) can be.

### 2.5 ChannelGate (speech decision per channel per 30 ms frame)
```
BLOCK = 10, BLOCKS = 15           # floor = min over last 15 blocks of 10 frames (0.3 s each) ~ 4.5 s
RATIO = 2.5                       # class-wide; set by apply_local to clamp(cfg.speech_ratio,1.8,3.5)
state: floor: Option<f32> = None, block: Vec<f32>, mins: deque(maxlen=15), voiced_frames, frames

learn(rms):
    block.push(rms)
    if len(block) >= 10: mins.push(mean(block)); block.clear(); floor = min(mins)
    elif floor is None: floor = rms

call(x: 480 samples f32, rms) -> bool:
    learn(rms)
    floor_v = max(floor or rms, 1e-5)          # NB Python `or`: floor==0.0 also falls back to rms
    loud = rms > max(0.0025, floor_v * RATIO) and len(mins) >= 2     # ~0.6 s to learn the room first
    if not loud: voiced = False
    elif vad available:
        voiced = vad.is_speech(int16 bytes of clip(x,-1,1)*32767 (truncate toward zero), 16000)
        on exception: voiced = rms > max(0.006, floor_v*3)
    else: voiced = rms > max(0.006, floor_v*3)
    frames += 1; voiced_frames += voiced
    return voiced
```
webrtcvad: `Vad(3)` (most aggressive mode), 16 kHz, 30 ms frames. If it can't load: `log.warning("voice detector unavailable; using loudness only")` and use the loudness fallback. Rust: `webrtc-vad` crate (`VadMode::VeryAggressive`).

### 2.6 Ear state and fields
- `state`: `"starting"` (initial) | `"ok"` | `"silent"` | `"no_microphone"`. `_set_state` calls
  `on_change()` only when the value changes. main.py logs `"microphone state: %s (%s)"` and, if currently
  listening and state is silent/no_microphone, shows `words.t("mic_silent")` / `words.t("no_mic")`.
- `level` 0..1 (for the ring around Alo / meters).
- `channel` (learned channel index of her voice), `_speech_energy: map<channel, f32>`.
- `device`, `devices` (last probe list), `echo` (shared EchoCanceller or None), `talk_over_at`,
  `voice_at` (monotonic of last voiced frame), `quiet: fn()->bool` (main sets to `speaker.idle`: nothing
  playing, safe to restart PortAudio), `_clean_gate` (a separate ChannelGate for the echo-cancelled signal),
  `_switch` event, `_stop` event, `_phrases` (count of active record_phrase calls; informational).

### 2.7 Stream lifecycle: `Ear._run()` (thread "ear", daemon)
```
recheck = False
loop until stop:
    if recheck and device is not None and choice() == "auto":
        names = [d.name for d in list_inputs(probe=False)]
        if names == [d.name for d in self.devices] and device.name in names:
            dev = device                 # nothing new plugged in: don't re-probe
        else: dev = pick()
    else: dev = pick()
    recheck = False
    if dev is None:
        set_state("no_microphone"); stop.wait(5); _refresh_device_list(); continue
    if device is None or dev.name != device.name:
        log.info("microphone: %s (%d channel%s)", name, channels, "s" if channels > 1 else "")
        channel = 0; speech_energy.clear()
    device = dev
    gates = [ChannelGate(vad) for each channel]       # fresh gates every (re)open
    switch.clear(); opened = now
    try:
        open stream; set_state("ok")
        while not stop and not switch:
            data = stream.read(960)
            now = monotonic(); feed(data, now - len(data)/SR)
            if state == "silent" and choice()=="auto" and now - (silent_since or now) > DEAD_AFTER(8):
                log.info("microphone has gone silent; looking for another"); break
            if now - opened > 120 and now - voice_at > 3 and quiet() and choice()=="auto":
                recheck = True; break       # routine look for new mics
    except any error (unplugged, taken by another app, PaErrorCode...):
        log.warning("microphone stopped (%s); trying again", e); stop.wait(1)
    if quiet(): _refresh_device_list()      # PortAudio restart only when nothing is playing
```
Notes:
- There is no explicit PaErrorCode switch: ANY exception from open/read is treated the same (log, wait 1 s,
  re-pick with a full probe). Typical ones: `PaErrorCode -9988` (stream closed / device unplugged),
  `-9985` (device unavailable / in use), `-9996` (invalid device after PortAudio restart).
- Each re-pick probes every input for 0.5 s each (can take several seconds with many devices).
- `silent_since` is NOT reset on reopen (feed resets it on the first non-silent frame).
- With a fixed (non-auto) mic, silence never triggers switching and routine rechecks never happen.
- `switch_now()` sets `_switch`: the inner loop exits after the current read, then re-picks.
- `stop()` sets `_stop` (the thread exits after the current read).
- `start()` spawns the thread.

### 2.8 `Ear.feed(data, t0)` — per read
```
if data is 1-D: make it (n,1)
if len(gates) != channels: gates = new gates per channel
for i in 0, 480, ... while i+480 <= len(data):
    x = data[i:i+480]                                  # (480, ch)
    rms[c] = sqrt(mean(x[:,c]^2))
    voiced[c] = gates[c](x[:,c], rms[c])
    if any(voiced): voice_at = monotonic()
    for c voiced: speech_energy[c] = speech_energy.get(c,0)*0.98 + rms[c]
    if speech_energy non-empty: channel = argmax(speech_energy)
    f = Frame(t = t0 + i/SR, samples = x, voiced, rms)
    if echo is not None:
        f.clean = echo.process_mic(x[:, channel], f.t)          # f32 480
        cr = rms(f.clean)
        f.clean_voiced = clean_gate(f.clean, cr) if cr > 1e-6 else False
        if f.clean_voiced and echo.working and echo.playing_near(f.t):
            talk_over_at = f.t                                   # she spoke while Alo talked
    g = gates[channel]
    level = 0.0 if not voiced[channel] else min(1.0, rms[channel] / max(0.02, (g.floor or 0) * 12))
    if max(rms) < SILENT_RMS:
        if silent_since is None: silent_since = f.t
        elif f.t - silent_since > 3: set_state("silent")
    else:
        silent_since = None
        if state == "silent": set_state("ok")
    if f.t - diag_at > 60:                      # once a minute; levels only, never content
        diag_at = f.t
        log.info("hearing: " + "; ".join(
          f"input {c+1} level {r:.4f} background {(g.floor or 0):.4f} speech {g.voiced_frames/max(1,g.frames):.0%}"
          for each channel) + f"; using input {channel+1}")
        reset every gate's voiced_frames = frames = 0
    for each subscriber queue: put_nowait(f); if full (400) drop silently
```
Frame: `{ t: f64 (monotonic), samples: (480,ch) f32, voiced: Vec<bool>, rms: Vec<f32>, clean: Option<Vec<f32>>, clean_voiced: bool }`.

Known quirk: the learned `channel` never decays to a new channel quickly (0.98 decay only applies on voiced
frames for that channel). `clean_gate` is a single gate regardless of channel changes.

### 2.9 Subscriptions
`subscribe()` -> bounded queue (maxsize 400 frames = 12 s); `unsubscribe(q)`. Fan-out copies the frame
reference to every subscriber. Rust: `crossbeam_channel::bounded(400)` with `try_send`, Frame in `Arc`.

### 2.10 `Ear.record_phrase(...)` — one utterance
Signature: `record_phrase(timeout, phrase_limit, end_pause=0.8, partial=None, use_clean=False,
on_audio=None, cancelled=lambda: False, until=None, finish=None) -> Optional[f32 mono 16 kHz]`.

```
q = subscribe(); phrases += 1
start = monotonic()
pre = deque(maxlen=10)        # 300 ms before she started
recent = deque(maxlen=8)      # voiced flags of the last 240 ms
frames = []; quiet = 0.0
loop:
    if cancelled(): return None
    if until is not None and until() and q.empty():          # hold-to-talk released, all heard frames consumed
        return mono(frames, use_clean) if frames else None
    if finish is not None and finish() and q.empty():         # she pressed Done
        return mono(frames, use_clean) if frames else None
    f = q.get(timeout=0.5)
      on timeout: if not frames and monotonic()-start > timeout: return None; continue
    v = f.clean_voiced if (use_clean and f.clean is not None) else any(f.voiced)
    if not frames and until is not None:                      # holding: everything counts
        frames = list(pre) + [f]; continue                    # (pre is always empty on this path)
    if not frames:
        pre.push(f); recent.push(v)
        if sum(recent) >= 4: frames = list(pre)               # ~120 ms speech within last 240 ms -> start
        elif f.t - start > timeout: return None
        continue
    frames.push(f)
    if on_audio: on_audio(mono(frames))                       # NB: not use_clean; called every frame
    quiet = 0.0 if v else quiet + 480/16000
    need = end_pause * (1.8 if partial is not None and UNFINISHED.search(partial() or "") else 1.0)
    if (until is None and quiet >= need) or frames[-1].t - frames[0].t > phrase_limit: break
return mono(frames, use_clean)
finally: phrases -= 1; unsubscribe(q)
```
Semantics to preserve:
- Speech start: >= 4 voiced frames among the last 8; the 10 pre-roll frames (incl. the triggering ones) are kept.
- End: `end_pause` s of consecutive unvoiced frames, x1.8 if the live partial transcript ends with an
  UNFINISHED word ("...and", "um", 然后...). Or total length > `phrase_limit` s.
- Hold-to-talk (`until` given): recording starts at the first frame received (no speech gate), never ends on
  silence, ends when `until()` is true and the queue is drained (or phrase_limit). If released before any
  frame arrived, returns None.
- `finish` (Done button): returns what was heard so far (or None if speech hadn't started) once the queue is
  drained. Works in both normal and hold modes.
- The trailing silence (end_pause worth) is included in the returned audio.
- Performance note: `on_audio(mono(frames))` re-concatenates everything every 30 ms (O(n^2)); a port should
  keep a growing buffer.

`_mono(frames, use_clean)`:
- if use_clean and every frame has `clean`: concatenate clean.
- if 1 channel: concatenate channel 0.
- else score[c] = sum of rms[c] over frames where voiced[c]; pick argmax if max>0 else `self.channel`;
  concatenate that channel.

### 2.11 Chimes
```
_tone(parts, rate=24000, volume=0.18):
  for (freq, dur) in parts:
      t = arange(int(rate*dur)) / rate
      env = min(1, min(t/0.012, (dur - t)/0.04))            # 12 ms attack, 40 ms release
      seg = sin(2π f t)*env*0.8 + sin(4π f t)*env*0.2        # fundamental + 2nd harmonic
  concat * volume -> f32

CHIMES = {
  "listening": [(659.3, 0.09), (987.8, 0.12)],   # E5 -> B5 rising: "I'm listening"
  "heard":     [(987.8, 0.08), (740.0, 0.11)],   # falling: "got it"
  "missed":    [(392.0, 0.12), (349.2, 0.16)],   # low: "didn't catch that"
}
chime(kind, volume=1.0, device=None) -> seconds:
  samples = _tone(CHIMES[kind]) * clamp(volume, 0.0, 1.5)
  spawn thread "chime": OutputStream(24000 Hz, mono, f32, device) write all; errors -> debug log
  return len(samples)/24000            # listening 0.21 s, heard 0.19 s, missed 0.28 s
```
main.py wrapper `_chime(kind)`: returns 0.0 and plays nothing if `cfg.chimes` is False; else
`chime(kind, cfg.alo_volume, output_index(cfg.speaker_device))`. Before listening, main sleeps
`chime_len + 0.05` s so the chime isn't heard as her voice. Chimes do not feed the echo canceller and are
not affected by night volume or ducking.

### 2.12 Windows volume and mute (pycaw / Core Audio)
COM objects must stay on the thread that created them (13 Dec: releasing a volume object on another thread
caused an access violation that crashed the app). So EVERY volume call is submitted to one dedicated
single-thread executor (`ThreadPoolExecutor(1, thread_name_prefix="volume")`, created lazily) and the caller
waits up to 5 s for the result.

- `_endpoint(mic)`: `CoInitialize()`; default capture endpoint (`GetMicrophone`) if mic else default render
  endpoint (`GetSpeakers`); None if absent; `IAudioEndpointVolume` (via `.EndpointVolume` or
  `Activate(IID_IAudioEndpointVolume, CLSCTX_ALL)`). Rust: `windows` crate, `IMMDeviceEnumerator::GetDefaultAudioEndpoint(eRender|eCapture, eConsole)` -> `Activate::<IAudioEndpointVolume>`.
- `sound_state(mic=False) -> Option<(muted: bool, volume: f32 0..1)>` = `(GetMute(), GetMasterVolumeLevelScalar())`; any error -> None (debug log "couldn't read the volume").
- `fix_sound(mic=False, at_least=0.5) -> bool`: if muted -> `SetMute(0)`; if scalar < at_least -> set to at_least; returns whether anything changed; error -> False (debug log "couldn't change the volume").

How main.py uses them (strings from `words.py`):
- Before Alo talks (`_check_sound`): if `muted or vol < 0.12`: if `auto_volume` and `fix_sound(at_least=0.5)`
  -> log "sound was off; turned it up", show + say `sound_fixed`; else show `sound_off`.
- Before listening (`_check_mic`) -> usable?: if mic muted: if auto_volume and `fix_sound(mic=True, at_least=0.3)`
  -> log "microphone was muted; turned it on", show `mic_unmuted`; else show `mic_muted`, return False.
  If ear.state == "no_microphone": show `no_mic`, return False. If "silent": show `mic_silent` (still True).
- Spoken "louder" with auto_volume: `fix_sound(False, 0.5)` on a background thread.

```
"sound_fixed": ("Your sound was off, so I turned it up so you can hear me.", "电脑的声音关了，我把它调大了，这样您能听到我。")
"sound_off":   ("Your computer's sound is off, so you won't hear me. Click the speaker by the clock to turn it on.",
                "电脑的声音关了，您听不到我说话。请点时钟旁边的小喇叭打开声音。")
"mic_unmuted": ("Your microphone was muted, so I turned it on.", "您的麦克风被静音了，我把它打开了。")
"mic_muted":   ("Your microphone is muted, so I can't hear you.", "您的麦克风静音了，我听不到您说话。")
"mic_silent":  ("I can't hear anything from the microphone. Is it plugged in and switched on?",
                "我听不到麦克风的声音。请看看麦克风有没有插好、打开。")
"no_mic":      ("I can't find a microphone. You can still type to me below.", "我找不到麦克风。您还可以在下面打字问我。")
```

---------------------------------------------------------------------------------------------------------

## 3. `aec.py` — EchoCanceller (talk-over support)

Partitioned-block frequency-domain adaptive filter (PBFDAF), ~0.4 s echo path. One instance shared by
Speaker (reference in) and Ear (mic in). Only active when `cfg.interrupt` is True.

```
SR = 16000
__init__(block=480, partitions=14, step=0.35):
  N=480, P=14, mu=0.35, bins = N+1 = 481
  W = zeros((14, 481), complex128)     # learned echo path
  X = zeros((14, 481), complex128)     # recent reference spectra
  xbuf = zeros(960)
  power = full(481, 1e-6)
  _ref = []                            # list of (first_sample_number: i64, audio f64 @16k)
  erle = 0.0 (dB), best = 0.0
```
- `add_reference(samples, rate, started)`: flatten to f64; if rate != 16000, linear resample
  (`n = int(len*16000/rate)`; `np.interp(linspace(0, len-1, n), arange(len), x)`); append
  `(round(started*16000), x)`; keep only the last 200 entries (~10 s of 50 ms pieces). Locked.
- `_reference(first, n)`: zeros(n) plus the overlap of every stored piece, summed.
- `working` = `best > 10` (dB): the filter has shown it removes most of Alo's voice in this room.
- `playing_near(t)`: idx = round(t*16000); true if any piece satisfies
  `start - 1600 <= idx <= start + len + 8000` (100 ms before to 500 ms after).
- `process_mic(d, t)`: if not playing_near(t) return d unchanged (as f32); else
  `x = _reference(round(t*16000), len(d))`, return `process(x, d)` as f32.
- `process(x, d)` (len must equal N else error "block size"):
```
xbuf = concat(xbuf[N:], x)                 # 960
Xk = rfft(xbuf)                            # 481 bins
X = roll(X, 1, axis=0); X[0] = Xk
y = irfft(sum_p(W[p]*X[p]), 960)[N:]       # last 480
e = d - y
ed, ee, ex = d·d, e·e, x·x
if ed > 1e-10:
    erle = 0.9*erle + 0.1*10*log10(ed / max(ee, 1e-12))
    best = max(best*0.999, erle)
talking_over = erle > 6 and ee > 0.5*ed and ed > 1e-8
if ex > 1e-9 and not talking_over:           # adapt only while Alo plays and she isn't talking
    power = 0.85*power + 0.15*|Xk|^2
    E = rfft(concat(zeros(N), e))
    G = mu * conj(X) * E / (P*power + 1e-8)  # (14,481)
    g = irfft(G, 960, axis=1); g[:, N:] = 0  # causal, right length
    W += rfft(g, axis=1)
return e
```
Rust: `realfft`/`rustfft`. Timing alignment relies on both sides using the same monotonic clock: the mic
frame time is `read_return_time - read_len/SR + i/SR`, the reference time is `stream_open_time + i/rate`
(the open time is taken right after opening the output stream, ignoring device latency; the adaptive filter
absorbs up to ~14*30 ms = 420 ms of delay).

### Ducking and talk-over (main.py `_tick`, every 80 ms)
```
if ear and not speaker.idle and monotonic() - ear.talk_over_at < 0.6: speaker.duck = 0.3
elif speaker.duck < 1.0: speaker.duck = min(1.0, speaker.duck + 0.08)    # ~0.9 s ramp back
```
`talk_over_at` is only updated when the clean signal is voiced AND `echo.working` AND Alo is playing near
that time, so until the filter converges in this room Alo never ducks for itself.

---------------------------------------------------------------------------------------------------------

## 4. `voice.py` — Speaker (TTS), Listener (Whisper), helpers

### 4.1 Speaker (Kokoro ONNX)
Constructor: `Speaker(voice="af_heart", speed=0.9, models_folder=None, voice_zh="zf_xiaoxiao")`; main
passes `cfg.tts_voice, cfg.speech_speed, voice_zh=cfg.tts_voice_zh`.

Fields: `recent` (last 4 sentences queued for playback), `device="auto"`, `volume=1.0`, `gap=0.15`,
`duck=1.0`, `on_sentence(text)` callback (captions/highlight; main wires it to a Qt signal), `echo`,
`last_sound_at` (monotonic), `first_sound_after` (dict, UNUSED dead field), queues `_q` (gen, text, play)
and `_audio` (gen, samples, rate, sentence), `_lock`, `_gen` (generation; bumped by stop),
`_busy` counter, `_idle` event (initially set), `_playing` event, `_cache`, `_tts`, `_zh`.
`CACHE_MAX = 64`, `CACHE_LEN = 80`.

Threads started in the constructor:
1. **"speaker"** (`_make_loop`): loads Kokoro (`ensure_kokoro(models_folder or models_dir())`,
   `Kokoro(model_path, voices_path)`); on failure `log.exception("text-to-speech unavailable")` and keep
   running with no voice (texts are consumed silently). Loop:
```
gen, text, play = _q.get()
try:
  for sentence in (split_sentences(text) if tts and text else []):
      if gen != _gen: break
      samples, rate = _make(sentence)
      if play: recent = (recent + [sentence])[-4:]
      if play and _add(gen, +1): _audio.put((gen, samples, rate, sentence))
except: log.exception("speech failed")
finally: if play: _add(gen, -1)
```
2. **"speaker-out"** (`_play_loop`):
```
gen, samples, rate, sentence = _audio.get()
if gen != _gen: continue                          # NB: does NOT decrement _busy (stop() zeroed it)
_playing.set()
try:
  out = clip(samples * volume, -1, 1)             # volume read once per sentence
  chunk = int(rate*0.05)                          # 50 ms: stop at once, duck mid-sentence
  open OutputStream(rate, mono, f32, device=output_index(self.device))
  started = monotonic(); last_sound_at = started; on_sentence(sentence)
  for i in 0..len step chunk:
      if gen != _gen: break
      piece = out[i:i+chunk] * duck               # duck read per chunk
      if echo: echo.add_reference(piece, rate, started + i/rate)
      stream.write(piece)                         # blocking
  close stream
  wait gap seconds in 30 ms sleeps, abort early if gen changes   (uses wall clock time.time)
  last_sound_at = monotonic()
except: log.exception("playing speech failed")
finally: _playing.clear(); _add(gen, -1)
```
A new output stream is opened per sentence (so the device choice / Windows default is re-evaluated each
sentence).

`_add(gen, n)` (locked): if gen != _gen return False; busy += n; if busy > 0 clear idle else busy = 0, set
idle; return True.

`_make(sentence)`: cache key `(sentence, voice, voice_zh, speed)`; on hit return cached `(samples, rate)`.
`voice, lang = voice_for(sentence, ...)`. If lang == "cmn": phonemes = `_chinese_phonemes(sentence)`; if
phonemes: `tts.create(phonemes, voice=voice, speed=speed, is_phonemes=True)` else
`tts.create(sentence, voice=voice, speed=speed, lang=lang)`. Cache only if `len(sentence) <= 80`; evict the
oldest inserted entry when at 64. Kokoro returns 24000 Hz float32.

`voice_for(sentence, voice, voice_zh)`: if sentence contains any char in `[㐀-鿿]` ->
`(voice_zh, "cmn")` else `(voice, "en-us")`. So a mixed sentence with any CJK goes wholly to the Mandarin voice.

`_chinese_phonemes`: lazily `misaki.zh.ZHG2P()`; on failure `log.exception("Chinese pronunciation
unavailable")`, remember False, return None (fallback to Kokoro's own G2P). Result: `out[0]` if tuple else
`out`. Rationale (verbatim from docstring, for reference): Kokoro's own step reads Chinese "almost like
English (Whisper could only make out about half of it)"; misaki's gave 97% Whisper read-back. Rust port:
misaki has no Rust version; options: bundle a Python sidecar for zh G2P, port ZHG2P (jieba + pypinyin +
tone sandhi -> Bopomofo-like phonemes), or precompute.

`split_sentences(text)`:
```
parts = re.split(r"(?<=[.!?])\s+|(?<=[。！？])\s*", text.strip())
return [p for p in parts if p and p.strip()]
```
(Split after `.`/`!`/`?` followed by whitespace, or after `。！？` with optional whitespace. Lookbehind:
needs `fancy-regex` or a hand-written splitter.)

Public API:
- `say(text, wait=False)`: gen = current; if `_add(gen, 1)`: `_q.put((gen, text, True))`; if wait: `wait()`.
- `warm(*texts)`: `_q.put((_gen, text, False))` each — synthesise into cache without playing (main warms
  `greet` and `looking_say` in both languages at startup).
- `wait(timeout=120)`: wait for idle.
- `wait_quiet(timeout=30)`: wait for idle; if it became idle (not timed out) sleep 0.35 s more ("a breath",
  so the mic doesn't hear Alo).
- `said_lately()`: `" ".join(recent)` (used by StopWatcher to tell Alo's own "stop" from hers).
- `stop()`: locked: `_gen += 1; _busy = 0; _idle.set()`. Current playback breaks within one 50 ms chunk;
  queued texts/sentences of the old generation are dropped.
- `idle` property: `_idle.is_set()`.

Kokoro voices actually used: English default `af_heart` (configurable, e.g. `bf_emma`), Mandarin
`zf_xiaoxiao` (old default `zf_xiaobei`, migrated). Speed = `cfg.speech_speed`.

### 4.2 Whisper prompts and echo filter
```python
# Steers Whisper towards simplified characters and Alo's name
PROMPTS = {("zh", True): "嘿，阿洛。以下是普通话的句子。", ("zh", False): "以下是普通话的句子。",
           ("en", True): "Hey Alo.", ("en", False): None}

# Whisper sometimes "hears" its own prompt in noise
_ECHO = re.compile(r"以下是普通话的句子[。.]?|这也是普通话的句子[。.]?")
```
Key = (language, wake). `None` means no initial_prompt.

### 4.3 `louder(audio, target=0.1, cap=30.0)`
```
n = len(audio) // 480 * 480; if n == 0 return audio
loud = max over 480-sample blocks of block RMS (first n samples)
gain = min(cap, target/loud) if loud > 0 else 1.0
return audio if gain <= 1.0 else clip(audio*gain, -1, 1) as f32
```
Never turns down. Applied before every Whisper call and before Silero. (Measured on a ZOOM H6, 13 Dec: room
noise still reads as nothing, and "阿洛，现在几点了" comes through.)

### 4.4 `speech_seconds(audio)` (Silero VAD prefilter for the wake check)
`get_speech_timestamps(louder(audio), VadOptions(min_speech_duration_ms=200))` from faster-whisper, sum of
`(end-start)` / 16000. Any exception -> 99.0 (let Whisper decide). faster-whisper bundles
`assets/silero_vad_v6.onnx`; VadOptions defaults (installed version): `threshold=0.5, neg_threshold=None,
min_speech_duration_ms=0 (overridden to 200), max_speech_duration_s=inf, min_silence_duration_ms=2000,
speech_pad_ms=400`. Note the 400 ms padding each side inflates spans (and is clipped to audio bounds), which
the 0.3 s threshold in the wake check was tuned against. Rust: run the same ONNX with `ort` and port
`get_speech_timestamps` faithfully.

### 4.5 Listener (faster-whisper)
`Listener(model="small", models_folder=None, language="en")`:
- `model_name = model.removesuffix(".en")` (English-only models can't hear Mandarin).
- `language`: "en" | "zh" | "auto" (set via `voice.set_language(words.setting(cfg.language))`).
- `last_language` (lang of last successful non-wake transcript), `last_confidence` (avg logprob),
  `end_pause = 0.8` (overwritten by cfg), `heard_at`.
- Model loads in background thread "whisper-load"; `_get_model()` is lock-guarded lazy load:
  `WhisperModel(whisper_path(folder, model_name), device="cpu", compute_type="int8")`. Rust: whisper.cpp
  (`whisper-rs`) or CTranslate2 bindings; model format differs (see models section).

`which_language(audio)`: if language in (en, zh) return it; else `detect_language(audio)` probs ->
`"zh" if p["zh"] > p["en"] else "en"`.

`other_language()`: `{"zh": "en", "en": "zh"}.get(language)` -> None for "auto".

`transcribe(audio, wake=False, beam=None, language=None) -> Optional[str]`:
```
audio = louder(audio)
lang = language or which_language(audio)
segments = model.transcribe(audio, language=lang, beam_size = beam or (1 if wake else 3),
                            vad_filter=True, condition_on_previous_text=False,
                            initial_prompt=PROMPTS[(lang, wake)])
if wake: drop segments where avg_logprob < -1.0 AND no_speech_prob > 0.4
text = _ECHO.sub("", join_segments(s.text.strip() for s in segments)).strip()
last_confidence = mean(avg_logprob of kept segments) if any else -9.0
if text and not wake: last_language = lang
return text or None
```
Other faster-whisper defaults in effect (not overridden): temperature fallback
`[0.0, 0.2, 0.4, 0.6, 0.8, 1.0]`, `compression_ratio_threshold=2.4`, `log_prob_threshold=-1.0`,
`no_speech_threshold=0.6`, `vad_filter` with default VadOptions (4.4 defaults, min_speech 0).

`quick(audio) -> str` (live partial transcript while she talks): lang = language if en/zh else
`last_language or "en"`; `transcribe(louder(audio), language=lang, beam_size=1, vad_filter=False,
condition_on_previous_text=False, without_timestamps=True, initial_prompt=PROMPTS[(lang, False)])`;
returns `join_segments(...)` (no _ECHO strip); any error -> "".

`join_segments(parts)`: concatenate non-empty parts; glue "" if the previous output's last char and the
next part's first char are both CJK (`[㐀-鿿]`), else " "; strip.

`listen_once(timeout=8, phrase_limit=25, live=None, until=None, end_pause=None, finish=None)`:
```
if no ear: return None
shown = {text: "", busy: False, at: 0}
on_audio(audio):            # rough transcript at most every 0.7 s, one at a time, only after 0.6 s of audio
    if live is None or busy or monotonic()-at < 0.7 or len(audio) < 16000*0.6: return
    busy = True; at = now
    spawn thread: text = quick(audio); if text: shown.text = text; live(text); finally busy = False
audio = ear.record_phrase(timeout, phrase_limit, end_pause = end_pause or self.end_pause,
                          partial = lambda: shown.text, on_audio = on_audio,
                          cancelled = lambda: False, until = until, finish = finish)
   exception -> log.exception("recording failed"); return None
heard_at = monotonic()
if audio is None: return None
t0 = now; text = transcribe(audio)          # careful pass: beam 3, wake=False
log.info("timing: %.1fs of speech read in %.2fs", len(audio)/16000, elapsed)
exception -> log.exception("transcription failed"); return None
return text
```
Note the `partial` callback (for the UNFINISHED end-pause extension) only works when `live` is given,
since `shown.text` is only filled by live transcripts.

Module functions: `record_phrase(timeout, phrase_limit, silence_after=0.8, **kw)` -> `ear.record_phrase(...,
end_pause=silence_after, **kw)` or None if no ear; `init_ear`, `ear()`, `init_listener(model, folder,
language)`, `set_language(lang)`, `listen_once(...)` (None if no listener), `listener()`.

How main.py calls listen_once:
- Button / wake without question (`_listen_then_ask`): check mic; if chimes: sleep `chime("listening")+0.05`;
  else `speaker.say(greet, wait=True)`. If hold and already released -> return. Then
  `listen_once(timeout=8, phrase_limit=60 if hold else 25, live=..., until=(lambda: not holding) if hold
  else None, finish=lambda: done_now)`. The Done button sets `done_now = True` (only when listening and not
  holding). Press-and-hold calls `speaker.stop()` first.
- "Did you say...?" check (confidence `< UNSURE = -1.0` and len > 2): `listen_once(timeout=6, phrase_limit=20, live=...)`.
- Follow-up after a spoken answer: `speaker.wait_quiet(120)` then `listen_once(timeout=FOLLOW_UP_SECONDS=8, phrase_limit=25, live=...)`; only question-like text counts.
- Confirm yes/no window: `wait_quiet()` then `interpret_yes_no(listen_once(timeout=8, phrase_limit=5))`.
- Missed -> `missed_until = now+2`, chime "missed", status `didnt_catch`.
- Strings: `"greet": ("Yes? What can I help with?", "我在。要帮你做什么？")`,
  `"listening_now": ("Listening... go ahead.", "我在听，您说吧……")`,
  `"didnt_catch": ("I didn't catch that. Type it below, or click me and try again.", "我没听清楚。可以在下面打字，或者点我再说一次。")`,
  `"still_listening": ("Still listening, if there's anything else...", "我还在听，还有别的吗……")`,
  `"did_you_say": ("I'm not sure I heard that right. Did you say: {q}?", "我不太确定听清了。您是说：{q}？")`,
  `"say_again": ("Sorry. Please tell me again.", "不好意思，请再说一遍。")`,
  `"stopped": ("Stopped.", "停下了。")`.

### 4.6 Yes / no
```python
YES_WORDS = {"yes", "yeah", "yep", "ok", "okay", "sure", "please", "go ahead", "do it"}
NO_WORDS = {"no", "nope", "stop", "don't", "dont", "cancel", "wait"}
# Chinese "no" words are checked first, because 不 turns a yes into a no (好 / 不好, 要 / 不要)
ZH_NO = ("不", "别", "没", "停", "取消", "等一下", "等等", "算了")
ZH_YES = ("好", "是", "对", "可以", "行", "要", "嗯", "做吧", "来吧", "没问题", "没事")
```
`interpret_yes_no(text) -> Option<bool>`: empty -> None. If contains CJK (`[㐀-鿿]`): contains
"没问题" or "没事" -> True; any ZH_NO substring -> False; any ZH_YES substring -> True (falls through to the
English check otherwise). English: `low = lower(text)`; `words = set(re.sub(r"[^\w' ]", " ", low).split())`;
`words ∩ NO_WORDS` -> False; `words ∩ YES_WORDS` or any multi-word YES phrase ("go ahead", "do it") as a
substring of low -> True; else None.

---------------------------------------------------------------------------------------------------------

## 5. `wake.py` — "Hey Alo", stop, talk-over

### 5.1 Patterns (verbatim)
```python
# How Whisper tends to write "Alo" when it hears it
NAME = r"(?:alo|aloe|allo|alow|arlo|halo|hallo|a\s?low)"
GREETING = r"(?:hey|hi|hiya|hello|ok|okay|oi|oh)"
_WAKE = re.compile(rf"^\W*(?:(?:um|uh|er|so|right)\W+)?(?:{GREETING}\W+{NAME}|{NAME})(?![\w-])\W*", re.I)
# These names alone are ordinary words, so they only count after a greeting
_BARE_OK = re.compile(rf"^\W*(?:(?:um|uh|er|so|right)\W+)?(?:alo|aloe|allo|arlo)(?![\w-])", re.I)
# Mandarin: 阿洛 (Ā luò), and the ways Whisper writes a name it hasn't seen before
ZH_NAME = r"(?:阿洛|阿罗|阿羅|阿珞|阿落|啊洛|阿乐|阿樂|艾洛|alo)"
ZH_GREETING = r"(?:嘿|嗨|喂|哈喽|哈囉|你好|您好|hey|hi)"
_WAKE_ZH = re.compile(rf"^[\W嗯呃那]*(?:{ZH_GREETING}[\W]*)?{ZH_NAME}(?![a-z])[\W]*", re.I)
_PUNCT = " ,.!?-，。！？、：:；;…"
```
(The comment "These names alone are ordinary words" is misleading: `_BARE_OK` is the list of names allowed
WITHOUT a greeting; `halo`, `hallo`, `alow`, `a low` need a greeting. Lookaheads `(?![\w-])`/`(?![a-z])`
need `fancy-regex` or a manual next-char check.)

Aliases (learned in voice setup), only count after a greeting:
```python
_ALIASES = re.compile(rf"^[\W嗯]*(?:{GREETING}|{ZH_GREETING})[\W]*(?:{'|'.join(names)})(?![\w-])[\W]*", re.I) if names else None
```
`set_aliases(aliases)`: names = `re.escape(a)` for each string alias with non-blank content.

### 5.2 `find_wake(text) -> (bool, rest)`
```
if not text: (False, "")
zh = _WAKE_ZH.match(text)
if zh and (CJK in zh.group(0) or CJK anywhere in text):       # CJK = [㐀-鿿]
    return True, text[zh.end():].strip(_PUNCT)
m = _WAKE.match(text)
if not m:
    a = _ALIASES.match(text) if _ALIASES else None
    return (True, text[a.end():].strip(_PUNCT)) if a else (False, "")
said = m.group(0)
if not re.search(GREETING, said, re.I) and not _BARE_OK.match(said):
    return False, ""            # "Hello there" or "a low price" on the TV
return True, text[m.end():].strip(_PUNCT)
```
`strip(_PUNCT)` strips any of those characters from both ends. Quirk: `re.search(GREETING, said)` is
unanchored and has no word boundary, so a greeting substring anywhere in the matched prefix counts
("Halo" alone fails, "Oh halo" passes, "Hallo" alone fails). Reproduce exactly. Also the
`alo` inside ZH_NAME means `_WAKE_ZH` matches English "alo ..." but only counts if the TEXT contains CJK.

### 5.3 Stop and question detection
```python
_STOP = re.compile(r"^\W*(?:(?:ok|okay|hey|alo|aloe|allo|arlo|please)\W+)*(?:stop|stop it|stop talking|stop that|"
                   r"be quiet|quiet|shush|shh+|enough|that's enough|that is enough)(?:\W+(?:alo|aloe|allo|arlo|please|now))*\W*$", re.I)
_STOP_ZH = re.compile(r"^[\W嗯阿洛]*(?:停|停下|停下来|停一下|别说了|不要说了|安静|够了|好了好了)[\W吧啦了阿洛]*$")
```
`is_stop(text, alo_said="")`: strip; false if empty or matches neither (`match`, i.e. anchored start; both
end in `$`). Then `word = re.sub(r"[\W\d_]+", " ", text).strip().lower()`; return
`word not in alo_said.lower()` (substring test: if Alo itself just said that phrase, it's Alo's echo).

`is_question(rest)`: strip _PUNCT; if contains CJK -> count of CJK chars >= 3; else word count
(`split()`) >= 2.

`echo_of(heard, alo_said)`: tokens = `re.findall(r"[\w']+|[㐀-鿿]", lower(heard))`, said set
likewise; true if tokens non-empty and at least 60% of tokens appear in said.

### 5.4 WakeWatcher (thread "wake")
Constructor `(transcribe, on_wake(rest), can_listen, record=None, other_language=None,
confidence=lambda: -9.0, speech_seconds=None)`; main passes `listener.transcribe`, a Qt signal to
`on_wake`, `can_hear_wake_word`, `listener.other_language`, `lambda: listener.last_confidence`,
`voice.speech_seconds`. `end_pause` = `lambda: cfg.end_pause` (default 0.8). `record` defaults to
`voice.record_phrase`.

Loop (`_run`):
```
failures = 0
while not stop:
    if not can_listen(): sleep 0.3; continue
    try: audio = record(timeout=3, phrase_limit=10, silence_after=end_pause()); failures = 0
    except: failures += 1
            log.warning("wake word: microphone unavailable", exc_info only on first failure)
            stop.wait(min(60, 5*failures)); continue
    if audio is None or stop or not can_listen(): continue     # quiet room, or Alo started talking
    try: heard, rest = check(audio)
    except: log.exception("wake word: transcription failed"); continue
    if heard and can_listen(): log.info("wake word heard"); on_wake(rest)
```
Cadence: back-to-back 3 s waits for speech while the room is quiet; each speech burst up to 10 s.
Note record_phrase subscribes only while recording; between bursts frames are missed while `check()` runs
(Whisper time).

`can_hear_wake_word()` (main.py) = `session is None and not listening and speaker.idle and not
setup_running and not quiet_now()`, where `quiet_now()` = paused (tray "hide for an hour",
`paused_until`) or inside `cfg.quiet_hours`. The watcher only exists when `cfg.wake_word and
cfg.voice_input and listener exists` (`update_wake_word`); turning it off stops both watchers.

`check(audio) -> (heard, rest)`:
```
head = audio[:int(16000*2.5)]                      # first 2.5 s
t0 = now
if speech_seconds: talk = speech_seconds(head)
    if talk < 0.3: log.debug("wake check: no speech (%.2fs)", talk); return (False, "")
text = transcribe(head, wake=True)                 # beam 1, PROMPTS[(lang, True)], logprob filter
heard, rest = find_wake(text)
lang = None
other = other_language() if set else None          # None in "auto" mode
if not heard and other and (not text or confidence() < -0.6) and can_listen():
    text2 = transcribe(head, wake=True, language=other)
    heard2, rest2 = find_wake(text2)
    if heard2 or not text: text = text2
    if heard2: heard, rest, lang = True, rest2, other
n = len(head)//480*480
loud = max 30 ms block RMS of head (0.0 if n==0)
log.info("wake check: %.1fs of speech, loudest %.3f, %d words, name %s%s, %.2fs",
         len(audio)/16000, loud, len(words of text), "heard"|"not heard", f" ({lang})" if lang else "", elapsed)
if not heard: return (False, "")
if len(audio) <= len(head): return (True, rest)
full_heard, full_rest = find_wake(transcribe(audio, wake=True, language=lang if lang else default))
return (True, full_rest if full_heard else rest)
```
Never logs what was said (only counts/levels). Note "%.1fs of speech" is actually the whole recording length.

`on_wake(rest)` in main: ignored if a session runs or already listening; logs `wake_word` to the logbook
(`with_question=bool(rest)`), grabs an early screenshot in the background, `follow_language()`; if
`is_question(rest)`: chime "heard", show rest, start asking at once; else behave like the button
(`on_help`: show `listening_now`, run `_listen_then_ask`).

### 5.5 StopWatcher (thread "talk-over")
Constructor `(transcribe, on_stop, busy, alo_said, record=None, on_interrupt=None,
can_interrupt=lambda: False)`. main: `busy = session is not None or not speaker.idle`;
`alo_said = speaker.said_lately`; `on_stop` -> `stop_now()`; `on_interrupt` -> `on_interrupt(text)`;
`can_interrupt = cfg.interrupt and session is None and not speaker.idle` (only while Alo is just reading an
answer, not during a job).
```
while not stop:
    if not busy(): sleep 0.2; continue
    try:
        audio = record(timeout=2, phrase_limit=8, silence_after=0.5, use_clean=True)
        # until the echo filter works, what it hears may be Alo itself: checks below compare with Alo's words
        if audio is None or not busy(): continue
        heard = transcribe(audio, wake=True)
    except: stop.wait(5); continue
    said = alo_said()
    if is_stop(heard, said): log.info("heard stop"); on_stop()
    elif on_interrupt and can_interrupt() and is_question(heard or "") and not echo_of(heard, said):
        log.info("she talked over Alo with a new question"); on_interrupt(heard)
```
`use_clean=True`: speech start/end decided on `clean_voiced` when the echo canceller is on (falls back to
raw voiced if `f.clean` is None, i.e. interrupt disabled), and audio returned is the cleaned stream.

`stop_now()` (main): cancel session, pill off, `follow_up_until = 0`, `speaker.stop()`, clear overlay, show
`stopped`. `on_interrupt(text)`: ignored if a session runs; `speaker.stop()`, `follow_language()`, handle
`text` as a new heard question (thread).

---------------------------------------------------------------------------------------------------------

## 6. `voice_setup.py` — voice setup wizard

Purpose: ~1 minute. Learns (a) where the speech bar sits (ChannelGate.RATIO) from room vs voice loudness,
(b) how Whisper writes her "Alo" when it isn't a known spelling (aliases, only after a greeting). All local.

### 6.1 Constants and strings (verbatim; tuple = (English, Mandarin); `w(key, lang)` picks index 1 if lang == "zh" else 0, then `.format(**v)` if values given)
```python
TRIES = 3
MONTHS = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
W = {
    "title": ("Set up my voice", "设置我的声音"),
    "eyebrow": ("Voice setup · about a minute", "设置声音 · 大约一分钟"),
    "hello": ("Let’s make sure I can hear you.", "我们来确认我能听到您。"),
    "intro": ("You’ll say my name three times.", "请您叫我的名字三次。"),
    "room": ("First, the room", "先听听房间"),
    "listening": ("listening", "正在听"),
    "t_hit": ("Heard it", "听到了"), "t_miss": ("Missed that one", "这次没听到"),
    "t_ok": ("Got it.", "记住了。"), "t_no": ("Not quite yet.", "还没听清。"),
    "t_try": ("Your turn", "试一试"),
    "esc": ("Esc to stop", "按 Esc 停止"),
    "start": ("Start", "开始"), "again": ("Try again", "再试一次"), "close": ("Close", "关闭"),
    "stop": ("Stop", "停止"), "try_now": ("Try it now", "现在试试"),
    "quiet": ("Please stay quiet…", "请保持安静……"),
    "quiet_say": ("Please stay quiet for a few seconds.", "请安静几秒钟。"),
    "quiet_show": ("Just a moment.", "稍等一下。"),
    "noisy_early": ("It's a little noisy in here. Turning the TV down will help.",
                    "房间有点吵，把电视关小一点会更好。"),
    "get_ready": ("Get ready… {n}", "准备……{n}"),
    "get_ready_note": ("Wait for the ding.", "等叮的一声。"),
    "say_now": ("Say it now", "现在请说"),
    "how_say": ("When you hear the ding, say my name.", "听到叮的一声，就叫我的名字。"),
    "try_n": ("Try {n} of {total}", "第 {n} 次，共 {total} 次"),
    "phrase": ("“Hey Alo”", "“嘿，阿洛”"),
    "alt": ("", "也可以说 “Hey Alo”"),
    "heard_q": ("Heard: “{q}”", "听到：“{q}”"), "nothing": ("Didn't hear anything", "没听到声音"),
    "all": ("I heard you every time.", "每次都听到了。"),
    "some": ("I heard you {n} of {total} times.", "听到了 {n} 次，共 {total} 次。"),
    "learned": ("I’ve learned how you say my name.", "我记住您是怎么叫我的了。"),
    "none": ("I couldn’t hear my name.", "我没听到自己的名字。"),
    "tip_closer": ("Sit a little closer and say it a bit louder.", "坐近一点，大声一点。"),
    "tip_mic": ("Ask your family to check the microphone.", "请家人帮忙看看麦克风。"),
    "tip_noisy": ("Turn the TV down, then try again.", "把电视关小一点，再试一次。"),
    "tip_try": ("Now try it for real: press “Try it now” and say its name.",
                "现在来真的试一次：按“现在试试”，然后叫它的名字。"),
    "no_mic": ("No microphone is working, so Alo can't hear you yet.", "麦克风不能用，阿洛还听不到您。"),
    "try_listen": ("Say “Hey Alo” now", "现在请说“嘿，阿洛”"),
    "try_yes": ("I heard you!", "我听到了！"),
    "try_no": ("I missed that one.", "这次没听到。"),
    "last": ("Last setup: heard {hits} of {total}, {day}", "上次设置：听到 {hits}/{total}，{day}"),
}
COMMON = {"hello", "hi", "hey", "oh", "ok", "okay", "yes", "no", "the", "a", "i", "you", "so", "and", "um", "uh"}
```
Unused keys (defined but never shown): `get_ready_note`, `tip_try`, `try_listen` (only used for height
measurement), `listening` is used in the eyebrow. Note some strings use curly apostrophes (`Let’s`,
`You’ll`, `I’ve`, `couldn’t`) and others straight (`It's`, `Didn't`, `can't`) — keep as is.

### 6.2 Helpers
`last_setup_text(last, lang)`: match `^(\d)/(\d) (\d{4})-(\d{2})-(\d{2})$`; no match or month outside 1..12
-> "". day = `f"{mo}月{d}日"` for zh else `f"{d} {MONTHS[mo-1]}"` (ints, so no leading zero);
return `w("last", lang, hits, total, day)`. E.g. `"3/3 2026-12-13"` -> "Last setup: heard 3 of 3, 13 Dec".

`alias_from(text) -> Option<str>`:
```
text = strip(text)
zh = re.match(rf"^[\W嗯]*(?:{ZH_GREETING})[\W]*([㐀-鿿]{{2}})", text)  -> return the 2 CJK chars
m = re.match(rf"^\W*{GREETING}\W+([a-z]+(?:\s[a-z]+)?)", text, re.I)  ; none -> None
words = lower(m.group(1)).split()
if len(words) == 2 and (len(words[1]) > 4 or words[1] in COMMON): words = words[:1]   # "hey alan, what's ..."
alias = " ".join(words)
if alias in COMMON or len(alias) < 3: None else alias
```
(`[㐀-鿿]` = U+3400..U+9FFF.) Example: "Hey, a lot." -> "a lot".

`gate_ratio(voice_rms, room_rms)`: if either <= 0 -> 2.5; else `round(clamp((voice/room)*0.4, 1.8, 3.5), 2)`.

### 6.3 Window and layout (Qt card; re-implement in Svelte)
- Title (window): `title`. Font size `fs = clamp(cfg.font_size, 18, 30)`.
- Header: face (mascot pixmap; faces "idle", "listening", "worried", with a "nod" animation: top margin
  4,8,4,0 px at 60 ms steps), eyebrow (hidden; set but never shown), title label.
- Stage (fixed height = tallest of the listening screen and the longest result screen, measured at width
  560, so the window never resizes) containing: `line` (body), `phrase` (display, big), `alt` (note),
  `quiet_bar` (LevelLine height 6, fills over 3 s), `meter` (LevelLine 8, live `ear.level` polled every
  50 ms), `rings` (TryRings), `heard` (rich text, one line per try), `tips` (rounded paper box).
- Title label fixed height = tallest of titles `hello, room, say_now, t_hit, t_miss, t_ok, t_no, try_yes,
  try_no, no_mic, try_listen, get_ready(n=3)`.
- Buttons: Close (soft), Try again (soft), Stop (quiet), Start/Try again (main, `go`), Try it now (main);
  `esc` note "Esc to stop" (always hidden in practice: `_buttons` hides it).
  Button sets: `ready` -> Close + Start; `busy` -> Stop; `done` -> Close + go relabelled "Try again";
  `done_ok` -> Close + Try again + Try it now. The main button (go or try_b, else first) is default + focused.
- Esc key closes the window. Closing = `stop()`, stop meter, emit `closed` (main sets
  `setup_running = False` so the wake word resumes). Window is centred on the screen Alo is on.
- While open, main sets `setup_running = True` (wake word paused). Only one instance (re-raise if visible).

TryRings: one 40 px ring per try, 14 px gap, states `wait` (cream fill, line edge, try number in bold
ink3 at 0.36*size), `listen` (pulsing amber ring 3 px; glow alpha 0.28*glow, glow = 0.5+0.5*|1-2*phase|,
phase += 0.06 every 40 ms, halo grows up to 5 px), `hit` (sage-bg fill, sage tick), `miss` (clay-bg fill,
clay cross).

Heard line i: `✓`/`✗` (sage/clay, bold) + two nbsp + html-escaped (`heard_q` with q = text[:40], or
`nothing` if empty); lines joined with `<br>`, empty ones skipped.

### 6.4 Flow
Initial (`_ready`): title `hello`; line `intro`; show line + rings; face idle; buttons ready.

`start()` (Start / Try again): ignore if running; running = True, cancelled = False; clear heard lines and
rings; buttons busy; start meter; spawn worker "voice-setup" running `measure()`; on exception
`log.exception("voice setup failed")` and end screen with headline = exception text, no tips, failure. If
result non-empty and not cancelled: emit `finished(result)`.

`stop()` (Stop button / close): if not running return; cancelled = True; running = False; stop meter; reset
rings; back to `_ready`. The worker notices at its next step and returns {} (nothing saved). Worker->UI
signals are dropped once cancelled.

`measure()` (worker thread):
1. If no ear, `ear.device is None`, or no listener: end screen headline `no_mic`, tip `tip_mic`, failure; return {}.
2. Room: step "quiet" (hidden eyebrow `room`, title `quiet`; line `quiet_show`; show line + quiet_bar;
   face listening when the step value is 0). `say(quiet_say)` (main's `_say_and_wait`: speak then `wait_quiet()`, so
   this blocks until spoken + 0.35 s). Then 60 samples of `ear.level` every 0.05 s (3 s); every 3rd sample
   update the bar to `(i+1)/60`. Cancel -> {}.
   `room = max(median(levels), 1e-4)`. NOTE: `ear.level` is 0 unless a frame is voiced, so in a quiet room
   room = 1e-4; it is a speech-relative level, not raw RMS (see Bugs).
3. If `room > 0.02`: `say(noisy_early)`.
4. `say(how_say)`.
5. For n in 1..3 (i = n-1, label = `try_n(n, total=3)`):
   - Countdown c = 3,2,1: step "ready" with text `"{label}\t{get_ready(n=c)}"` (shows title = get_ready,
     phrase + meter + rings); wait 0.5 s each (cancellable).
   - ring i -> "listen"; step "listen" `"{label} · {listening}\t{say_now}"`; face listening; `chime("listening")`.
   - `audio = record(timeout=7, phrase_limit=5, silence_after=0.8, cancelled=lambda: cancelled)`.
     (No chime-length wait before recording here.)
   - If audio non-empty: `loud.append(rms(audio))`; `text = strip(listener.transcribe(audio, wake=True) or "")`;
     `heard = find_wake(text)[0]`.
   - heard -> hits += 1; else `a = alias_from(text)`; append if new.
   - `chime("heard" if heard else "missed")`; ring i -> hit/miss; heard line i (`text[:40]`, ok);
     step hit/miss with title `t_hit`/`t_miss` (hit: face idle + nod; miss: face worried).
   - wait 0.8 s.
6. `voice = median(loud) or 0.0`; `ratio = gate_ratio(voice, room)`.
   `known = cfg.wake_aliases`; `learned = [a for a in aliases if a not in known]`; `ok = hits > 0 or learned non-empty`.
   Headline: hits == 3 -> `all`; elif ok -> `some(n=hits, total=3)` if hits else `learned`; else `none`.
   `noisy = loud non-empty and voice/room < 3`.
   `fix = tip_noisy if noisy else (tip_closer if (not ok or hits < 3) else "")`;
   `tip = fix or ("" if ok else tip_mic)`.
   End screen: title `t_ok`/`t_no`; line = headline; tips = tip; show line, rings (if any ring not "wait"),
   tips (if any); face idle+nod / worried; buttons `done_ok` / `done`. Then (if not cancelled) `say(headline)`.
7. Return `{"speech_ratio": ratio, "wake_aliases": (known + learned)[-8:], "voice_rms": round(voice,5),
   "room_rms": round(room,5), "hits": hits, "last": f"{hits}/3 {YYYY-MM-DD today}"}`.

main `_voice_setup_done(result)`: if empty ignore; `log.info("voice setup: %s", result)`; set
`cfg.speech_ratio`, `cfg.wake_aliases`, `cfg.voice_setup_last = result["last"]`; update Settings window's
"last setup" line; save config; `apply_local()` (applies RATIO clamp and aliases).

"Try it now" (`try_now`, only offered after success): running = True; header eyebrow `t_try`, title
`say_now`; show phrase + meter; face listening; buttons busy. Worker "voice-setup-try": `chime("listening")`;
`record(timeout=7, phrase_limit=5, silence_after=0.8, cancelled=...)`; if cancelled return; transcribe
(wake=True) if audio; `ok = find_wake(text)[0]`; exceptions -> ok False; `chime("heard"|"missed")`; result
screen: title `try_yes`/`try_no`; tips `tip_closer` shown only on failure; face idle+nod / worried; buttons
`done_ok`. (Does not use learned aliases until saved: they are applied by apply_local after `finished`,
which has already happened by then.)

---------------------------------------------------------------------------------------------------------

## 7. `models.py` — model files

```python
KOKORO_BASE = "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/"
KOKORO_FILES = ("kokoro-v1.0.fp16.onnx", "voices-v1.0.bin")   # ~205 MB together; int8 sounded flatter
```
- `models_dir()`: first of `app_dir()/models`, `data_dir()/models` that contains `kokoro-v1.0.fp16.onnx`;
  else create and return `data_dir()/models` (`%APPDATA%\Alo\models`).
- `ensure_kokoro(folder)`: mkdir; for each file missing: `log.info("downloading %s", name)`, download
  `KOKORO_BASE + name` to `name` with suffix replaced by `.part` (`kokoro-v1.0.fp16.part`, `voices-v1.0.part`),
  then rename atomically. No checksum, no progress, no retry. Returns (onnx path, voices path).
- `whisper_path(folder, model)`: `folder/whisper-{model}` if it contains `model.bin`, else the bare model
  name (faster-whisper then downloads from Hugging Face `Systran/faster-whisper-{model}` into its cache).
- `download_all(folder, whisper_model="small.en")`: ensure_kokoro + `faster_whisper.download_model(model,
  output_dir=folder/whisper-{model})`. CLI: `python -m helper.models download <folder> [whisper-model]`,
  prints `models ready in <folder>`; usage text `usage: python -m helper.models download <folder> [whisper-model]`.
- Installer build (`installer/build.ps1`) passes `small`, then REPLACES that folder with an int8
  CTranslate2 conversion of `openai/whisper-small` (`ct2-transformers-converter --quantization int8
  --copy_files tokenizer.json preprocessor_config.json`): 461 MB -> 248 MB. Shipped at
  `<install>\models\whisper-small\` + the two Kokoro files at `<install>\models\`.
- Silero VAD: `silero_vad_v6.onnx` ships inside faster-whisper's assets.

Rust port model list:
| model | file(s) | size | source |
|---|---|---|---|
| Kokoro v1.0 fp16 | `kokoro-v1.0.fp16.onnx` + `voices-v1.0.bin` | ~205 MB total | KOKORO_BASE above |
| Whisper small (multilingual) | CT2 int8 dir (`model.bin`, `config.json`, `tokenizer.json`, `preprocessor_config.json`, `vocabulary.*`) | ~248 MB | converted from `openai/whisper-small`; for whisper.cpp use `ggml-small.bin` (~466 MB) or a q5/q8 quant instead |
| Silero VAD v6 | `silero_vad_v6.onnx` | ~2 MB | faster-whisper assets / snakers4/silero-vad |
| misaki zh (G2P) | Python package + jieba dict | n/a | needs a port or sidecar |

---------------------------------------------------------------------------------------------------------

## 8. Logging lines (keep for support parity; never log transcripts in the wake path)
- `voice detector unavailable; using loudness only` (warning)
- `chosen microphone %r not found; choosing automatically` (warning)
- `microphone: %s (%d channel%s)`
- `microphone has gone silent; looking for another`
- `microphone stopped (%s); trying again` (warning)
- `hearing: input N level L background B speech P%; ...; using input N` (every 60 s)
- `microphone state: %s (%s)` (main)
- `text-to-speech unavailable`, `speech failed`, `playing speech failed`, `Chinese pronunciation unavailable` (exceptions)
- `timing: %.1fs of speech read in %.2fs`, `recording failed`, `transcription failed`
- `wake check: no speech (%.2fs)` (debug), `wake check: %.1fs of speech, loudest %.3f, %d words, name %s%s, %.2fs`
- `wake word: microphone unavailable`, `wake word: transcription failed`, `wake word heard`
- `heard stop`, `she talked over Alo with a new question`
- `voice setup failed`, `voice setup: %s`
- `downloading %s`

---------------------------------------------------------------------------------------------------------

## 9. Known bugs, quirks and open issues (decide per item whether to fix or reproduce)
1. **Voice setup room level is not a room level.** `ear.level` is 0 on unvoiced frames and is relative to
   the gate floor, so `room` is usually the 1e-4 floor; `voice` is raw RMS of the recordings. Hence
   `voice/room` is huge, `gate_ratio` almost always clamps to 3.5, and `noisy` (voice/room < 3) rarely
   fires. `noisy_early` (room > 0.02) fires only if the room itself gates as speech. A port should measure
   raw RMS / the gate floor of the active channel for the room.
2. **H6 / quiet line inputs** (alo-status 13 Dec): a ZOOM H6 recorded ~15 s of non-speech as a phrase;
   wake on it unconfirmed. `louder()` and the Silero prefilter were the mitigation.
3. **`record_phrase` hold mode pre-roll**: `frames = list(pre) + [f]` but `pre` is always empty there.
4. **on_audio cost**: re-concatenates the whole phrase every 30 ms.
5. **listen_once partial**: the UNFINISHED 1.8x extension only works when `live` is passed.
6. **Wake log** says "s of speech" but logs the recording length.
7. **Wake two-language pass** is disabled in `language="auto"` (`other_language()` returns None); "auto"
   also runs `detect_language` on every wake check (extra cost).
8. **Speaker** gap uses wall-clock `time.time()` (others monotonic); `first_sound_after` unused;
   `warm()` reads `_gen` without the lock; `recent` is updated when a sentence is synthesised, not played.
9. **`models.download_all` default "small.en"** while runtime strips `.en` and looks for `whisper-small`;
   only correct because build.ps1 passes `small`.
10. **Kokoro download** has no checksum/resume; a failed download leaves a `.part` file (overwritten next time).
11. **Device probing** blocks the ear thread 0.5 s+ per input on each re-pick; during it nothing is heard.
12. **Silence switching** happens only in auto mode; a chosen-but-dead mic stays "silent" forever.
13. **Echo/clean gate**: a single `_clean_gate` is reused across channel changes; chimes are not given to the
    echo canceller (a chime during Alo's speech could read as talk-over; mitigated by `working` + timing).
14. **`find_wake` GREETING check** is an unanchored substring search inside the matched prefix.
15. Comment on `_BARE_OK` is inverted relative to behaviour (see 5.1).
16. No TODO/FIXME markers in these modules.
