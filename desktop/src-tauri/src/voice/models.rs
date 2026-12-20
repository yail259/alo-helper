//! sherpa-onnx model builders (paths under crate::paths::models_dir()).
use sherpa_onnx::{
    KeywordSpotter, KeywordSpotterConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig,
    OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig, OfflineTtsModelConfig,
};
use std::path::{Path, PathBuf};

fn dir(sub: &str) -> PathBuf {
    crate::paths::models_dir().join(sub)
}

fn s(p: &Path) -> Option<String> {
    Some(p.to_string_lossy().into_owned())
}

fn need(p: &Path) -> anyhow::Result<()> {
    if p.exists() { Ok(()) } else { anyhow::bail!("missing model file {}", p.display()) }
}

/// SenseVoice int8. `language`: zh | en | auto (anything else = auto).
pub fn sense_voice(language: &str, threads: i32) -> anyhow::Result<OfflineRecognizer> {
    let d = dir("asr");
    let model = d.join("model.int8.onnx");
    let tokens = d.join("tokens.txt");
    need(&model)?;
    need(&tokens)?;
    let lang = match language {
        "zh" | "en" => language,
        _ => "auto",
    };
    let mut cfg = OfflineRecognizerConfig::default();
    cfg.model_config.sense_voice = OfflineSenseVoiceModelConfig { model: s(&model), language: Some(lang.into()), use_itn: true };
    cfg.model_config.tokens = s(&tokens);
    cfg.model_config.num_threads = threads;
    cfg.model_config.provider = Some("cpu".into());
    OfflineRecognizer::create(&cfg).ok_or_else(|| anyhow::anyhow!("couldn't load the speech recogniser"))
}

/// Kokoro multi-lang v1.0 (fp16).
pub fn kokoro(threads: i32) -> anyhow::Result<OfflineTts> {
    let d = dir("kokoro");
    let model = d.join("model.onnx");
    need(&model)?;
    need(&d.join("voices.bin"))?;
    let lexicon = format!("{},{}", d.join("lexicon-us-en.txt").display(), d.join("lexicon-zh.txt").display());
    let mut fsts = vec![];
    for f in ["date-zh.fst", "phone-zh.fst", "number-zh.fst"] {
        if d.join(f).exists() {
            fsts.push(d.join(f).to_string_lossy().into_owned());
        }
    }
    let cfg = OfflineTtsConfig {
        model: OfflineTtsModelConfig {
            kokoro: OfflineTtsKokoroModelConfig {
                model: s(&model),
                voices: s(&d.join("voices.bin")),
                tokens: s(&d.join("tokens.txt")),
                dict_dir: s(&d.join("dict")),
                lexicon: Some(lexicon),
                length_scale: 1.0,
                ..Default::default()
            },
            num_threads: threads,
            provider: Some("cpu".into()),
            ..Default::default()
        },
        rule_fsts: if fsts.is_empty() { None } else { Some(fsts.join(",")) },
        max_num_sentences: 1,
        silence_scale: 0.2,
        ..Default::default()
    };
    OfflineTts::create(&cfg).ok_or_else(|| anyhow::anyhow!("couldn't load the voice"))
}

/// Kokoro voice name -> speaker id (multi-lang v1.0).
pub fn speaker_id(voice: &str) -> Option<i32> {
    Some(match voice {
        "af_heart" => 3,
        "bf_emma" => 21,
        "zf_xiaobei" => 45,
        "zf_xiaoni" => 46,
        "zf_xiaoxiao" => 47,
        "zf_xiaoyi" => 48,
        "zm_yunjian" => 49,
        "zm_yunxi" => 50,
        _ => return None,
    })
}

/// "Hey Alo" / 嘿阿洛 / 阿洛 keyword variants in the model's phone format.
pub fn keywords(boost: f32, threshold: f32) -> String {
    let mut out = String::new();
    for v in ["AA1 L OW0", "AH0 L OW1", "AE1 L OW0", "AA1 L OW1", "AH1 L OW0", "EY1 L OW0", "AE1 L OW1", "AH0 L OW0"] {
        out += &format!("HH EY1 {v} :{boost} #{threshold} @HEY_ALO\n");
    }
    for v in ["AA1 L OW0", "AE1 L OW0", "AA1 L OW1"] {
        out += &format!("{v} :{boost} #{threshold} @ALO\n");
    }
    out += &format!("h ēi ā l uò :{boost} #{threshold} @嘿阿洛\n");
    out += &format!("ā l uò :{boost} #{threshold} @阿洛\n");
    out
}

/// Streaming keyword spotter (chunk-16: int8 encoder + joiner, fp32 decoder).
pub fn kws(boost: f32, threshold: f32, threads: i32) -> anyhow::Result<KeywordSpotter> {
    let d = dir("kws");
    let stem = "epoch-13-avg-2-chunk-16-left-64";
    let enc = d.join(format!("encoder-{stem}.int8.onnx"));
    let dec = d.join(format!("decoder-{stem}.onnx"));
    let join = d.join(format!("joiner-{stem}.int8.onnx"));
    for p in [&enc, &dec, &join] {
        need(p)?;
    }
    let kw_path = crate::paths::data_dir().join("alo-keywords.txt");
    std::fs::write(&kw_path, keywords(boost, threshold))?;
    let mut cfg = KeywordSpotterConfig::default();
    cfg.model_config.transducer.encoder = s(&enc);
    cfg.model_config.transducer.decoder = s(&dec);
    cfg.model_config.transducer.joiner = s(&join);
    cfg.model_config.tokens = s(&d.join("tokens.txt"));
    cfg.model_config.num_threads = threads;
    cfg.model_config.provider = Some("cpu".into());
    cfg.keywords_file = s(&kw_path);
    cfg.keywords_score = boost;
    cfg.keywords_threshold = threshold;
    KeywordSpotter::create(&cfg).ok_or_else(|| anyhow::anyhow!("couldn't load the wake word model"))
}
