//! Screen capture, resize maths and coordinate mapping (spec/ai.md §4).
//! Captures are serialised by one Mutex: two overlapping GDI captures crashed the Python app.
use anyhow::{Context, Result, anyhow};
use base64::Engine;
use image::{DynamicImage, GrayImage, RgbImage, imageops::FilterType};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;

pub const MAX_EDGE: u32 = 1456;
pub const MAX_TOKENS: u32 = 1800;
pub const FULL_EDGE: u32 = 2576;
pub const FULL_TOKENS: u32 = 4784;
pub const SCAN_EDGE: u32 = 1456;
pub const SCAN_TOKENS: u32 = 1600;
pub const JPEG_QUALITY: u8 = 82;
pub const THUMB_W: u32 = 96;
pub const THUMB_H: u32 = 54;
pub const CHANGE_THRESHOLD: f64 = 3.0;

static CAPTURE_LOCK: Mutex<()> = Mutex::new(());

/// Python `round()`: half to even.
pub fn round_half_even(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn tiles(n: u32) -> u64 {
    (n as u64).div_ceil(28)
}

fn fits(w: u32, h: u32, max_edge: u32, max_tokens: u32) -> bool {
    tiles(w) * 28 <= max_edge as u64 && tiles(h) * 28 <= max_edge as u64 && tiles(w) * tiles(h) <= max_tokens as u64
}

pub fn resized_size(w: u32, h: u32, max_edge: u32, max_tokens: u32) -> (u32, u32) {
    if fits(w, h, max_edge, max_tokens) {
        return (w, h);
    }
    if h > w {
        let (hh, ww) = resized_size(h, w, max_edge, max_tokens);
        return (ww, hh);
    }
    let aspect = w as f64 / h as f64;
    let height_of = |width: u32| (round_half_even(width as f64 / aspect)).max(1) as u32;
    let (mut lo, mut hi) = (1u32, w);
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if fits(mid, height_of(mid), max_edge, max_tokens) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, height_of(lo))
}

/// A screenshot as sent to the model. Cheap to clone (the JPEG and thumb are shared).
#[derive(Clone, Debug)]
pub struct Shot {
    pub data_b64: Arc<String>,
    pub width: u32,
    pub height: u32,
    pub screen_left: i32,
    pub screen_top: i32,
    pub screen_width: u32,
    pub screen_height: u32,
    pub thumb: Arc<Vec<u8>>,
}

impl Shot {
    /// A point in the image to physical screen pixels (clamped to the image, banker's rounding).
    pub fn to_screen(&self, x: f64, y: f64) -> (i32, i32) {
        let x = x.clamp(0.0, (self.width.max(1) - 1) as f64);
        let y = y.clamp(0.0, (self.height.max(1) - 1) as f64);
        (
            self.screen_left + round_half_even(x * self.screen_width as f64 / self.width as f64) as i32,
            self.screen_top + round_half_even(y * self.screen_height as f64 / self.height as f64) as i32,
        )
    }

    pub fn image_block(&self) -> Value {
        json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": self.data_b64.as_str()}})
    }

    /// `data:image/jpeg;base64,...` for the decision endpoint.
    pub fn data_url(&self) -> String {
        format!("data:image/jpeg;base64,{}", self.data_b64)
    }
}

fn thumb_of(img: &DynamicImage) -> Vec<u8> {
    // Pillow resized the full-res grey image with BICUBIC; CatmullRom is the same family.
    let grey: GrayImage = img.to_luma8();
    image::imageops::resize(&grey, THUMB_W, THUMB_H, FilterType::CatmullRom).into_raw()
}

pub fn from_image(img: &DynamicImage, left: i32, top: i32, max_edge: u32, max_tokens: u32) -> Result<Shot> {
    let (sw, sh) = (img.width(), img.height());
    if sw == 0 || sh == 0 {
        return Err(anyhow!("empty screenshot"));
    }
    let (w, h) = resized_size(sw, sh, max_edge, max_tokens);
    let rgb: RgbImage =
        if (w, h) == (sw, sh) { img.to_rgb8() } else { image::imageops::resize(&img.to_rgb8(), w, h, FilterType::Lanczos3) };
    let mut jpeg = Vec::with_capacity((w * h / 4) as usize);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY);
    enc.encode_image(&rgb).context("jpeg")?;
    Ok(Shot {
        data_b64: Arc::new(base64::engine::general_purpose::STANDARD.encode(&jpeg)),
        width: w,
        height: h,
        screen_left: left,
        screen_top: top,
        screen_width: sw,
        screen_height: sh,
        thumb: Arc::new(thumb_of(img)),
    })
}

