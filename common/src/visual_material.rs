//! Shared lightweight material tokens for the native shell UI.
//! Original Rust palette implementation; preblended colors, no GPU or OS state changes.
use crate::style::{Style, style};

pub fn enabled() -> bool { style() == Style::Dock }

pub fn dark(bg: u32) -> bool {
    let r = bg & 255;
    let g = (bg >> 8) & 255;
    let b = (bg >> 16) & 255;
    299 * r + 587 * g + 114 * b < 128_000
}

fn blend(a: u32, b: u32, amount: f32) -> u32 {
    let t = amount.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32);
        (x + (y - x) * t).round() as u32
    };
    ch(0) | ch(8) << 8 | ch(16) << 16
}

pub fn surface(bg: u32) -> u32 {
    blend(bg, 0xffffff, if dark(bg) { 0.06 } else { 0.45 })
}

pub fn sidebar(bg: u32) -> u32 {
    blend(bg, if dark(bg) { 0xffffff } else { 0 }, 0.035)
}

pub fn rim(bg: u32) -> u32 {
    blend(bg, if dark(bg) { 0xffffff } else { 0 }, if dark(bg) { 0.19 } else { 0.12 })
}

pub fn selection(bg: u32, accent: u32) -> u32 {
    blend(surface(bg), accent, if dark(bg) { 0.22 } else { 0.15 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_respects_luminance_and_color_range() {
        assert!(dark(0x202020));
        assert!(!dark(0xf0f0f0));
        for bg in [0, 0x202020, 0xf0f0f0, 0xffffff] {
            for c in [surface(bg), sidebar(bg), rim(bg), selection(bg, 0xff8000)] {
                assert!(c <= 0xffffff);
            }
        }
    }
    #[test]
    fn rim_and_sidebar_have_visible_separation() {
        assert!(rim(0x202020) > surface(0x202020));
        assert!(rim(0xf0f0f0) < sidebar(0xf0f0f0));
    }
}
