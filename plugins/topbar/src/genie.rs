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

/// Shared strip count for the native thumbnail and synthetic compositor.
/// More bands than the earlier prototype reduce stair-stepping, while
/// keeping the short-lived compositor workload bounded.
pub(super) const GENIE_BANDS:usize=32;

/// Adjacent strips share the same vertical boundary. The edge nearer the
/// Dock leads, creating a stretch before the far edge follows, and a
/// monotone remap keeps the content from folding over itself.
fn boundary_y(window:Bounds,slot:Bounds,v:f32,p:f32,toward_bottom:bool)->f32{
    let near=smooth(0.0,0.86,p);
    let far=smooth(0.14,1.0,p);
    let (top,bottom)=if toward_bottom{
        (lerp(window.top,slot.top,far),lerp(window.bottom,slot.bottom,near))
    }else{
        (lerp(window.top,slot.top,near),lerp(window.bottom,slot.bottom,far))
    };
    // Unusual overlapping targets must never invert an edge. The uniform
    // interpolation is the safe geometrical fallback, not another capture.
    let (top,bottom)=if bottom>=top{(top,bottom)}else{
        (lerp(window.top,slot.top,p),lerp(window.bottom,slot.bottom,p))
    };
    let bend=0.48*4.0*p*(1.0-p)*if toward_bottom{1.0}else{-1.0};
    lerp(top,bottom,v+bend*v*(1.0-v))
}

/// Calculate a band of a tapered, curved transition. The relative row
/// controls the funnel rather than its absolute screen Y, so a small
/// floating app close to the Dock still deforms instead of just shrinking.
/// Reverse uses the identical geometry at descending progress.
pub(super) fn strip(window: Bounds, slot: Bounds, index: usize, count: usize, progress: f32) -> Option<Bounds> {
    if count == 0 || index >= count || !progress.is_finite() { return None; }
    for b in [window, slot] {
        if ![b.left,b.top,b.right,b.bottom].iter().all(|x| x.is_finite()) || b.right <= b.left || b.bottom <= b.top { return None; }
    }
    let p=progress.clamp(0.0,1.0);
    let v0=index as f32/count as f32;
    let v1=(index+1) as f32/count as f32;
    if p==0.0||p==1.0{
        let b=if p==0.0{window}else{slot};
        return Some(Bounds{top:lerp(b.top,b.bottom,v0),bottom:lerp(b.top,b.bottom,v1),..b});
    }
    let toward_bottom=slot.top+slot.bottom>=window.top+window.bottom;
    let row=(v0+v1)*0.5;
    let near=if toward_bottom{row}else{1.0-row};
    let delay=0.40*(1.0-near);
    let squeeze=smooth(delay,0.83+0.17*(1.0-near),p);
    Some(Bounds{
        left:lerp(window.left,slot.left,squeeze),
        right:lerp(window.right,slot.right,squeeze),
        top:boundary_y(window,slot,v0,p,toward_bottom),
        bottom:boundary_y(window,slot,v1,p,toward_bottom),
    })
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
    #[test]
    fn normal_window_close_to_dock_still_has_a_taper(){
        let w=Bounds{left:70.0,top:510.0,right:470.0,bottom:720.0};
        let s=Bounds{left:420.0,top:730.0,right:464.0,bottom:774.0};
        let upper=strip(w,s,0,GENIE_BANDS,0.45).unwrap();
        let lower=strip(w,s,GENIE_BANDS-1,GENIE_BANDS,0.45).unwrap();
        assert!(upper.right-upper.left>lower.right-lower.left);
        assert!(upper.left<lower.left);
        let above=Bounds{left:420.0,top:30.0,right:464.0,bottom:74.0};
        let upper=strip(w,above,0,GENIE_BANDS,0.45).unwrap();
        let lower=strip(w,above,GENIE_BANDS-1,GENIE_BANDS,0.45).unwrap();
        assert!(upper.right-upper.left<lower.right-lower.left);
    }
    #[test]
    fn adjacent_bands_never_fold_or_leave_vertical_gaps(){
        let cases=[
            (W,S),
            (Bounds{left:300.0,top:200.0,right:600.0,bottom:490.0},S),
            (Bounds{left:260.0,top:860.0,right:1100.0,bottom:1020.0},S),
            (W,Bounds{left:600.0,top:0.0,right:640.0,bottom:40.0}),
            (W,Bounds{left:40.0,top:280.0,right:80.0,bottom:320.0}),
        ];
        for (w,s) in cases{
            for step in 0..=200{
                let p=step as f32/200.0;
                let mut last=None;
                for i in 0..GENIE_BANDS{
                    let b=strip(w,s,i,GENIE_BANDS,p).unwrap();
                    assert!(b.bottom>=b.top&&b.right>=b.left);
                    assert!(b.top>=w.top.min(s.top)-0.001&&b.bottom<=w.bottom.max(s.bottom)+0.001);
                    assert!(b.left>=w.left.min(s.left)-0.001&&b.right<=w.right.max(s.right)+0.001);
                    if let Some(v)=last{assert_eq!(b.top,v);}
                    last=Some(b.bottom);
                }
            }
        }
    }

}
