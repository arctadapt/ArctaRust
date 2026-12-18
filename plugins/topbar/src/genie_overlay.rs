//! Native transitions remain authoritative. The temporary layered proxy
//! may request compositor-managed thumbnail bands for a visible restored
//! window; no window pixel readback, persistence or capture hooks. Minimize
//! continues using synthetic feedback because minimized DWM sources can vanish.
use super::*;
use super::genie::{Bounds,strip};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES,DWM_TNP_RECTDESTINATION,DWM_TNP_RECTSOURCE,
    DWM_TNP_VISIBLE,DWM_TNP_OPACITY,DWM_TNP_SOURCECLIENTAREAONLY,
    DwmIsCompositionEnabled,DwmQueryThumbnailSourceSize,DwmRegisterThumbnail,
    DwmUnregisterThumbnail,DwmUpdateThumbnailProperties,
};

const DURATION_MS:u64=480;
const BANDS:usize=24;
const KEY:u32=0x00ff00ff;

#[derive(Clone,Copy)]
pub(super) struct Plan{
    host:RECT,
    source:Bounds,
    slot:Bounds,
}
fn valid(r:RECT)->bool{r.right>r.left&&r.bottom>r.top}
pub(super) fn plan(source:RECT,slot:RECT,width:i32,height:i32)->Option<Plan>{
    if width<=0||height<=0||width>4096||height>4096||!valid(source)||!valid(slot){return None;}
    // Only animate a target that is wholly on the primary display. A
    // maximized source can include invisible borders outside the display.
    if slot.left<0||slot.top<0||slot.right>width||slot.bottom>height{return None;}
    let source=RECT{left:source.left.clamp(0,width),top:source.top.clamp(0,height),
        right:source.right.clamp(0,width),bottom:source.bottom.clamp(0,height)};
    if !valid(source)||source.right-source.left<16||source.bottom-source.top<16{return None;}
    let host=RECT{left:source.left.min(slot.left),top:source.top.min(slot.top),
        right:source.right.max(slot.right),bottom:source.bottom.max(slot.bottom)};
    let local=|r:RECT|Bounds{left:(r.left-host.left) as f32,top:(r.top-host.top) as f32,
        right:(r.right-host.left) as f32,bottom:(r.bottom-host.top) as f32};
    Some(Plan{host,source:local(source),slot:local(slot)})
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Direction{Minimize,Restore}
impl Direction{
    fn progress(self,elapsed:u64)->f32{
        let t=(elapsed as f32/DURATION_MS as f32).clamp(0.0,1.0);
        // A small initial velocity, then a gentler deceleration into the slot.
        let eased=0.35*visual::dock_ease(t)+0.65*super::ease(t);
        match self{Self::Minimize=>eased,Self::Restore=>1.0-eased}
    }
    // Native restored content stays visible. Fade the reverse proxy faster
    // so it does not obscure the foreground app at the end.
    fn opacity(self,elapsed:u64)->u8{
        let t=(elapsed as f32/DURATION_MS as f32).clamp(0.0,1.0);
        let base=match self{Self::Minimize=>205.0,Self::Restore=>145.0};
        (base*(1.0-t*t)).round() as u8
    }
}
// All thumbnail handles are registered to our own top-level host. Their
// source rectangles partition the original content, without pixel copies.
struct ThumbnailBands{
    source:HWND,
    pid:u32,
    size:SIZE,
    ids:[isize;BANDS],
}
impl Drop for ThumbnailBands{
    fn drop(&mut self){
        for id in self.ids.iter_mut().filter(|id|**id!=0){
            unsafe{DwmUnregisterThumbnail(*id);}
            *id=0;
        }
    }
}
fn source_band(width:i32,height:i32,index:usize)->Option<RECT>{
    if width<=0||height<BANDS as i32||index>=BANDS{return None;}
    let y=|n:usize| (height as i64*n as i64/BANDS as i64) as i32;
    Some(RECT{left:0,top:y(index),right:width,bottom:y(index+1)})
}
fn destination_band(p:Plan,index:usize,progress:f32)->Option<RECT>{
    let b=strip(p.source,p.slot,index,BANDS,progress)?;
    let w=p.host.right-p.host.left;
    let h=p.host.bottom-p.host.top;
    Some(RECT{left:(b.left.floor() as i32).clamp(0,w),
        top:(b.top.round() as i32).clamp(0,h),
        right:(b.right.ceil() as i32).clamp(0,w),
        bottom:(b.bottom.round() as i32).clamp(0,h)})
}
unsafe fn source_allowed(w:HWND)->Option<u32>{
    if w.is_null()||IsWindow(w)==0||IsWindowVisible(w)==0||IsIconic(w)!=0||GetForegroundWindow()!=w{return None;}
    // Do not attempt thumbnails when display affinity is protected or
    // cannot be queried; no alternative capture route.
    let mut affinity=0u32;
    if GetWindowDisplayAffinity(w,&mut affinity)==0||affinity!=0{return None;}
    let mut pid=0u32;
    if GetWindowThreadProcessId(w,&mut pid)==0||pid==0{return None;}
    Some(pid)
}
impl ThumbnailBands{
    unsafe fn try_new(host:HWND,source:HWND,plan:Plan)->Option<Self>{
        let pid=source_allowed(source)?;
        let mut composed=0;
        if DwmIsCompositionEnabled(&mut composed)!=0||composed==0{return None;}
        // Refuse clipped/offscreen sources so texture bands are not mapped
        // to a different visible rectangle.
        let mut src:RECT=zeroed();
        if GetWindowRect(source,&mut src)==0
            ||src.left<0||src.top<0||src.right>GetSystemMetrics(SM_CXSCREEN)
            ||src.bottom>GetSystemMetrics(SM_CYSCREEN){return None;}
        let mut this=Self{source,pid,size:SIZE{cx:0,cy:0},ids:[0;BANDS]};
        for i in 0..BANDS{
            if DwmRegisterThumbnail(host,source,&mut this.ids[i])!=0{return None;}
            let mut size:SIZE=zeroed();
            if DwmQueryThumbnailSourceSize(this.ids[i],&mut size)!=0
                ||size.cx<=0||size.cx>4096||size.cy<BANDS as i32||size.cy>4096{return None;}
            if i>0&&(size.cx!=this.size.cx||size.cy!=this.size.cy){return None;}
            this.size=size;
        }
        this.update(plan,1.0,145).then_some(this)
    }
    unsafe fn update(&self,plan:Plan,progress:f32,opacity:u8)->bool{
        if source_allowed(self.source)!=Some(self.pid){return false;}
        for (i,&id) in self.ids.iter().enumerate(){
            let Some(src)=source_band(self.size.cx,self.size.cy,i)else{return false;};
            let Some(dest)=destination_band(plan,i,progress)else{return false;};
            let visible=valid(dest);
            // DWM may reject zero-height bands. Keep a valid destination
            // while marking that band invisible.
            let dest=if visible{dest}else{RECT{left:0,top:0,right:1,bottom:1}};
            let props=DWM_THUMBNAIL_PROPERTIES{
                dwFlags:DWM_TNP_RECTDESTINATION|DWM_TNP_RECTSOURCE|DWM_TNP_VISIBLE|
                    DWM_TNP_OPACITY|DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination:dest,rcSource:src,opacity,fVisible:visible as i32,fSourceClientAreaOnly:0,
            };
            if DwmUpdateThumbnailProperties(id,&props)!=0{return false;}
        }
        true
    }
}
#[derive(Clone,Copy)]
struct Transition{window:HWND,plan:Plan,began:u64,direction:Direction}
thread_local!{
    static ACTIVE:Cell<Option<Transition>>=const{Cell::new(None)};
    static REGISTERED:Cell<bool>=const{Cell::new(false)};
    static THUMBNAILS:RefCell<Option<ThumbnailBands>>=const{RefCell::new(None)};
}

pub(super) unsafe fn stop(){
    if let Some(t)=ACTIVE.replace(None){
        drop(THUMBNAILS.take());
        KillTimer(t.window,1);
        DestroyWindow(t.window);
    }
}

pub(super) unsafe fn start(plan:Plan,direction:Direction){
    start_impl(plan,direction,None);
}
pub(super) unsafe fn start_restore(plan:Plan,source:HWND){
    start_impl(plan,Direction::Restore,Some(source));
}
unsafe fn start_impl(plan:Plan,direction:Direction,source:Option<HWND>){
    stop();
    let class=wide("ArctaRustGenieProxy");
    let instance=GetModuleHandleW(null());
    if !REGISTERED.get(){
        let wc=WNDCLASSW{lpfnWndProc:Some(proc),hInstance:instance,lpszClassName:class.as_ptr(),..zeroed()};
        if RegisterClassW(&wc)==0{return;}
        REGISTERED.set(true);
    }
    let r=plan.host;
    let window=CreateWindowExW(WS_EX_LAYERED|WS_EX_TRANSPARENT|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,
        class.as_ptr(),null(),WS_POPUP,r.left,r.top,r.right-r.left,r.bottom-r.top,
        null_mut(),null_mut(),instance,null());
    if window.is_null(){return;}
    if SetLayeredWindowAttributes(window,KEY,direction.opacity(0),LWA_COLORKEY|LWA_ALPHA)==0{
        DestroyWindow(window);return;
    }
    // Thumbnail registration can fail on a layered window or on particular
    // compositor/driver combinations. Always retain the synthetic backing.
    if let Some(source)=source{
        THUMBNAILS.set(ThumbnailBands::try_new(window,source,plan));
    }
    ACTIVE.set(Some(Transition{window,plan,began:now_ms(),direction}));
    if SetTimer(window,1,16,None)==0{stop();return;}
    InvalidateRect(window,null(),0);
    UpdateWindow(window);
    if SetWindowPos(window,HWND_TOPMOST,r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_NOACTIVATE|SWP_SHOWWINDOW)==0{
        stop();
    }
}
unsafe fn solid(dc:HDC,r:RECT,color:u32){
    if !valid(r){return;}
    let brush=CreateSolidBrush(color);
    if !brush.is_null(){FillRect(dc,&r,brush);DeleteObject(brush);}
}
unsafe extern "system" fn proc(h:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
    match msg{
        WM_NCHITTEST=>HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE=>MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND=>1,
        WM_TIMER if w==1=>{
            if let Some(t)=ACTIVE.get().filter(|t|t.window==h){
                let elapsed=now_ms().saturating_sub(t.began);
                if elapsed>=DURATION_MS||!animate_ui()||!dock()||visual_profile()!=VisualProfile::Aesthetic{stop();}
                else if SetLayeredWindowAttributes(h,KEY,t.direction.opacity(elapsed),LWA_COLORKEY|LWA_ALPHA)==0{stop();}
                else{
                    if let Some(bands)=THUMBNAILS.take(){
                        if bands.update(t.plan,t.direction.progress(elapsed),t.direction.opacity(elapsed))
                            && ACTIVE.get().is_some_and(|a|a.window==h){
                            THUMBNAILS.set(Some(bands));
                        }
                    }
                    InvalidateRect(h,null(),0);
                }
            }
            0
        }
        WM_PAINT=>{
            let mut ps:PAINTSTRUCT=zeroed();
            let dc=BeginPaint(h,&mut ps);
            let mut rc:RECT=zeroed();
            GetClientRect(h,&mut rc);
            if !dc.is_null(){
                solid(dc,rc,KEY);
                if let Some(t)=ACTIVE.get().filter(|t|t.window==h){
                    let elapsed=now_ms().saturating_sub(t.began);
                    let p=t.direction.progress(elapsed);
                    for i in 0..BANDS{
                        if let Some(b)=strip(t.plan.source,t.plan.slot,i,BANDS,p){
                            let r=RECT{left:(b.left.floor() as i32).clamp(0,rc.right),
                                top:(b.top.round() as i32).clamp(0,rc.bottom),
                                right:(b.right.ceil() as i32).clamp(0,rc.right),
                                bottom:(b.bottom.round() as i32).clamp(0,rc.bottom)};
                            let color=mix(rgb(65,83,108),rgb(176,194,216),i as f32/(BANDS-1) as f32);
                            solid(dc,r,color);
                        }
                    }
                }
            }
            EndPaint(h,&ps);
            0
        }
        WM_CLOSE=>{if ACTIVE.get().is_some_and(|t|t.window==h){stop();}else{DestroyWindow(h);}0}
        WM_DESTROY=>{KillTimer(h,1);if ACTIVE.get().is_some_and(|t|t.window==h){ACTIVE.set(None);drop(THUMBNAILS.take());}0}
        _=>DefWindowProcW(h,msg,w,l),
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    fn rect(left:i32,top:i32,right:i32,bottom:i32)->RECT{RECT{left,top,right,bottom}}
    #[test]
    fn thumbnail_sources_partition_without_gaps(){
        let mut bottom=0;
        for i in 0..BANDS{
            let r=source_band(721,503,i).unwrap();
            assert_eq!(r.top,bottom);
            assert_eq!(r.left,0);
            assert_eq!(r.right,721);
            assert!(valid(r));
            bottom=r.bottom;
        }
        assert_eq!(bottom,503);
        assert!(source_band(720,23,0).is_none());
        assert!(source_band(720,500,BANDS).is_none());
    }
    #[test]
    fn directions_are_complementary_and_fade_to_zero(){
        assert_eq!(Direction::Minimize.progress(0),0.0);
        assert_eq!(Direction::Restore.progress(0),1.0);
        assert_eq!(Direction::Minimize.progress(DURATION_MS),1.0);
        assert_eq!(Direction::Restore.progress(DURATION_MS),0.0);
        for d in [Direction::Minimize,Direction::Restore]{
            assert_eq!(d.opacity(DURATION_MS),0);
            assert!(d.opacity(0)>d.opacity(DURATION_MS/2));
            assert_eq!(d.opacity(DURATION_MS+10),0);
        }
        for t in 0..=DURATION_MS{
            assert!((Direction::Minimize.progress(t)+Direction::Restore.progress(t)-1.0).abs()<0.00001);
        }
    }
    #[test]
    fn plan_is_bounded_and_local(){
        let p=plan(rect(-8,-8,1608,908),rect(760,940,810,995),1600,1000).unwrap();
        assert_eq!(p.host.left,0);
        assert_eq!(p.host.right,1600);
        assert_eq!(p.source.top,0.0);
        assert_eq!(p.slot.bottom,995.0);
        for step in 0..=100{
            for i in 0..BANDS{
                let b=strip(p.source,p.slot,i,BANDS,step as f32/100.0).unwrap();
                assert!(b.left>=0.0&&b.right<=1600.0&&b.top>=0.0&&b.bottom<=995.0);
            }
        }
    }
    #[test]
    fn refuses_offscreen_target_and_invalid_source(){
        assert!(plan(rect(0,0,100,100),rect(0,900,50,1050),1000,1000).is_none());
        assert!(plan(rect(-300,-300,-100,-100),rect(0,900,50,950),1000,1000).is_none());
        assert!(plan(rect(0,0,100,100),rect(0,900,50,950),5000,1000).is_none());
    }
}
