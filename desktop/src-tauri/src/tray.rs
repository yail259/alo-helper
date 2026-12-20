//! The tray icon by the clock. Left click asks; right click opens our big menu (kind "tray": Ask,
//! Settings, voice setup, self-test, tour, pause, turn off), not Windows' tiny one. Deliberately no Quit.
use crate::controller::Core;
use crate::words::tn;
use std::sync::Arc;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
    TrayIconBuilder::with_id("alo")
        .icon(icon)
        .tooltip(tn("tray.W", "tip"))
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            let Some(core) = app.try_state::<Arc<Core>>() else { return };
            let core = core.inner().clone();
            match event {
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                    if core.paused() {
                        core.pause(false);
                    }
                    core.on_help();
                }
                TrayIconEvent::Click { button: MouseButton::Right, button_state: MouseButtonState::Up, position, .. } => {
                    crate::commands::show_menu(app, &core, "tray", position.x as i32, position.y as i32);
                }
                _ => {}
            }
        })
        .build(app)?;
    Ok(())
}

pub fn on_menu(core: &Arc<Core>, id: &str) {
    match id {
        "tray:ask" => {
            if core.paused() {
                core.pause(false);
            }
            core.on_help();
        }
        "tray:settings" => core.open_settings(None, false),
        "tray:voice" => {
            core.open_settings_at(Some(0), true, false);
            core.settings_action("voice_setup_start", &serde_json::Value::Null);
        }
        "tray:test" => core.open_settings(Some(4), true),
        "tray:tour" => core.show_tour(),
        "tray:pause" => core.pause(!core.paused()),
        "tray:off" => core.turn_off(),
        _ => {}
    }
}

/// New language or pause state: the tooltip (the menu reads both when it opens).
pub fn relabel(app: &AppHandle, _paused: bool) {
    if let Some(tray) = app.tray_by_id("alo") {
        let _ = tray.set_tooltip(Some(tn("tray.W", "tip")));
    }
}
