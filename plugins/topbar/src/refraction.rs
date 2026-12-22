//! Bounded, CPU reference implementation of a refractive glass capsule.
//! Only receives caller-owned pixels. No desktop capture or OS effects.
//! The diagnostic caches this material; it is not a live GPU shader.
const MAX_PIXELS:usize=1600*400;

fn layout(w:u32,h:u32)->Option<usize>{
    if w==0 || h==0 || w>1600 || h>400{return None;}
    let n=(w as usize).checked_mul(h as usize)?;
    (n<=MAX_PIXELS).then_some(n*4)
}
fn mix(a:f32,b:f32,t:f32)->f32{a+(b-a)*t}
fn sample(src:&[u8],w:u32,h:u32,x:f32,y:f32,c:usize)->f32{
    let x=x.clamp(0.0,(w-1) as f32);
    let y=y.clamp(0.0,(h-1) as f32);
    let (x0,y0)=(x.floor() as usize,y.floor() as usize);
    let (x1,y1)=((x0+1).min(w as usize-1),(y0+1).min(h as usize-1));
    let get=|x:usize,y:usize|src[(y*w as usize+x)*4+c] as f32;
    let tx=x-x0 as f32;let ty=y-y0 as f32;
    mix(mix(get(x0,y0),get(x1,y0),tx),mix(get(x0,y1),get(x1,y1),tx),ty)
}

/// Refract a rounded capsule across a private BGRX backdrop. Preserve pixels
/// outside the capsule and use bilinear sampling to avoid jagged displacement.
fn render(src:&[u8],dst:&mut[u8],w:u32,h:u32,detail:f32)->Option<()>{
    let n=layout(w,h)?;
    if src.len()!=n || dst.len()!=n || !detail.is_finite(){return None;}
    dst.copy_from_slice(src);
    let q=detail.clamp(0.0,1.0);
    if q==0.0 || w<32 || h<32{return Some(());}
    let cx=(w as f32-1.0)*0.5;let cy=(h as f32-1.0)*0.5;
    let radius=(h as f32*0.32).min(36.0).max(8.0);
    let half=(cx-12.0-radius).max(0.0);
    let y0=(cy-radius).floor().max(0.0) as u32;
    let y1=((cy+radius).ceil() as u32+1).min(h);
    for y in y0..y1{
        for x in 0..w{
            let dx=x as f32-cx;
            let dy=y as f32-cy;
            let nx=dx-dx.clamp(-half,half);
            let d=(nx*nx+dy*dy).sqrt();
            if d>=radius{continue;}
            let edge=(d/radius).clamp(0.0,1.0);
            let normal=if d>0.001{(nx/d,dy/d)}else{(0.0,0.0)};
            let shift=q*radius*0.30*edge.powi(3);
            let sx=x as f32-normal.0*shift;
            let sy=y as f32-normal.1*shift;
            let rim=((edge-0.80)/0.20).clamp(0.0,1.0).powi(2);
            let top=(0.5-dy/(2.0*radius)).clamp(0.0,1.0);
            let idx=(y as usize*w as usize+x as usize)*4;
            let coverage=(radius-d).min(1.0);
            for c in 0..3{
                let refracted=sample(src,w,h,sx,sy,c);
                let tint=[225.0,215.0,205.0][c];
                let body=mix(refracted,tint,q*0.17);
                let shine=mix(body,255.0,rim*top*q*0.58);
                let shaded=mix(shine,20.0,rim*(1.0-top)*q*0.22);
                dst[idx+c]=mix(src[idx+c] as f32,shaded,coverage).round().clamp(0.0,255.0) as u8;
            }
            dst[idx+3]=255;
        }
    }
    Some(())
}

