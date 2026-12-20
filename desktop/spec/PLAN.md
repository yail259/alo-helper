# Port plan (Python helper/ → desktop/ Tauri)

Specs of the Python behaviour: `audio.md`, `ai.md`, `controller.md`, `ui.md` (this folder). Port the
behaviour faithfully EXCEPT where this plan says to change it. Known bugs listed at the end of each spec
are to be FIXED, not reproduced, unless the fix is unclear (then note it in `desktop/spec/NOTES.md`).

## Decisions that change behaviour

1. **Voice stack is sherpa-onnx (crate `sherpa-onnx = "2.0.4"`), not Whisper/webrtcvad/misaki.**
   - VAD: Silero (`silero_vad.onnx`) through `sherpa_onnx::VoiceActivityDetector`, on the chosen channel.
     Replaces webrtcvad + ChannelGate's voiced decision. Keep loudness/channel choice, levels and
     states from the spec. Run every mic sample through the VAD continuously (it is cheap).
   - Wake word: two paths, either wakes Alo:
     a. KWS `sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20` (streaming, always on, chunk-16 int8
        encoder/joiner, fp32 decoder) with keywords for 阿洛/嘿阿洛/Hey Alo variants (phone format:
        `HH EY1 AA1 L OW0 :1.5 #0.25 @HEY_ALO`, `h ēi ā l uò :1.5 #0.25 @嘿阿洛`, `ā l uò :1.5 #0.25 @阿洛`;
        see `en.phone`/`tokens.txt` in the model folder). Best measured: boost quiet input to ~0.1 peak
        RMS (the `louder` rule, but streaming AGC with slow release), threshold 0.25.
     b. Verify path for English and anything KWS misses: each VAD speech segment ≤ 4 s while idle is
        transcribed with SenseVoice and checked with the spec's `find_wake` regexes + learned aliases.
     A KWS hit is confirmed by SenseVoice on the same audio unless the KWS score is high; never wake on
     a KWS hit whose transcript is clearly other words (cuts "阿罗他们家" style false wakes).
   - Speech to text: SenseVoice int8 (`sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2025-09-09`),
     `language` = "zh"/"en"/"auto" from config, `use_itn = true`. Live partial transcript = re-run on the
     growing buffer every 0.7 s (SenseVoice is fast). Keep `last_language`.
   - TTS: Kokoro multi-lang v1.0 through `sherpa_onnx::OfflineTts` with model `kokoro/model.onnx`
     (fp16 version made from kokoro-onnx's fp16 file with sherpa metadata), `voices.bin`, `tokens.txt`,
     `espeak-ng-data`, `dict`, `lexicon-us-en.txt,lexicon-zh.txt`. Voice names map to speaker ids
     (af_heart 3, bf_emma 21, zf_xiaobei 45, zf_xiaoni 46, zf_xiaoxiao 47, zf_xiaoyi 48, zm_yunjian 49,
     zm_yunxi 50; read `id2speaker`/`speaker_names` from the model metadata if exposed, else this table).
     Mixed text: sentences containing CJK use the zh voice. Output 24 kHz.
   - Echo canceller: port aec.py (PBFDAF) with `realfft`. Talk-over/stop logic as specced.
2. **Models live in `<install>\models\{vad,kws,asr,kokoro}`** (fallback `%APPDATA%\Alo\models`).
   `desktop/scripts/models.ps1` downloads them for dev and CI.
3. **Microphone via cpal (WASAPI).** A saved MME name (≤31 chars) matches a WASAPI device whose name
   starts with it. Device probing must not stop hearing: probe other devices on a separate thread.
4. **Logbook** stays the same file format as Python (DPAPI-encrypted base64 JSON lines + state.json),
   so her history carries over.
5. **Nothing blocks the UI thread.** Network calls (register, device_config) are async.
6. **Concurrency:** the controller state is one struct behind one mutex, mutated only by the
   controller's own event loop (a single thread receiving commands over a channel); this fixes the
   double-press races in controller.md's bug list.

## Ownership (one writer per file)

| Area | Files (under desktop/src-tauri/src) | Spec |
|---|---|---|
| system | config.rs, logging.rs, logbook.rs, win/*, remote.rs, live.rs, updater.rs, hotkey.rs, selftest.rs | controller.md |
| voice | audio/*, voice/* | audio.md |
| ai | ai/* (session, tools, safety, actions, screen, scanner, alerts, offline, summary) | ai.md |
| core | lib.rs, paths.rs, words.rs, controller.rs, windows.rs, tray.rs, commands.rs | controller.md, contract.md |
| ui | desktop/src/** (Svelte) | ui.md, contract.md |

Shared, already written by core: `paths.rs`, `words.rs` (+ `desktop/src/lib/words.json`).
Each area owns its `mod.rs` and must expose the API listed in contract.md. Add crates to Cargo.toml
only in your own `# area:` section. Unit tests live next to the code (`#[cfg(test)]`); they must pass with
`cargo test --lib` on Windows.
