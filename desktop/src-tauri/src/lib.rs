//! Alo: the Rust core. See desktop/README.md and desktop/spec/.
pub mod paths;
pub mod words;
// system area
pub mod config;
pub mod logging;
pub mod logbook;
pub mod remote;
pub mod live;
pub mod updater;
pub mod hotkey;
pub mod selftest;
pub mod win;
#[cfg(target_os = "macos")]
pub mod mac;
// voice area
pub mod audio;
pub mod voice;
// ai area
pub mod ai;
// core
pub mod controller;
pub mod windows;
pub mod tray;
pub mod commands;

use controller::Core;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

pub fn run() {
    let context = tauri::generate_context!();
    updater::set_app_version(context.package_info().version.to_string());
    logging::init();
    win::crash::install();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--forget") {
        // the uninstaller, deleting her data: unlink this PC from the family first
        let r = remote::Remote::from_saved();
        if r.has_token() {
            log::info!("uninstalled: unlinking this PC: {:?}", remote::block_on(r.forget()).is_ok());
        }
        return;
    }
    if paths::is_off() {
        // turned off from the menu: only opening Alo herself turns it back on
        if args.iter().any(|a| a == "--keep-alive" || a == "--startup") {
            return;
        }
        paths::set_off(false);
        log::info!("turned on again");
    }
    log::info!("Alo {} starting", updater::current_version());
    let cfg = config::load();
    let lang = words::setting(&cfg.language);
    words::set_language(if lang == "auto" { win::windows_language() } else { lang });
    // an updater left this behind: the update finished
    let _ = std::fs::remove_file(paths::data_dir().join("updating"));

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // Alo was started again (by her, or by the keep-alive task): just make sure Alo is showing
            if args.iter().any(|a| a == "--keep-alive") {
                return;
            }
            if let Some(core) = app.try_state::<Arc<Core>>() {
                if core.paused() {
                    core.pause(false);
                }
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(commands::handler())
        .setup(move |app| {
            // the Mac: a helper in the menu bar, not an app in the Dock with its own menus
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            let core = Core::new(handle.clone(), cfg.clone());
            core.win.create_all(cfg.font_size)?;
            app.manage(core.clone());
            tray::create(&handle)?;
            // the Mac asks once for the two permissions Alo needs to help (her family usually answers)
            #[cfg(target_os = "macos")]
            std::thread::spawn(|| {
                let screen = mac::can_see_screen(true);
                let control = mac::can_control(true);
                log::info!("mac permissions: screen {screen}, mouse and keyboard {control}");
            });
            // the old Python Alo, if it's still running, would talk over this one
            if !cfg!(debug_assertions) {
                std::thread::spawn(win::stop_old_python_alo);
            }
            tauri::async_runtime::spawn(begin(handle));
            Ok(())
        })
        .on_window_event(|window, event| {
            let label = window.label().to_owned();
            if let WindowEvent::Moved(_) = event {
                if let Some(core) = window.app_handle().try_state::<Arc<Core>>() {
                    if label == windows::FACE {
                        core.win.follow();
                    }
                }
            }
            if let WindowEvent::Focused(false) = event {
                if label == windows::MENU {
                    // clicking into the page itself briefly reports "unfocused": only hide if focus stays away
                    let w = window.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        if !w.is_focused().unwrap_or(false) {
                            let _ = w.hide();
                        }
                    });
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                // only Settings closes for real; Alo's own windows just hide
                if label != windows::SETTINGS && label != windows::TOUR && label != windows::WAITING {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(context)
        .expect("couldn't start Alo");

    app.run(|_app, event| {
        if let RunEvent::ExitRequested { code: None, api, .. } = event {
            // closing the last visible window doesn't quit Alo (there is deliberately no Quit)
            api.prevent_exit();
        }
    });
}

/// Pairing and first start (Python `begin`): never blocks a window; retries every 10 s offline.
pub async fn begin(app: AppHandle) {
    let core = app.state::<Arc<Core>>().inner().clone();
    loop {
        let remote = match remote::Remote::current() {
            Some(r) => r,
            None => {
                show_waiting(&core, "", "getting_ready");
                let r = remote::Remote::current_any().unwrap_or_else(|| {
                    let r = remote::Remote::from_saved();
                    remote::Remote::set_current(r.clone());
                    r
                });
                if r.has_token() {
                    r
                } else {
                match r.register().await {
                    Ok(_) => {
                        core.first_run.store(true, std::sync::atomic::Ordering::SeqCst);
                        r
                    }
                    Err(e) => {
                        log::warn!("couldn't register this PC: {e}");
                        show_waiting(&core, "", "no_internet_yet");
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        continue;
                    }
                }
                }
            }
        };
        match remote.device_config().await {
            Ok(settings) => {
                if settings.get("status").and_then(|v| v.as_str()) == Some("pending") {
                    core.first_run.store(true, std::sync::atomic::Ordering::SeqCst);
                    let code = settings.get("match_code").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    show_waiting(&core, &code, "add_pc");
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                }
                core.win.hide(windows::WAITING);
                if let Some(w) = core.win.get(windows::WAITING) {
                    let _ = w.close();
                }
                core.start(Some(settings));
                return;
            }
            Err(e) if e.is_unauthorized() => {
                log::warn!("the server doesn't know this PC any more; pairing again");
                remote::Remote::forget_token();
                continue;
            }
            Err(e) => {
                log::warn!("server unreachable, using saved settings: {e}");
                if core.first_run.load(std::sync::atomic::Ordering::SeqCst) {
                    show_waiting(&core, "", "no_internet_yet");
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    continue;
                }
                // "getting ready" was showing: it goes, as when the server answers
                core.win.hide(windows::WAITING);
                if let Some(w) = core.win.get(windows::WAITING) {
                    let _ = w.close();
                }
                core.start(None);
                return;
            }
        }
    }
}

fn show_waiting(core: &Arc<Core>, code: &str, body: &str) {
    let fs = core.cfg.read().font_size;
    if core.win.create(windows::WAITING, fs).is_ok() {
        let code = if code.len() > 3 { format!("{} {}", &code[..3], &code[3..]) } else { code.to_owned() };
        let _ = core.app.emit_to(
            windows::WAITING,
            "state:waiting",
            json!({ "code": code, "body": words::t(body), "lang": words::current(), "fontSize": fs,
                    "url": remote::Remote::server_url() }),
        );
        if !core.win.visible(windows::WAITING) {
            core.win.center_on_primary(windows::WAITING);
            core.win.show(windows::WAITING, false);
        }
    }
}
