//! Commands from the windows (contract.md). Each returns at once; slow work goes to threads.
use crate::controller::Core;
use crate::windows as w;
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

type C<'a> = State<'a, Arc<Core>>;

pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        ui_ready,
        face_click,
        face_hold_start,
        face_hold_end,
        face_menu,
        face_moved,
        hide_hour,
        finish_talking,
        stop_now,
        ask_text,
        repeat,
        call_helper,
        open_typing,
        panel_close,
        panel_moved,
        confirm_answer,
        warning_ack,
        cover_close_page,
        cover_call_helper,
        cover_dismiss,
        open_settings,
        set_settings,
        settings_action,
        tour_done,
        words,
        hit_rects,
        menu_pick,
        stop_help,
    ]
}

#[tauri::command]
fn ui_ready(core: C, label: String) {
    core.inner().ui_ready(&label);
}

#[tauri::command]
fn face_click(core: C) {
    core.inner().on_help();
}

#[tauri::command]
fn face_hold_start(core: C) {
    core.inner().on_hold();
}

#[tauri::command]
fn face_hold_end(core: C) {
    core.hold_end();
}

#[tauri::command]
fn face_menu(app: AppHandle, core: C, x: Option<f64>, y: Option<f64>) {
    let (px, py) = match (x, y) {
        (Some(x), Some(y)) => (x as i32, y as i32),
        _ => core
            .win
            .get(w::FACE)
            .and_then(|f| f.cursor_position().ok())
            .map(|p| (p.x as i32, p.y as i32))
            .unwrap_or((0, 0)),
    };
    show_menu(&app, core.inner(), "face", px, py);
}

/// Our big menu (kind "face" or "tray") at a screen point. The page gets its state first and the window
/// shows a moment later, so it never flashes the other menu's rows.
pub fn show_menu(app: &AppHandle, core: &Arc<Core>, kind: &'static str, x: i32, y: i32) {
    let fs = core.cfg.read().font_size;
    let _ = app.emit_to(
        w::MENU,
        "state:menu",
        serde_json::json!({"lang": crate::words::current(), "fontSize": fs, "kind": kind, "paused": core.paused()}),
    );
    let core = core.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        core.win.show_menu_at(x, y, kind, fs);
    });
}

#[tauri::command]
fn menu_pick(app: AppHandle, core: C, id: String) {
    log::info!("menu: {id}");
    core.win.hide(w::MENU);
    // off the command thread: building a window inside a synchronous command deadlocks on Windows
    std::thread::spawn(move || match id.as_str() {
        "settings" => on_menu(&app, "menu:settings"),
        "hide" => on_menu(&app, "menu:hide"),
        "off" => on_menu(&app, "tray:off"),
        s if s.starts_with("spot:") || s.starts_with("tray:") => on_menu(&app, s),
        _ => {}
    });
}

/// What a pick in our menu window does (face and tray kinds).
pub fn on_menu(app: &AppHandle, id: &str) {
    let Some(core) = app.try_state::<Arc<Core>>() else { return };
    let core = core.inner().clone();
    match id {
        "menu:settings" => core.open_settings(None, false),
        "menu:hide" => core.pause(true),
        s if s.starts_with("spot:") => core.move_home(&s[5..]),
        _ => crate::tray::on_menu(&core, id),
    }
}

#[tauri::command]
fn face_moved(core: C) {
    let core = core.inner().clone();
    core.win.follow();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        core.save_spot();
    });
}

#[tauri::command]
fn hide_hour(core: C) {
    core.inner().pause(true);
}

#[tauri::command]
fn finish_talking(core: C) {
    core.finish_talking();
}

#[tauri::command]
fn stop_now(core: C) {
    core.inner().stop_now();
}

/// Stop on the "your family is helping" bar.
#[tauri::command]
fn stop_help(core: C) {
    let core = core.inner().clone();
    std::thread::spawn(move || core.end_visit(true));
}

#[tauri::command]
fn ask_text(core: C, text: String) {
    let text = text.trim().to_owned();
    if !text.is_empty() {
        core.inner().ask(&text, false);
    }
}

#[tauri::command]
fn repeat(core: C) {
    core.repeat();
}

#[tauri::command]
fn call_helper(core: C) {
    core.inner().call_helper();
}

#[tauri::command]
fn open_typing(core: C) {
    core.open_typing();
}

#[tauri::command]
fn panel_close(core: C) {
    core.panel_close();
}

#[tauri::command]
fn panel_moved(core: C) {
    core.panel_moved();
}

#[tauri::command]
fn confirm_answer(core: C, yes: bool) {
    core.confirm_answer(yes);
}

#[tauri::command]
fn warning_ack(core: C) {
    core.warning_ack();
}

#[tauri::command]
fn cover_close_page(core: C) {
    core.inner().close_scam_page();
}

#[tauri::command]
fn cover_call_helper(core: C) {
    core.uncover();
    core.inner().call_helper();
}

#[tauri::command]
fn cover_dismiss(core: C) {
    core.uncover();
}

#[tauri::command]
fn open_settings(core: C, page: Option<u32>) {
    let core = core.inner().clone();
    std::thread::spawn(move || core.open_settings(page, false)); // may build a window: not on this thread
}

#[tauri::command]
fn set_settings(core: C, values: Value) {
    core.inner().change_settings(&values);
}

#[tauri::command]
fn settings_action(core: C, name: String, args: Option<Value>) {
    let core = core.inner().clone();
    std::thread::spawn(move || core.settings_action(&name, &args.unwrap_or(Value::Null))); // "tour" builds a window
}

#[tauri::command]
fn tour_done(core: C, want_setup: Option<bool>) {
    let core = core.inner().clone();
    std::thread::spawn(move || core.tour_done(want_setup.unwrap_or(false))); // may open settings
}

/// The word tables and current language, for windows that want them from the core.
#[tauri::command]
fn words() -> Value {
    serde_json::json!({ "lang": crate::words::current(), "tables": crate::words::all() })
}

#[derive(serde::Deserialize)]
pub struct HitRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[tauri::command]
fn hit_rects(core: C, label: String, rects: Vec<HitRect>) {
    core.win.hits.set(&label, rects.into_iter().map(|r| (r.x, r.y, r.w, r.h)).collect());
}
