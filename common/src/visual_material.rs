//! Shared lightweight material tokens for the native shell UI.
//! Original Rust palette implementation; preblended colors, no GPU or OS state changes.
use crate::style::{Style, style};

pub fn enabled() -> bool { style() == Style::Dock }

/// Shared visual policy. Balanced is the backward-compatible default.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum VisualProfile { Balanced, Performance, Aesthetic }
impl VisualProfile {
    pub fn from_setting(value:u32)->Self {
        match value {1=>Self::Performance,2=>Self::Aesthetic,_=>Self::Balanced}
    }
    pub fn frame_ms(self)->u32 {match self {Self::Performance=>33,_=>16}}
    pub fn media_seconds(self)->u32 {match self {Self::Performance=>30,Self::Balanced=>10,Self::Aesthetic=>5}}
    pub fn magnification(self)->f32 {match self {Self::Performance=>0.0,Self::Balanced=>0.75,Self::Aesthetic=>1.0}}
    pub fn rim_segments(self)->i32 {match self {Self::Performance=>0,Self::Balanced=>24,Self::Aesthetic=>48}}
    pub fn glass_bands(self)->i32 {match self {Self::Performance=>1,Self::Balanced=>12,Self::Aesthetic=>24}}
    pub fn glass_detail(self)->f32 {match self {Self::Performance=>0.0,Self::Balanced=>0.65,Self::Aesthetic=>1.0}}
}

pub const PROFILE_FILE:&str="topbar-visual-profile.txt";

fn parse_profile(value:&str)->VisualProfile {
    VisualProfile::from_setting(value.trim().parse().unwrap_or(0))
}
fn load_profile()->VisualProfile {
    use std::io::Read;
    // Read only the tiny numeric preference, not an unbounded file.
    let Some(dir)=std::env::var_os("APPDATA").filter(|v|!v.is_empty())else{return VisualProfile::Balanced};
    let path=std::path::PathBuf::from(dir).join(PROFILE_FILE);
    let Ok(file)=std::fs::File::open(path)else{return VisualProfile::Balanced};
    let mut value=String::new();
    if file.take(33).read_to_string(&mut value).is_err() || value.len()>32 {return VisualProfile::Balanced;}
    parse_profile(&value)
}
static PROFILE_CACHE:std::sync::Mutex<Option<(std::time::Instant,VisualProfile)>>=std::sync::Mutex::new(None);

/// Other native processes follow the per-user preference on demand.
/// No worker thread or timer is started by this cache.
pub fn profile()->VisualProfile {
    let mut cache=PROFILE_CACHE.lock().unwrap_or_else(|e|e.into_inner());
    if let Some((at,profile))=*cache {
        if at.elapsed()<std::time::Duration::from_secs(1){return profile;}
    }
    let value=load_profile();
    *cache=Some((std::time::Instant::now(),value));
    value
}
pub fn invalidate_profile(){*PROFILE_CACHE.lock().unwrap_or_else(|e|e.into_inner())=None;}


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

/// Opaque glass-inspired body tint. Pure color math, not refraction or blur.
/// The shallow top highlight and lower shadow are baked into cached surfaces.
pub fn glass_body(bg:u32,accent:u32,vertical:f32,detail:f32)->u32 {
    let t=if vertical.is_finite(){vertical.clamp(0.0,1.0)}else{0.5};
    let q=if detail.is_finite(){detail.clamp(0.0,1.0)}else{0.0};
    let base=blend(bg,accent,0.025*q);
    let shine=(1.0-t).powi(3)*if dark(bg){0.13}else{0.20};
    let depth=t.powi(4)*if dark(bg){0.12}else{0.065};
    blend(blend(base,0xffffff,shine*q),0,depth*q)
}

/// A soft inner reflection derived from the material, no extra texture.
pub fn glass_inner_edge(bg:u32,rim:u32,depth:f32)->u32 {
    let t=if depth.is_finite(){depth.clamp(0.0,1.0)}else{1.0};
    blend(bg,rim,0.48*(1.0-t).powi(2))
}

/// Material for a raised input or card. A modest tint avoids washing out
/// text on light themes; detail zero keeps the ordinary surface color.
pub fn glass_card(bg:u32,accent:u32,detail:f32)->u32 {
    glass_body(surface(bg),accent,0.4,detail)
}
pub fn glass_chrome(bg:u32,accent:u32,detail:f32)->u32 {
    glass_body(bg,accent,0.45,detail)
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
    fn shared_profile_parsing_preserves_legacy_values() {
        assert_eq!(parse_profile("0"),VisualProfile::Balanced);
        assert_eq!(parse_profile("1\n"),VisualProfile::Performance);
        assert_eq!(parse_profile("2"),VisualProfile::Aesthetic);
        assert_eq!(parse_profile("invalid"),VisualProfile::Balanced);
        assert_eq!(parse_profile("4294967295"),VisualProfile::Balanced);
        assert_eq!(VisualProfile::Performance.glass_detail(),0.0);
        assert!(VisualProfile::Balanced.glass_detail()<VisualProfile::Aesthetic.glass_detail());
    }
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
    fn glass_body_is_bounded_and_profile_zero_preserves_base() {
        for bg in [0,0x202020,0xeeeeee,0xffffff] {
            assert_eq!(glass_body(bg,0xff8800,0.0,0.0),bg);
            assert!(glass_body(bg,0xff8800,0.0,1.0)<=0xffffff);
            assert!(glass_body(bg,0xff8800,1.0,1.0)<=0xffffff);
            assert!(glass_body(bg,0xff8800,f32::NAN,f32::NAN)<=0xffffff);
        }
        assert!(glass_body(0x202020,0x202020,0.0,1.0)>glass_body(0x202020,0x202020,1.0,1.0));
        assert_eq!(glass_card(0x202020,0xffffff,0.0),surface(0x202020));
        assert_eq!(glass_chrome(0xeeeeee,0xffffff,0.0),0xeeeeee);
        assert_eq!(glass_inner_edge(0x202020,0xffffff,1.0),0x202020);
        assert!(glass_inner_edge(0x202020,0xffffff,0.0)>0x202020);
    }
    #[test]
    fn rim_and_sidebar_have_visible_separation() {
        assert!(rim(0x202020) > surface(0x202020));
        assert!(rim(0xf0f0f0) < sidebar(0xf0f0f0));
    }
}
