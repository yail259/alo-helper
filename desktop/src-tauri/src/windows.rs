//! Alo's windows: created once at start (hidden until needed, so showing one is instant), fixed sizes
//! from her text size, Alo's home spots, rescue onto a visible screen, and cards placed beside Alo.
//! All positions here are PHYSICAL pixels; sizes are computed in logical pixels × the monitor scale.
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const FACE: &str = "face";
pub const PANEL: &str = "panel";
pub const PILL: &str = "pill";
pub const POINTERS: &str = "pointers";
pub const COVER: &str = "cover";
pub const SETTINGS: &str = "settings";
pub const TOUR: &str = "tour";
pub const WAITING: &str = "waiting";
pub const MENU: &str = "menu";

/// Card windows draw their shadow inside this margin (logical px): left/right, top, bottom.
pub const CARD_MARGIN: (f64, f64, f64) = (26.0, 16.0, 36.0);

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    fn right(&self) -> i32 {
        self.x + self.w
    }
    fn bottom(&self) -> i32 {
        self.y + self.h
    }
    fn inside(&self, o: &Rect) -> bool {
        self.x >= o.x && self.y >= o.y && self.right() <= o.right() && self.bottom() <= o.bottom()
    }
    fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
    fn contains(&self, p: (i32, i32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
    fn grown(&self, by: i32) -> Rect {
        Rect { x: self.x - by, y: self.y - by, w: self.w + 2 * by, h: self.h + 2 * by }
    }
    fn overlap_area(&self, o: &Rect) -> i64 {
        let w = (self.right().min(o.right()) - self.x.max(o.x)).max(0) as i64;
        let h = (self.bottom().min(o.bottom()) - self.y.max(o.y)).max(0) as i64;
        w * h
    }
}

/// Window sizes in logical pixels for a text size: the same formulas as desktop/src/lib/sizes.ts.
pub fn size_for(label: &str, font_size: u32) -> (f64, f64) {
    let fs = font_size.clamp(14, 40) as f64;
    let m = (CARD_MARGIN.0 * 2.0, CARD_MARGIN.1 + CARD_MARGIN.2);
    match label {
        FACE => {
            let face = (fs * 5.0).max(104.0);
            let label_fs = fs + 2.0;
            let pill_h = (label_fs * 2.1).round();
            let pill_w = (label_fs * 4.6).ceil() + pill_h;
            let pill_top = 16.0 + (face * 0.86).floor();
            ((face + 32.0).max(pill_w + 12.0), pill_top + pill_h + 10.0)
        }
        PANEL => {
            let text_w = (fs * 21.0).round().clamp(440.0, 780.0);
            let card_h = ((fs * 17.0).round() + 64.0).clamp(380.0, 760.0);
            (text_w + 56.0 + m.0, card_h + m.1)
        }
        PILL => {
            let f = fs.clamp(18.0, 30.0);
            ((f * 19.5).round() + 270.0, f * 3.0 + 40.0)
        }
        TOUR => {
            let f = fs.clamp(18.0, 30.0);
            let text_w = (f * 20.0).round().max(480.0);
            (text_w + 80.0 + m.0, (f * 11.0).round() + 140.0 + m.1)
        }
        SETTINGS => {
            let f = fs.clamp(17.0, 28.0);
            ((f * 40.0).max(1000.0), (f * 30.0).max(760.0))
        }
        WAITING => ((fs * 18.0).round().max(560.0), (fs * 11.0).round() + 220.0),
        MENU => {
            let f = fs.clamp(18.0, 30.0);
            menu_size("face", f)
        }
        _ => (400.0, 300.0),
    }
}

pub struct Windows {
    app: AppHandle,
    home_while_away: Mutex<Option<(i32, i32)>>,
    pub click_target: Mutex<Option<(i32, i32)>>,
    pub panel_offset: Mutex<Option<(i32, i32)>>,
    pub hits: HitAreas,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
}

impl Windows {
    pub fn new(app: AppHandle) -> Self {
        Self { app, home_while_away: Mutex::new(None), click_target: Mutex::new(None), panel_offset: Mutex::new(None), hits: HitAreas::new() }
    }

    pub fn get(&self, label: &str) -> Option<WebviewWindow> {
        self.app.get_webview_window(label)
    }

    pub fn create_all(&self, font_size: u32) -> tauri::Result<()> {
        for label in [FACE, PANEL, PILL, POINTERS, COVER, MENU] {
            self.create(label, font_size)?;
        }
        Ok(())
    }

    pub fn create(&self, label: &str, font_size: u32) -> tauri::Result<WebviewWindow> {
        if let Some(w) = self.get(label) {
            return Ok(w);
        }
        let (w, h) = size_for(label, font_size);
        let url = WebviewUrl::App(label.into());
        let mut b = WebviewWindowBuilder::new(&self.app, label, url).title("Alo").visible(false).inner_size(w, h);
        if let Some(icon) = self.app.default_window_icon().cloned() {
            b = b.icon(icon)?; // title bar + taskbar show Alo, not a blank square
        }
        let win = match label {
            SETTINGS => b
                .title(crate::words::tn("settings_window.L", "title"))
                .resizable(false)
                .maximizable(false)
                .center()
                .build()?,
            WAITING => b.resizable(false).maximizable(false).center().build()?,
            TOUR => b
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .center()
                .build()?,
            COVER | POINTERS => {
                let v = self.virtual_desktop();
                let s = self.primary_scale();
                b.decorations(false)
                    .transparent(true)
                    .shadow(false)
                    .resizable(false)
                    .always_on_top(true)
                    .skip_taskbar(true)
                    .focusable(false)
                    .focused(false)
                    .inner_size(v.w as f64 / s, v.h as f64 / s)
                    .position(v.x as f64 / s, v.y as f64 / s)
                    .build()?
            }
            _ => b
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focusable(label == PANEL || label == MENU)
                .focused(false)
                .build()?,
        };
        self.prepare_native(&win, label);
        Ok(win)
    }

    fn prepare_native(&self, win: &WebviewWindow, label: &str) {
        #[cfg(windows)]
        if let Ok(hwnd) = win.hwnd() {
            let h = hwnd.0 as isize;
            // ALO_SHOW_IN_CAPTURE=1 (debug builds only) lets screenshots see Alo, for testing
            let show = cfg!(debug_assertions) && std::env::var("ALO_SHOW_IN_CAPTURE").is_ok_and(|v| v == "1");
            if !show && matches!(label, FACE | PANEL | PILL | POINTERS | COVER | MENU) && !crate::win::window::exclude_from_capture(h) {
                log::warn!("couldn't keep the {label} window out of screenshots");
            }
            if matches!(label, FACE | PILL | POINTERS | COVER) {
                crate::win::window::no_activate(h);
            }
        }
        #[cfg(target_os = "macos")]
        {
            // ALO_SHOW_IN_CAPTURE=1: the build's smoke test screenshots Alo's own windows
            let show = std::env::var("ALO_SHOW_IN_CAPTURE").is_ok_and(|v| v == "1");
            if !show && matches!(label, FACE | PANEL | PILL | POINTERS | COVER | MENU) {
                // NSWindowSharingNone: Alo's own windows stay out of the screenshots it sends
                let _ = win.set_content_protected(true);
            }
            if !matches!(label, SETTINGS | WAITING) {
                let _ = win.set_visible_on_all_workspaces(true);
            }
        }
        if label == POINTERS {
            let _ = win.set_ignore_cursor_events(true);
        }
    }

    pub fn resize_all(&self, font_size: u32) {
        for label in [FACE, PANEL, PILL, TOUR, WAITING, MENU] {
            if let Some(w) = self.get(label) {
                let (lw, lh) = size_for(label, font_size);
                let s = w.scale_factor().unwrap_or(1.0);
                let _ = w.set_size(PhysicalSize::new((lw * s).round() as u32, (lh * s).round() as u32));
            }
        }
        self.rescue();
    }

    pub fn rect(&self, label: &str) -> Option<Rect> {
        let w = self.get(label)?;
        let p = w.outer_position().ok()?;
        let s = w.outer_size().ok()?;
        Some(Rect { x: p.x, y: p.y, w: s.width as i32, h: s.height as i32 })
    }

    fn monitors(&self) -> Vec<(Rect, f64)> {
        self.app
            .available_monitors()
            .unwrap_or_default()
            .iter()
            .map(|m| {
                let a = m.work_area();
                (Rect { x: a.position.x, y: a.position.y, w: a.size.width as i32, h: a.size.height as i32 }, m.scale_factor())
            })
            .collect()
    }

    fn primary(&self) -> (Rect, f64) {
        if let Ok(Some(m)) = self.app.primary_monitor() {
            let a = m.work_area();
            return (Rect { x: a.position.x, y: a.position.y, w: a.size.width as i32, h: a.size.height as i32 }, m.scale_factor());
        }
        self.monitors().into_iter().next().unwrap_or((Rect { x: 0, y: 0, w: 1920, h: 1040 }, 1.0))
    }

    fn primary_scale(&self) -> f64 {
        self.primary().1
    }

    pub fn virtual_desktop(&self) -> Rect {
        let ms = self.app.available_monitors().unwrap_or_default();
        if ms.is_empty() {
            return Rect { x: 0, y: 0, w: 1920, h: 1080 };
        }
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for m in &ms {
            let p = m.position();
            let s = m.size();
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x + s.width as i32);
            y1 = y1.max(p.y + s.height as i32);
        }
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    pub fn area_at(&self, p: (i32, i32)) -> Rect {
        self.monitors().into_iter().find(|(r, _)| r.contains(p)).map(|(r, _)| r).unwrap_or_else(|| self.primary().0)
    }

    fn face_area(&self) -> Rect {
        match self.rect(FACE) {
            Some(r) => self.area_at((r.x + r.w / 2, r.y + r.h / 2)),
            None => self.primary().0,
        }
    }

    fn face_scale(&self) -> f64 {
        self.get(FACE).and_then(|w| w.scale_factor().ok()).unwrap_or(1.0)
    }

    pub fn spot(&self, where_: &str) -> (i32, i32) {
        let a = self.face_area();
        let f = self.rect(FACE).unwrap_or(Rect { w: 140, h: 170, ..Default::default() });
        let m = (24.0 * self.face_scale()) as i32;
        let (l, r, t, b) = (a.x + m, a.right() - f.w - m, a.y + m, a.bottom() - f.h - m);
        let (cx, cy) = (a.x + (a.w - f.w) / 2, a.y + (a.h - f.h) / 2);
        match where_ {
            "bottom-left" => (l, b),
            "top-right" => (r, t),
            "top-left" => (l, t),
            "right" => (r, cy),
            "left" => (l, cy),
            "bottom" => (cx, b),
            "top" => (cx, t),
            _ => (r, b),
        }
    }

    pub fn move_face(&self, p: (i32, i32)) {
        if let Some(w) = self.get(FACE) {
            let _ = w.set_position(PhysicalPosition::new(p.0, p.1));
        }
        self.follow();
    }

    pub fn move_home(&self, where_: &str) {
        *self.home_while_away.lock() = None;
        let p = self.spot(where_);
        self.move_face(p);
    }

    pub fn remembered(&self) -> Option<Spot> {
        let r = self.rect(FACE)?;
        let (x, y) = self.home_while_away.lock().unwrap_or((r.x, r.y));
        let a = self.area_at((x + r.w / 2, y + r.h / 2));
        let fx = (x - a.x) as f64 / ((a.w - r.w).max(1)) as f64;
        let fy = (y - a.y) as f64 / ((a.h - r.h).max(1)) as f64;
        Some(Spot { x: (fx.clamp(0.0, 1.0) * 10000.0).round() / 10000.0, y: (fy.clamp(0.0, 1.0) * 10000.0).round() / 10000.0 })
    }

    pub fn restore(&self, spot: Option<Spot>) {
        let Some(r) = self.rect(FACE) else { return };
        let (a, _) = self.primary();
        let p = match spot {
            Some(s) => (
                a.x + (s.x.clamp(0.0, 1.0) * (a.w - r.w) as f64).round() as i32,
                a.y + (s.y.clamp(0.0, 1.0) * (a.h - r.h) as f64).round() as i32,
            ),
            None => {
                let m = (24.0 * self.face_scale()) as i32;
                (a.right() - r.w - m, a.bottom() - r.h - m)
            }
        };
        self.move_face(p);
        self.rescue();
    }

    pub fn rescue(&self) -> bool {
        let Some(r) = self.rect(FACE) else { return false };
        if self.home_while_away.lock().is_some() {
            return false;
        }
        let visible: i64 = self.monitors().iter().map(|(a, _)| r.overlap_area(a)).sum();
        if (visible as f64) >= 0.6 * (r.w as i64 * r.h as i64) as f64 {
            return false;
        }
        let (a, s) = self.primary();
        let m = (24.0 * s) as i32;
        self.move_face((a.right() - r.w - m, a.bottom() - r.h - m));
        true
    }

    pub fn fly_to(&self, target: Option<(i32, i32)>) {
        let Some(r) = self.rect(FACE) else { return };
        {
            let mut home = self.home_while_away.lock();
            if home.is_none() {
                *home = Some((r.x, r.y));
            }
        }
        *self.click_target.lock() = target;
        let Some((x, y)) = target else { return };
        let s = self.face_scale();
        let face = (r.w as f64 - 16.0 * s).max(1.0);
        let hand_y = 4.0 * s + face * 0.26;
        let a = self.area_at((x, y));
        let mut nx = x - r.w - 2;
        if nx < a.x {
            nx = x + 12;
        }
        let ny = (y + (20.0 * s) as i32 - hand_y as i32).clamp(a.y, (a.bottom() - r.h).max(a.y));
        self.move_face((nx, ny));
    }

    pub fn fly_home(&self) {
        *self.click_target.lock() = None;
        if let Some(p) = self.home_while_away.lock().take() {
            self.move_face(p);
        }
    }

    pub fn is_away(&self) -> bool {
        self.home_while_away.lock().is_some()
    }

    pub fn follow(&self) {
        let Some(panel) = self.get(PANEL) else { return };
        if !panel.is_visible().unwrap_or(false) {
            return;
        }
        if let Some(p) = self.place_beside(PANEL) {
            let _ = panel.set_position(PhysicalPosition::new(p.0, p.1));
        }
    }

    pub fn place_beside(&self, label: &str) -> Option<(i32, i32)> {
        let win = self.get(label)?;
        let ws = win.outer_size().ok()?;
        let s = win.scale_factor().unwrap_or(1.0);
        let (ml, mt, mb) = ((CARD_MARGIN.0 * s) as i32, (CARD_MARGIN.1 * s) as i32, (CARD_MARGIN.2 * s) as i32);
        let card = Rect { x: 0, y: 0, w: ws.width as i32 - 2 * ml, h: ws.height as i32 - mt - mb };
        let Some(a) = self.rect(FACE) else {
            let (p, _) = self.primary();
            return Some((p.x + (p.w - ws.width as i32) / 2, p.y + (60.0 * s) as i32));
        };
        let area = self.area_at((a.x + a.w / 2, a.y + a.h / 2));
        let target = *self.click_target.lock();
        let gap = (8.0 * s) as i32;
        let keep = (50.0 * s) as i32;
        if label == PANEL {
            if let Some((dx, dy)) = *self.panel_offset.lock() {
                let c = Rect { x: a.x + dx + ml, y: a.y + dy + mt, ..card };
                if !target.map(|t| c.grown(keep).contains(t)).unwrap_or(false) {
                    let c = nudge(c, &area);
                    return Some((c.x - ml, c.y - mt));
                }
            }
        }
        let (w, h) = (card.w, card.h);
        let spots = [
            (a.right() - w, a.y - gap - h),
            (a.x - gap - w, a.bottom() - h),
            (a.right() - w, a.bottom() + gap),
            (a.right() + gap, a.bottom() - h),
            (a.x, a.y - gap - h),
            (a.x, a.bottom() + gap),
            (a.right() + gap, a.y),
            (a.x - gap - w, a.y),
        ];
        let rects: Vec<Rect> = spots.iter().map(|&(x, y)| Rect { x, y, w, h }).collect();
        let pick = rects
            .iter()
            .find(|r| r.inside(&area) && !target.map(|t| r.grown(keep).contains(t)).unwrap_or(false))
            .or_else(|| rects.iter().find(|r| r.inside(&area) && !r.overlaps(&a)))
            .copied()
            .unwrap_or(rects[0]);
        let c = nudge(pick, &area);
        Some((c.x - ml, c.y - mt))
    }

    pub fn place_pill(&self) {
        let Some(w) = self.get(PILL) else { return };
        let Ok(sz) = w.outer_size() else { return };
        let a = self.face_area();
        let s = w.scale_factor().unwrap_or(1.0);
        let x = a.x + (a.w - sz.width as i32) / 2;
        let y = a.bottom() - sz.height as i32 - (10.0 * s) as i32;
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }

    pub fn center_on_primary(&self, label: &str) {
        let Some(w) = self.get(label) else { return };
        let Ok(sz) = w.outer_size() else { return };
        let (a, _) = self.primary();
        let _ = w.set_position(PhysicalPosition::new(a.x + (a.w - sz.width as i32) / 2, a.y + (a.h - sz.height as i32) / 2));
    }

    pub fn show(&self, label: &str, focus: bool) {
        if let Some(w) = self.get(label) {
            let _ = w.show();
            if focus {
                let _ = w.set_focus();
            }
        }
    }

    pub fn hide(&self, label: &str) {
        if let Some(w) = self.get(label) {
            let _ = w.hide();
        }
    }

    pub fn visible(&self, label: &str) -> bool {
        self.get(label).and_then(|w| w.is_visible().ok()).unwrap_or(false)
    }
}

fn nudge(mut r: Rect, area: &Rect) -> Rect {
    r.x = r.x.clamp(area.x, (area.right() - r.w).max(area.x));
    r.y = r.y.clamp(area.y, (area.bottom() - r.h).max(area.y));
    r
}

/// Click-through windows (the pill): only the rects the page reports take clicks.
pub struct HitAreas {
    rects: Mutex<std::collections::HashMap<String, Vec<(f64, f64, f64, f64)>>>,
    ignoring: Mutex<std::collections::HashMap<String, bool>>,
}

impl HitAreas {
    pub fn new() -> Self {
        Self { rects: Mutex::new(Default::default()), ignoring: Mutex::new(Default::default()) }
    }

    pub fn set(&self, label: &str, rects: Vec<(f64, f64, f64, f64)>) {
        self.rects.lock().insert(label.to_owned(), rects);
    }

    /// Called every tick: let clicks through unless the mouse is over a reported rect.
    pub fn update(&self, win: &Windows) {
        for label in [PILL] {
            let Some(w) = win.get(label) else { continue };
            if !w.is_visible().unwrap_or(false) {
                continue;
            }
            let over = (|| {
                let c = w.cursor_position().ok()?;
                let p = w.inner_position().ok()?;
                let s = w.scale_factor().ok()?;
                let (x, y) = ((c.x - p.x as f64) / s, (c.y - p.y as f64) / s);
                let rects = self.rects.lock();
                Some(rects.get(label)?.iter().any(|&(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh))
            })()
            .unwrap_or(false);
            let ignore = !over;
            let mut ig = self.ignoring.lock();
            if ig.get(label) != Some(&ignore) {
                ig.insert(label.to_owned(), ignore);
                let _ = w.set_ignore_cursor_events(ignore);
            }
        }
    }
}

/// The menu window for each kind (logical px): the card plus shadow room (same margins as the panel).
/// Sized before it shows, never while it is up.
pub fn menu_size(kind: &str, f: f64) -> (f64, f64) {
    let f = f.clamp(18.0, 30.0);
    let (w, h) = if kind == "tray" { (f * 17.0, f * 17.7) } else { (f * 13.0, f * 13.7) };
    (w.round() + 52.0, h.round() + 52.0)
}

impl Windows {
    /// Show the menu of this kind beside the point (physical px), kept on that screen.
    pub fn show_menu_at(&self, x: i32, y: i32, kind: &str, font_size: u32) {
        let Some(m) = self.get(MENU) else { return };
        let (lw, lh) = menu_size(kind, font_size as f64);
        let _ = m.set_size(tauri::LogicalSize::new(lw, lh));
        let scale = m.scale_factor().unwrap_or(1.0);
        let a = self.area_at((x, y));
        let (w, h) = ((lw * scale).round() as i32, (lh * scale).round() as i32);
        // the card sits inside the window's shadow margin (left 26, top 16, right 26, bottom 36)
        let mut mx = x - 22;
        let mut my = y - 12;
        if mx + w > a.right() {
            mx = x - w + 22;
        }
        if my + h > a.bottom() {
            my = y - h + 32;
        }
        mx = mx.clamp(a.x, (a.right() - w).max(a.x));
        my = my.clamp(a.y, (a.bottom() - h).max(a.y));
        let _ = m.set_position(PhysicalPosition::new(mx, my));
        let _ = m.show();
        let _ = m.set_focus();
    }
}