/// Capture the primary monitor (physical pixels). One capture at a time across the whole app.
pub fn capture(max_edge: u32, max_tokens: u32) -> Result<Shot> {
    let _one_at_a_time = CAPTURE_LOCK.lock();
    let monitors = xcap::Monitor::all().map_err(|e| anyhow!("no monitors: {e}"))?;
    let primary = monitors
        .iter()
        .find(|m| m.is_primary().unwrap_or(false))
        .or_else(|| monitors.first())
        .ok_or_else(|| anyhow!("no monitor to capture"))?;
    let left = primary.x().unwrap_or(0);
    let top = primary.y().unwrap_or(0);
    let img = primary.capture_image().map_err(|e| anyhow!("capture failed: {e}"))?;
    drop(_one_at_a_time);
    from_image(&DynamicImage::ImageRgba8(img), left, top, max_edge, max_tokens)
}

/// True if the screen changed enough since `before` (mean abs thumb difference > threshold).
pub fn changed(before: Option<&Shot>, after: &Shot, threshold: f64) -> bool {
    let Some(before) = before else { return true };
    let (a, b) = (&before.thumb, &after.thumb);
    if a.len() != b.len() || a.is_empty() {
        return true;
    }
    let sum: u64 = a.iter().zip(b.iter()).map(|(x, y)| (*x as i64 - *y as i64).unsigned_abs()).sum();
    sum as f64 / a.len() as f64 > threshold
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_vectors() {
        let cases = [
            ((1920, 1080), (1456, 819), (1456, 819), (1920, 1080)),
            ((2560, 1440), (1456, 819), (1456, 819), (2560, 1440)),
            ((3840, 2160), (1456, 819), (1456, 819), (2576, 1449)),
            ((1366, 768), (1366, 768), (1366, 768), (1366, 768)),
            ((1280, 1024), (1280, 1024), (1232, 986), (1280, 1024)),
            ((1080, 1920), (819, 1456), (819, 1456), (1080, 1920)),
        ];
        for ((w, h), help, scan, full) in cases {
            assert_eq!(resized_size(w, h, MAX_EDGE, MAX_TOKENS), help, "help {w}x{h}");
            assert_eq!(resized_size(w, h, SCAN_EDGE, SCAN_TOKENS), scan, "scan {w}x{h}");
            assert_eq!(resized_size(w, h, FULL_EDGE, FULL_TOKENS), full, "full {w}x{h}");
        }
    }

    #[test]
    fn rounding_is_half_even() {
        assert_eq!(round_half_even(0.5), 0);
        assert_eq!(round_half_even(1.5), 2);
        assert_eq!(round_half_even(2.5), 2);
        assert_eq!(round_half_even(-0.5), 0);
        assert_eq!(round_half_even(-1.5), -2);
        assert_eq!(round_half_even(2.4999), 2);
    }

    fn shot(w: u32, h: u32, sw: u32, sh: u32) -> Shot {
        Shot {
            data_b64: Arc::new(String::new()),
            width: w,
            height: h,
            screen_left: 0,
            screen_top: 0,
            screen_width: sw,
            screen_height: sh,
            thumb: Arc::new(vec![0; 96 * 54]),
        }
    }

    #[test]
    fn coordinates_map_to_the_screen() {
        let s = shot(1456, 819, 2560, 1440);
        assert_eq!(s.to_screen(0.0, 0.0), (0, 0));
        assert_eq!(s.to_screen(728.0, 409.5), (1280, 720));
        assert_eq!(s.to_screen(5000.0, -3.0), (2558, 0));
        // half-even: 1 * 3 / 2 = 1.5 -> 2 ; 5 * 3 / 2 = 7.5 -> 8 ; 3 * 3 / 2 = 4.5 -> 4
        let s = shot(2, 2, 3, 3);
        assert_eq!(s.to_screen(1.0, 1.0), (2, 2));
        let s = shot(10, 10, 15, 15);
        assert_eq!(s.to_screen(3.0, 5.0), (4, 8));
        let mut s = shot(100, 100, 100, 100);
        s.screen_left = -1920;
        assert_eq!(s.to_screen(10.0, 10.0), (-1910, 10));
    }

    #[test]
    fn from_image_resizes_and_detects_change() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(1920, 1080, image::Rgb([200, 100, 50])));
        let a = from_image(&img, 0, 0, MAX_EDGE, MAX_TOKENS).unwrap();
        assert_eq!((a.width, a.height, a.screen_width, a.screen_height), (1456, 819, 1920, 1080));
        assert!(a.image_block()["source"]["data"].as_str().unwrap().starts_with("/9j/"));
        assert_eq!(a.thumb.len(), 96 * 54);
        let same = from_image(&img, 0, 0, MAX_EDGE, MAX_TOKENS).unwrap();
        assert!(!changed(Some(&a), &same, CHANGE_THRESHOLD));
        assert!(changed(None, &same, CHANGE_THRESHOLD));
        let dark = DynamicImage::ImageRgb8(RgbImage::from_pixel(1920, 1080, image::Rgb([10, 10, 10])));
        let b = from_image(&dark, 0, 0, MAX_EDGE, MAX_TOKENS).unwrap();
        assert!(changed(Some(&a), &b, CHANGE_THRESHOLD));
    }
}