/// Direct2D uses normalized red and green channels as the X and Y
/// displacement offsets. Keep the reference texture independent of the GPU.
pub(super) const DISPLACEMENT_SCALE:f32=24.0;
pub(super) fn displacement_map(w:u32,h:u32,detail:f32)->Option<Vec<u8>>{
    let n=layout(w,h)?;
    if !detail.is_finite(){return None;}
    let q=detail.clamp(0.0,1.0);
    let mut map=vec![128;n];
    for p in map.chunks_exact_mut(4){p[0]=0;p[3]=255;}
    if q==0.0 || w<32 || h<32{return Some(map);}
    let cx=(w as f32-1.0)*0.5;
    let cy=(h as f32-1.0)*0.5;
    let radius=(h as f32*0.32).min(36.0).max(8.0);
    let half=(cx-12.0-radius).max(0.0);
    let encode=|v:f32|((0.5+v/DISPLACEMENT_SCALE)*255.0).round().clamp(0.0,255.0) as u8;
    for y in 0..h{
        for x in 0..w{
            let dx=x as f32-cx;
            let dy=y as f32-cy;
            let nx=dx-dx.clamp(-half,half);
            let d=(nx*nx+dy*dy).sqrt();
            if d<=0.001 || d>=radius{continue;}
            let edge=d/radius;
            let shift=q*radius*0.30*edge.powi(3)*(radius-d).min(1.0);
            let i=(y as usize*w as usize+x as usize)*4;
            map[i+2]=encode(-nx/d*shift);
            map[i+1]=encode(-dy/d*shift);
        }
    }
    Some(map)
}

/// Generate a wholly synthetic scene. The source buffer is temporary and
/// only the finished refracted frame is retained by the diagnostic.
pub(super) fn scene(w:u32,h:u32,detail:f32)->Option<Vec<u8>>{
    let n=layout(w,h)?;
    let mut base=vec![255;n];
    for y in 0..h{
        for x in 0..w{
            let u=x as f32/w as f32;let v=y as f32/h as f32;
            let stripe=if (x/26+y/19)%2==0{18.0}else{0.0};
            let wave=((u*8.0+v*3.0).sin()+1.0)*0.5;
            let i=(y as usize*w as usize+x as usize)*4;
            base[i]=(60.0+110.0*u+stripe) as u8;
            base[i+1]=(40.0+100.0*wave+stripe) as u8;
            base[i+2]=(80.0+100.0*v+stripe) as u8;
        }
    }
    let mut dst=vec![0;n];
    render(&base,&mut dst,w,h,detail)?;
    Some(dst)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn displacement_map_neutral_outside_and_opposing_edges(){
        let flat=displacement_map(128,80,0.0).unwrap();
        assert!(flat.chunks_exact(4).all(|p|p==[0,128,128,255]));
        let map=displacement_map(128,80,1.0).unwrap();
        assert_eq!(&map[..4],&flat[..4]);
        let top=(17*128+64)*4;
        let bottom=(62*128+64)*4;
        assert!(map[top+1]>128);
        assert!(map[bottom+1]<128);
        assert!(displacement_map(128,80,f32::NAN).is_none());
        assert!(displacement_map(1601,80,1.0).is_none());
    }
    #[test]
    fn zero_detail_and_outside_are_unchanged(){
        let base=scene(128,80,0.0).unwrap();
        let glass=scene(128,80,1.0).unwrap();
        assert_eq!(&base[..4],&glass[..4]);
        assert_ne!(base,glass);
        assert_eq!(scene(128,80,0.0).unwrap(),base);
    }
    #[test]
    fn limits_and_invalid_input_are_rejected(){
        assert!(scene(1601,80,1.0).is_none());
        assert!(scene(128,401,1.0).is_none());
        assert!(scene(0,80,1.0).is_none());
        assert!(scene(128,80,f32::NAN).is_none());
        assert!(render(&[0;4],&mut[0;4],128,80,1.0).is_none());
    }
    #[test]
    fn sample_interpolates_and_clamps(){
        let src=[0,0,0,255,100,100,100,255,100,100,100,255,200,200,200,255];
        assert_eq!(sample(&src,2,2,0.5,0.5,0),100.0);
        assert_eq!(sample(&src,2,2,-2.0,9.0,0),100.0);
    }
}
