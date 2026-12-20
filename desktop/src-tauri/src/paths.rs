//! Where Alo keeps things. Same places as the Python app, so moving to this build keeps her setup.
use std::path::PathBuf;
use std::sync::OnceLock;

/// `%APPDATA%\Alo` (created if missing).
pub fn data_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let base = std::env::var_os("ALO_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| dirs::config_dir().map(|d| d.join("Alo")))
            .unwrap_or_else(|| PathBuf::from(".alo"));
        let _ = std::fs::create_dir_all(&base);
        base
    })
    .clone()
}

/// The folder Alo.exe is in.
pub fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Model folders: `<install>\models`, else `desktop\src-tauri\models` when developing,
/// else `%APPDATA%\Alo\models`. Subfolders: `vad`, `kws`, `asr`, `kokoro`.
pub fn models_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        if let Some(p) = std::env::var_os("ALO_MODELS") {
            return PathBuf::from(p);
        }
        let mut candidates = vec![app_dir().join("models")];
        // the Mac: Alo.app/Contents/MacOS/Alo -> Alo.app/Contents/Resources/models
        if let Some(contents) = app_dir().parent() {
            candidates.push(contents.join("Resources").join("models"));
        }
        // developing: target\debug\alo.exe -> src-tauri\models
        if let Some(src_tauri) = app_dir().parent().and_then(|p| p.parent()) {
            candidates.push(src_tauri.join("models"));
        }
        candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("models"));
        for c in &candidates {
            if c.join("kokoro").exists() || c.join("asr").exists() {
                return c.clone();
            }
        }
        data_dir().join("models")
    })
    .clone()
}

pub fn config_file() -> PathBuf {
    data_dir().join("config.json")
}

pub fn log_file() -> PathBuf {
    data_dir().join("helper-debug.log")
}

/// Turned off from the menu: the keep-alive and the sign-in start leave Alo off until she opens it.
pub fn off_marker() -> PathBuf {
    data_dir().join("off")
}

pub fn is_off() -> bool {
    off_marker().exists()
}

pub fn set_off(off: bool) {
    let p = off_marker();
    let _ = if off { std::fs::write(&p, "turned off from the menu") } else { std::fs::remove_file(&p) };
}
