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

/// Reserve only the zoom headroom that the selected profile can use.
pub(super) fn dock_profile_base_size(requested:i32,capacity:i32,amount:f32)->i32{
    let amount=amount.clamp(0.0,1.0);
    requested.min((capacity.max(1) as f32/(1.0+0.28*amount)).floor() as i32).max(1)
}

/// Magnification grows from a shared lower baseline, while launch
/// movement lifts the entire icon. Neither changes the input slot.
pub(super) fn dock_icon_top(top:i32,bottom:i32,size:i32,lift:i32)->i32{
    bottom.saturating_sub(size.max(1)).saturating_sub(lift.max(0)).max(top)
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
    fn headroom_is_profile_specific_and_icons_share_baseline(){
        for capacity in 2..100 {
            for amount in [0.0,0.75,1.0] {
                let base=dock_profile_base_size(64,capacity,amount);
                assert!((base as f32*(1.0+0.28*amount)) as i32<=capacity);
            }
            assert!(dock_profile_base_size(64,capacity,0.75)>=dock_profile_base_size(64,capacity,1.0));
        }
        assert_eq!(dock_icon_top(6,50,24,0)+24,50);
        assert_eq!(dock_icon_top(6,50,36,0)+36,50);
        assert_eq!(dock_icon_top(6,50,24,8)+24,42);
        assert_eq!(dock_icon_top(6,50,44,10),6);
    }
    #[test]
    fn glass_tile_tracks_palette_luminance() {
        let base = rgb(100, 100, 100);
        assert!((glass_tile_color(base, rgb(230, 230, 230)) & 255) > (glass_tile_color(base, rgb(25, 25, 25)) & 255));
    }
}

// Analytic critically damped spring. Exact solution per elapsed interval:
// no variable-step integration error, no overshoot for a stationary start.
#[derive(Clone, Copy, Default)]
pub(super) struct Spring {
    position: f32,
    velocity: f32,
}
impl Spring {
    pub(super) fn step(&mut self, target: f32, dt: f32) {
        let target = target.clamp(0.0, 1.0);
        let dt = dt.clamp(0.0, 0.25);
        let omega = 28.0;
        let x = self.position - target;
        let c = self.velocity + omega * x;
        let decay = (-omega * dt).exp();
        let pos = target + (x + c * dt) * decay;
        let vel = (self.velocity - omega * c * dt) * decay;
        self.position = pos.clamp(0.0, 1.0);
        self.velocity = if pos != self.position { 0.0 } else { vel };
        if self.settled(target) { self.position = target; self.velocity = 0.0; }
    }
    pub(super) fn value(&self) -> f32 { self.position }
    pub(super) fn settled(&self, target: f32) -> bool {
        (self.position - target).abs() <= 0.001 && self.velocity.abs() <= 0.025
    }
}

#[cfg(test)]
mod spring_tests {
    use super::*;
    #[test]
    fn spring_is_frame_rate_independent() {
        let mut a = Spring::default();
        let mut b = Spring::default();
        for _ in 0..12 { a.step(1.0, 1.0 / 60.0); }
        for _ in 0..24 { b.step(1.0, 1.0 / 120.0); }
        assert!((a.value() - b.value()).abs() < 0.001);
    }
    #[test]
    fn retarget_stays_bounded_and_finishes() {
        let mut s = Spring::default();
        for _ in 0..4 { s.step(1.0, 0.016); }
        for _ in 0..120 {
            s.step(0.0, 0.016);
            assert!((0.0..=1.0).contains(&s.value()));
        }
        assert_eq!(s.value(), 0.0);
        assert!(s.settled(0.0));
    }
}

/// Bounded local reflection: zero slope at both the hotspot and cutoff.
pub(super) fn cursor_glint(pointer:i32,center:i32,radius:i32)->f32{
    if radius<=0{return 0.0;}
    let t=(pointer.abs_diff(center) as f32/radius as f32).min(1.0);
    (1.0-t*t).powi(2)
}

