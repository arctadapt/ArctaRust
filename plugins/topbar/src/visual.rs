//! Native visual math shared by the Dock and shell flyouts. No Windows handles, threads or I/O.
use super::{mix, rgb};

// Dock timing curve adapted from WacOS src/shell/anim.cpp at
// 2beced5c913f58ae7740408b492933eace017de2 (MIT); bounded Rust solver.
// MIT License
// 
// Copyright (c) 2026 renzyxx
// 
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
// 
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
// 
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.
pub(super) fn dock_ease(t: f32) -> f32 {
    visual_bezier(t, 0.25, 0.1, 0.25, 1.0)
}

// Port of the WacOS MIT animation curves, using bounded bisection.
pub(super) fn visual_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if t <= 0.0 { return 0.0; }
    if t >= 1.0 { return 1.0; }
    // Solve x(u) = t for monotone x control points.
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..16 {
        let u = (lo + hi) * 0.5;
        let v = 1.0 - u;
        let x = 3.0 * x1 * v * v * u + 3.0 * x2 * v * u * u + u * u * u;
        if x < t { lo = u; } else { hi = u; }
    }
    let u = (lo + hi) * 0.5;
    let v = 1.0 - u;
    (3.0 * y1 * v * v * u + 3.0 * y2 * v * u * u + u * u * u).clamp(0.0, 1.0)
}

// WacOS MIT src/shell/anim.cpp: fast panel fade, adapted to our existing
// translation-only flyout. No extra surface or timer is required.
pub(super) fn glass_panel_progress(age_ms: f32) -> f32 {
    visual_bezier((age_ms / 80.0).clamp(0.0, 1.0), 0.0, 0.0, 0.58, 1.0)
}

// WacOS MIT src/comum/vidro.h: clear glass ambient rim and opposite
// specular highlights. Approximation for our cached GDI surface; not real blur.
pub(super) fn glass_rim_color(bg: u32, t: f32, upper: bool) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let dark = (bg & 255) + ((bg >> 8) & 255) + ((bg >> 16) & 255) < 384;
    let ambient = if dark { 0.24 } else { 0.42 };
    let gain = if dark { 0.75 } else { 0.95 };
    let specular = if upper { 0.42 * (1.0 - t) } else { 0.20 * t };
    mix(bg, rgb(255, 255, 255), (ambient + gain * specular * 0.85_f32).min(1.0))
}

#[cfg(test)]
mod dock_timing_tests {
    use super::{dock_ease, glass_panel_progress, glass_rim_color, rgb};
    #[test]
    fn exact_endpoints_and_monotone_timing() {
        assert_eq!(dock_ease(0.0), 0.0);
        assert_eq!(dock_ease(1.0), 1.0);
        let mut last = 0.0;
        for i in 1..=1000 {
            let v = dock_ease(i as f32 / 1000.0);
            assert!(v >= last && v <= 1.0);
            last = v;
        }
    }
    #[test]
    fn glass_panel_finishes_and_rim_has_opposite_highlights() {
        assert_eq!(glass_panel_progress(-1.0), 0.0);
        assert_eq!(glass_panel_progress(80.0), 1.0);
        assert!(glass_panel_progress(40.0) > 0.5);
        let bg = rgb(30, 30, 30);
        let red = |c: u32| c & 255;
        assert!(red(glass_rim_color(bg, 0.0, true)) > red(glass_rim_color(bg, 1.0, true)));
        assert!(red(glass_rim_color(bg, 1.0, false)) > red(glass_rim_color(bg, 0.0, false)));
    }
    #[test]
    fn matches_standard_bezier_midpoint() {
        assert!((dock_ease(0.5) - 0.8024).abs() < 0.0001);
    }
}

/// WacOS MIT src/shell/dock.cpp: cosine-squared spatial falloff.
/// Distances are measured in slots here, so hit targets remain stable.
fn dock_weight(distance: f32) -> f32 {
    let d = distance.abs() / 2.6;
    if d >= 1.0 { 0.0 } else { (d * std::f32::consts::FRAC_PI_2).cos().powi(2) }
}

pub(super) fn dock_zoom(center: f32, near: f32, far: f32) -> f32 {
    0.28 * (center + dock_weight(1.0) * near + dock_weight(2.0) * far).clamp(0.0, 1.0)
}

/// Keep headroom for magnification even when the Dock has many apps.
pub(super) fn dock_base_size(requested: i32, capacity: i32) -> i32 {
    requested.min((capacity.max(1) as f32 / 1.28).floor() as i32).max(1)
}

pub(super) fn glass_tile_color(base: u32, bg: u32) -> u32 {
    let dark = (bg & 255) + ((bg >> 8) & 255) + ((bg >> 16) & 255) < 384;
    mix(base, rgb(255, 255, 255), if dark { 0.10 } else { 0.42 })
}

#[cfg(test)]
mod geometry_tests {
    use super::*;
    #[test]
    fn magnification_falls_off_and_is_bounded() {
        assert_eq!(dock_weight(0.0), 1.0);
        assert!(dock_weight(1.0) > dock_weight(2.0));
        assert!(dock_weight(2.0) > 0.0);
        assert_eq!(dock_weight(3.0), 0.0);
        assert_eq!(dock_zoom(1.0, 1.0, 1.0), 0.28);
        assert_eq!(dock_zoom(0.0, 0.0, 0.0), 0.0);
    }
    #[test]
    fn crowded_dock_preserves_hit_bounds() {
        for capacity in 1..100 {
            let base = dock_base_size(64, capacity);
            assert!(base >= 1);
            assert!((base as f32 * 1.28) as i32 <= capacity);
        }
        assert_eq!(dock_base_size(24, 40), 24);
    }
    #[test]
    fn glass_tile_tracks_palette_luminance() {
        let base = rgb(100, 100, 100);
        assert!((glass_tile_color(base, rgb(230, 230, 230)) & 255) > (glass_tile_color(base, rgb(25, 25, 25)) & 255));
    }
}
