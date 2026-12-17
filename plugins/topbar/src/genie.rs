//! CPU-side geometry for a future compositor-backed Genie transition.
//! Adapted from WacOS MIT snapshot 2beced5c913f58ae7740408b492933eace017de2,
//! src/shell/genio.cpp. Full MIT notice in visual.rs.
//! Pure geometry only: does not capture windows, hook other processes or change window state.
#![allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bounds {
    pub left: f32, pub top: f32, pub right: f32, pub bottom: f32,
}
fn smooth(start: f32, end: f32, value: f32) -> f32 {
    let t = ((value - start) / (end - start)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }

/// A shared vertical boundary for each band. Adjacent bands use the same value.
fn boundary_y(window: Bounds, slot: Bounds, v: f32, progress: f32) -> f32 {
    let from = lerp(window.top, window.bottom, v);
    let to = lerp(slot.top, slot.bottom, v);
    lerp(from, to, smooth(0.05 + (1.0 - v) * 0.35, 1.0, progress))
}

/// Calculate one band at a normalized time. 0 = original window; 1 = Dock target.
/// Supports the reverse transition by supplying descending progress.
pub(super) fn strip(window: Bounds, slot: Bounds, index: usize, count: usize, progress: f32) -> Option<Bounds> {
    if count == 0 || index >= count || !progress.is_finite() { return None; }
    for b in [window, slot] {
        if ![b.left,b.top,b.right,b.bottom].iter().all(|x| x.is_finite()) || b.right <= b.left || b.bottom <= b.top { return None; }
    }
    let p = progress.clamp(0.0, 1.0);
    let v0 = index as f32 / count as f32;
    let v1 = (index + 1) as f32 / count as f32;
    if p == 0.0 || p == 1.0 {
        let b = if p == 0.0 { window } else { slot };
        return Some(Bounds { top: lerp(b.top,b.bottom,v0), bottom: lerp(b.top,b.bottom,v1), ..b });
    }
    let a = boundary_y(window, slot, v0, p);
    let b = boundary_y(window, slot, v1, p);
    let funnel = smooth(0.0, 0.35, p);
    let height = if slot.top > window.top + 1.0 {
        smooth(window.top, slot.top, (a + b) * 0.5)
    } else { 1.0 };
    let k = funnel * height;
    Some(Bounds { left: lerp(window.left,slot.left,k), right: lerp(window.right,slot.right,k), top: a.min(b), bottom: a.max(b) })
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: Bounds = Bounds { left: 100.0, top: 100.0, right: 900.0, bottom: 700.0 };
    const S: Bounds = Bounds { left: 450.0, top: 990.0, right: 490.0, bottom: 1030.0 };
    #[test]
    fn endpoints_and_reverse() {
        assert_eq!(strip(W,S,0,1,0.0), Some(W));
        assert_eq!(strip(W,S,0,1,1.0), Some(S));
        assert_eq!(strip(W,S,0,0,0.5), None);
        assert_eq!(strip(W,S,0,1,f32::NAN), None);
    }
    #[test]
    fn bands_remain_finite_and_nonnegative() {
        for step in 0..=100 {
            for band in 0..32 {
                let b = strip(W,S,band,32,step as f32 / 100.0).unwrap();
                assert!(b.left.is_finite() && b.top.is_finite());
                assert!(b.right >= b.left && b.bottom >= b.top);
            }
        }
    }
    #[test]
    fn endpoints_cover_entire_surface() {
        for (p, expected) in [(0.0,W),(1.0,S)] {
            let a=strip(W,S,0,32,p).unwrap();
            let b=strip(W,S,31,32,p).unwrap();
            assert_eq!(a.top,expected.top);
            assert_eq!(b.bottom,expected.bottom);
            assert_eq!(a.left,expected.left);
            assert_eq!(b.right,expected.right);
        }
    }
}