/// Approximate continuous corners with a cubic superellipse. Pixel-center
/// coverage is evaluated only during cached diagnostic surface creation.
pub(super) fn squircle_edge_distance(x:f32,y:f32,width:f32,height:f32,radius:f32)->f32{
    let r=radius.clamp(0.0,width.min(height)*0.5);
    let dx=(x-x.clamp(r,width-r)).abs();
    let dy=(y-y.clamp(r,height-r)).abs();
    r-(dx.powi(3)+dy.powi(3)).cbrt()
}

#[cfg(test)]
mod glint_tests{
    use super::*;
    #[test]
    fn reflection_is_local_symmetric_and_bounded(){
        assert_eq!(cursor_glint(50,50,30),1.0);
        assert_eq!(cursor_glint(20,50,30),0.0);
        assert_eq!(cursor_glint(80,50,30),0.0);
        assert_eq!(cursor_glint(40,50,30),cursor_glint(60,50,30));
        for x in 50..80{assert!(cursor_glint(x,50,30)>=cursor_glint(x+1,50,30));}
        assert_eq!(cursor_glint(0,0,0),0.0);
    }
    #[test]
    fn squircle_keeps_straight_edges_and_symmetric_corners(){
        let d=|x,y|squircle_edge_distance(x,y,160.0,60.0,20.0);
        assert!(d(0.5,0.5) < -0.5);
        assert!(d(80.0,30.0)>0.5);
        assert!((d(80.0,0.5)-0.5).abs()<0.0001);
        assert_eq!(d(8.0,8.0),d(152.0,52.0));
        assert!(d(8.0,8.0)>0.0);
    }
}

// The pointer is measured in actual slot widths, including layout gaps.
// A compact polynomial gives zero slope at the center and outer edge.
pub(super) fn dock_focus(pointer: i32, center: i32, pitch: i32) -> f32 {
    if pitch <= 0 { return 0.0; }
    let u = (pointer.abs_diff(center) as f32 / (2.35 * pitch as f32)).min(1.0);
    (1.0 - u * u).powi(3)
}

pub(super) const LAUNCH_MS: u64 = 560;
pub(super) fn launch_height(age: u64) -> f32 {
    if age >= LAUNCH_MS { return 0.0; }
    let (t, amplitude) = if age < 360 {
        (age as f32 / 360.0, 1.0)
    } else {
        ((age - 360) as f32 / 200.0, 0.26)
    };
    amplitude * (4.0 * t * (1.0 - t)).powi(2)
}

// Faster opacity response than travel. The final offset is exactly zero.
pub(super) fn panel_entry(age: f32, quick: bool) -> (f32, f32, bool) {
    let travel = if quick { 240.0 } else { 190.0 };
    let t = (age / travel).clamp(0.0, 1.0);
    let alpha = if quick { 1.0 - (1.0 - (age / 155.0).clamp(0.0, 1.0)).powi(3) }
        else { glass_panel_progress(age) };
    (alpha, (1.0 - t).powi(3), t >= 1.0)
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    #[test]
    fn focus_is_continuous_across_slot_boundary() {
        assert_eq!(dock_focus(10,10,48),1.0);
        assert_eq!(dock_focus(24,0,48),dock_focus(24,48,48));
        for x in 0..120 {
            assert!(dock_focus(x,0,48) >= dock_focus(x+1,0,48));
            assert_eq!(dock_focus(x,0,48),dock_focus(-x,0,48));
        }
        assert_eq!(dock_focus(120,0,48),0.0);
        assert_eq!(dock_focus(0,0,0),0.0);
    }
    #[test]
    fn launch_lands_without_lingering() {
        for t in [0,360,LAUNCH_MS,u64::MAX] { assert_eq!(launch_height(t),0.0); }
        assert_eq!(launch_height(180),1.0);
        assert!(launch_height(460)<0.3);
        for t in 0..=LAUNCH_MS { assert!((0.0..=1.0).contains(&launch_height(t))); }
    }
    #[test]
    fn panel_settles_after_becoming_opaque() {
        for quick in [false,true] {
            assert_eq!(panel_entry(0.0,quick),(0.0,1.0,false));
            let (alpha,remaining,done)=panel_entry(160.0,quick);
            assert_eq!(alpha,1.0);
            assert!(remaining>0.0 && !done);
            assert_eq!(panel_entry(250.0,quick),(1.0,0.0,true));
        }
    }
}
