//! DirectComposition animation backend, prepared independently of GDI.
//! No window hooks or renderer replacement. Device creation is explicit and
//! used only by the opt-in smoke test until a visible surface is integrated.
#![allow(dead_code)]
use super::genie::{Bounds, strip, GENIE_BANDS};
use super::visual::dock_ease;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDevice2, IDCompositionAnimation,
};
use windows::core::{IUnknown, Result};

pub(super) const GENIE_DURATION_MS: u64 = 500;
pub(super) const GENIE_DURATION_SECONDS: f64 = GENIE_DURATION_MS as f64 / 1000.0;
pub(super) const GENIE_FRAMES: usize = 32;
const FRAMES: usize = GENIE_FRAMES;
const BANDS: usize = GENIE_BANDS;

#[derive(Clone, Copy, Debug)]
struct Segment { time: f64, value: f32, slope: f32 }

/// Piecewise-linear curves are expressed as cubic segments with zero
/// quadratic/cubic coefficients. DirectComposition interpolates on its own.
fn segments(values: &[f32], duration: f64) -> Option<Vec<Segment>> {
    if values.len() < 2 || !duration.is_finite() || duration <= 0.0 ||
        !values.iter().all(|v| v.is_finite()) { return None; }
    let dt = duration / (values.len() - 1) as f64;
    let curves: Vec<_> = values.windows(2).enumerate().map(|(i,p)| Segment {
        time: i as f64 * dt, value:p[0], slope:(p[1]-p[0])/dt as f32,
    }).collect();
    curves.iter().all(|s| s.slope.is_finite()).then_some(curves)
}

pub(super) struct BandTrack { pub x: Vec<f32>, pub y: Vec<f32>, pub width: Vec<f32>, pub height: Vec<f32> }

/// Shared normalized timeline for the diagnostic GPU renderer and the live DWM fallback.
pub(super) fn genie_progress(t: f32, reverse: bool) -> f32 {
    let t=t.clamp(0.0,1.0);
    let p=0.45*t+0.55*dock_ease(t);
    if reverse {1.0-p} else {p}
}

pub(super) fn tracks(window: Bounds, slot: Bounds, reverse: bool) -> Option<Vec<BandTrack>> {
    (0..BANDS).map(|i| {
        let mut t = BandTrack { x: Vec::with_capacity(FRAMES+1), y: Vec::with_capacity(FRAMES+1),
            width: Vec::with_capacity(FRAMES+1), height: Vec::with_capacity(FRAMES+1) };
        for frame in 0..=FRAMES {
            let p = genie_progress(frame as f32 / FRAMES as f32,reverse);
            let b = strip(window,slot,i,BANDS,p)?;
            t.x.push(b.left); t.y.push(b.top);
            t.width.push((b.right-b.left).max(0.0)); t.height.push((b.bottom-b.top).max(0.0));
        }
        Some(t)
    }).collect()
}

struct Composition {
    device: IDCompositionDevice2,
}
impl Composition {
    /// Null rendering device is valid for animation/visual objects, but not
    /// surface creation. D3D/D2D interop is deliberately a separate stage.
    fn try_new() -> Result<Self> {
        let device = unsafe { DCompositionCreateDevice2(None::<&IUnknown>)? };
        Ok(Self {device})
    }

    fn animation(&self, values: &[f32], duration: f64) -> Option<IDCompositionAnimation> {
        animation_on(&self.device, values, duration)
    }

    /// Create all curves transactionally: callers retain the native GDI path
    /// if allocation or the compositor rejects any one track.
    fn prepare_genie(&self, window: Bounds, slot: Bounds, reverse: bool) -> Option<Vec<[IDCompositionAnimation;4]>> {
        tracks(window,slot,reverse)?.into_iter().map(|t| Some([
            self.animation(&t.x,GENIE_DURATION_SECONDS)?, self.animation(&t.y,GENIE_DURATION_SECONDS)?,
            self.animation(&t.width,GENIE_DURATION_SECONDS)?, self.animation(&t.height,GENIE_DURATION_SECONDS)?,
        ])).collect()
    }
}

/// Construct animation on the same device as the receiving visual.
pub(super) fn animation_on(device: &IDCompositionDevice2, values: &[f32], duration: f64) -> Option<IDCompositionAnimation> {
        let pieces = segments(values,duration)?;
        let a = unsafe { device.CreateAnimation().ok()? };
        for s in pieces {
            unsafe { a.AddCubic(s.time,s.value,s.slope,0.0,0.0).ok()?; }
        }
        unsafe { a.End(duration,*values.last()?).ok()?; }
        Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: Bounds = Bounds {left:100.0, top:100.0, right:900.0,bottom:700.0};
    const S: Bounds = Bounds {left:450.0,top:990.0,right:490.0,bottom:1030.0};
    #[test]
    fn tracks_have_correct_endpoints_in_both_directions() {
        let forward=tracks(W,S,false).unwrap();
        let reverse=tracks(W,S,true).unwrap();
        assert_eq!(forward.len(),BANDS);
        for (f,r) in forward.iter().zip(reverse.iter()) {
            assert_eq!(f.x.len(),FRAMES+1);
            for (a,b) in [(&f.x,&r.x),(&f.y,&r.y),(&f.width,&r.width),(&f.height,&r.height)] {
                assert_eq!(a.first(),b.last());
                assert_eq!(a.last(),b.first());
                assert!(a.iter().all(|x|x.is_finite()));
            }
        }
        assert_eq!(forward[0].x[0],W.left);
        assert_eq!(forward[0].x[FRAMES],S.left);
    }
    #[test]
    fn shared_timeline_is_monotonic_and_reversible() {
        assert_eq!(genie_progress(0.0,false),0.0);
        assert_eq!(genie_progress(1.0,false),1.0);
        assert_eq!(genie_progress(0.0,true),1.0);
        assert_eq!(genie_progress(1.0,true),0.0);
        let mut last=0.0;
        for ms in 0..=GENIE_DURATION_MS {
            let t=ms as f32/GENIE_DURATION_MS as f32;
            let p=genie_progress(t,false);
            assert!(p+0.000001>=last);
            assert!((p+genie_progress(t,true)-1.0).abs()<0.000001);
            last=p;
        }
    }
    #[test]
    fn segments_meet_and_invalid_inputs_are_rejected() {
        let p=segments(&[4.0,8.0,2.0],0.5).unwrap();
        assert_eq!(p[0].value+p[0].slope*0.25,p[1].value);
        assert_eq!(p[1].value+p[1].slope*0.25,2.0);
        assert!(segments(&[1.0],1.0).is_none());
        assert!(segments(&[1.0,2.0],0.0).is_none());
        assert!(segments(&[1.0,f32::NAN],1.0).is_none());
    }
    #[test]
    #[ignore = "requires an interactive Windows compositor; run manually"]
    fn directcomposition_animation_smoke() {
        let c=Composition::try_new().expect("DirectComposition unavailable");
        let tracks=c.prepare_genie(W,S,false).expect("animation allocation failed");
        assert_eq!(tracks.len(),BANDS);
    }
}
