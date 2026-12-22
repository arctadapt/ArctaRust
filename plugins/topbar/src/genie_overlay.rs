//! Restore uses a temporary compositor thumbnail host while the requested
//! source is still minimized. Only after the final thumbnail frame do we
//! invoke native restore. No window pixel readback, capture hooks, global
//! animation settings or changes to the source window's opacity/style.
//! Native and Dock minimize reuse the protected-content-aware thumbnail path
//! after Windows confirms minimization; unavailable thumbnails use synthetic feedback.
use super::*;
use super::genie::{Bounds,strip,GENIE_BANDS};
use windows_sys::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES,DWM_TNP_RECTDESTINATION,DWM_TNP_RECTSOURCE,
    DWM_TNP_VISIBLE,DWM_TNP_OPACITY,DWM_TNP_SOURCECLIENTAREAONLY,
    DwmIsCompositionEnabled,DwmQueryThumbnailSourceSize,DwmRegisterThumbnail,
    DwmUnregisterThumbnail,DwmUpdateThumbnailProperties,
};

const DURATION_MS:u64=super::compositor::GENIE_DURATION_MS;
// Minimum elapsed time after submitting the terminal frame, independent of timer cadence.
const FINAL_DWELL_MS:u64=32;
const BANDS:usize=GENIE_BANDS;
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
        super::compositor::genie_progress(t,self==Self::Restore)
    }
    fn content_opacity(self,elapsed:u64)->u8{
        if self==Self::Restore{return 255;}
        // Hold the window's visual mass while it deforms. Only fade as
        // the narrow end reaches the Dock, rather than vanishing early.
        let t=(elapsed as f32/DURATION_MS as f32).clamp(0.0,1.0);
        let q=((t-0.72)/0.28).clamp(0.0,1.0);
        (255.0*(1.0-q*q*(3.0-2.0*q))).round() as u8
    }
    fn opacity(self,elapsed:u64)->u8{
        if self==Self::Restore{return 255;}
        (self.content_opacity(elapsed) as f32*0.88).round() as u8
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
    if w.is_null()||IsWindow(w)==0||IsWindowVisible(w)==0||IsIconic(w)==0
        ||IsHungAppWindow(w)!=0||GetAncestor(w,GA_ROOT)!=w{return None;}
    // Do not attempt thumbnails when display affinity is protected or
    // cannot be queried; no alternative capture route.
    let mut affinity=0u32;
    if GetWindowDisplayAffinity(w,&mut affinity)==0||affinity!=0{return None;}
    let mut pid=0u32;
    if GetWindowThreadProcessId(w,&mut pid)==0||pid==0{return None;}
    Some(pid)
}
impl ThumbnailBands{
    unsafe fn try_new(host:HWND,source:HWND,plan:Plan,direction:Direction)->Option<Self>{
        let pid=source_allowed(source)?;
        let mut composed=0;
        if DwmIsCompositionEnabled(&mut composed)!=0||composed==0{return None;}
        let mut this=Self{source,pid,size:SIZE{cx:0,cy:0},ids:[0;BANDS]};
        for i in 0..BANDS{
            if DwmRegisterThumbnail(host,source,&mut this.ids[i])!=0{return None;}
            let mut size:SIZE=zeroed();
            if DwmQueryThumbnailSourceSize(this.ids[i],&mut size)!=0
                ||size.cx<=0||size.cx>4096||size.cy<BANDS as i32||size.cy>4096{return None;}
            if i>0&&(size.cx!=this.size.cx||size.cy!=this.size.cy){return None;}
            this.size=size;
        }
        // Minimized apps/drivers may expose no usable thumbnail. Refuse a
        // tiny/iconic image or a grossly incompatible size. A successful
        // DWM call still cannot guarantee the pixels are current.
        let w=plan.source.right-plan.source.left;
        let h=plan.source.bottom-plan.source.top;
        if (this.size.cx as f32) <w*0.5 || (this.size.cy as f32) <h*0.5
            || (this.size.cx as f32) >w*2.0 || (this.size.cy as f32) >h*2.0{return None;}
        this.update(plan,direction.progress(0),255).then_some(this)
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
// Two reusable region handles per frame, regardless of band count. The
// destination is a regular DWM window, clipped to just the animated shape.
unsafe fn clip_to_bands(host:HWND,plan:Plan,progress:f32)->bool{
    let region=CreateRectRgn(0,0,0,0);
    let scratch=CreateRectRgn(0,0,0,0);
    if region.is_null()||scratch.is_null(){
        if !region.is_null(){DeleteObject(region);}
        if !scratch.is_null(){DeleteObject(scratch);}
        return false;
    }
    let mut any=false;
    let mut ok=true;
    for i in 0..BANDS{
        let Some(r)=destination_band(plan,i,progress)else{ok=false;break;};
        if !valid(r){continue;}
        if SetRectRgn(scratch,r.left,r.top,r.right,r.bottom)==0
            ||CombineRgn(region,region,scratch,RGN_OR)==0 {ok=false;break;}
        any=true;
    }
    DeleteObject(scratch);
    if ok && any && SetWindowRgn(host,region,1)!=0{
        // Windows owns the installed region.
        true
    }else{DeleteObject(region);false}
}

#[derive(Clone,Copy)]
struct RestoreRequest{source:HWND,pid:u32,foreground:HWND}
impl RestoreRequest{
    unsafe fn valid(self)->bool{
        IsIconic(self.source)!=0 && IsWindowVisible(self.source)!=0
            && window_pid(self.source)==Some(self.pid) && GetForegroundWindow()==self.foreground
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum RestoreStep{Cancel,Draw,Hold,Finish}
fn restore_step(valid:bool,animate:bool,final_frame_age:Option<u64>)->RestoreStep{
    if !valid{RestoreStep::Cancel}
    else if !animate{RestoreStep::Finish}
    else if let Some(age)=final_frame_age{
        if age>=FINAL_DWELL_MS{RestoreStep::Finish}else{RestoreStep::Hold}
    }else{RestoreStep::Draw}
}
#[derive(Clone,Copy)]
struct MinimizeRequest{source:HWND,pid:u32}
impl MinimizeRequest{
    unsafe fn valid(self)->bool{
        !self.source.is_null()&&IsIconic(self.source)!=0&&IsWindowVisible(self.source)!=0
            &&window_pid(self.source)==Some(self.pid)&&GetAncestor(self.source,GA_ROOT)==self.source
    }
}
#[derive(Clone,Copy)]
struct Transition{window:HWND,plan:Plan,began:u64,direction:Direction,
    restore:Option<RestoreRequest>,minimize:Option<MinimizeRequest>,final_frame_at:Option<u64>}
thread_local!{
    static ACTIVE:Cell<Option<Transition>>=const{Cell::new(None)};
    static REGISTERED:Cell<bool>=const{Cell::new(false)};
    static THUMBNAILS:RefCell<Option<ThumbnailBands>>=const{RefCell::new(None)};
    static GPU_FEEDBACK:RefCell<Option<gpu_surface::GpuGenie>>=const{RefCell::new(None)};
}

pub(super) unsafe fn stop(){
    if let Some(t)=ACTIVE.replace(None){
        drop(THUMBNAILS.take());
        drop(GPU_FEEDBACK.take());
        KillTimer(t.window,1);
        DestroyWindow(t.window);
    }
}

// Both native notifications and explicit Dock clicks use this after
// confirmation. Never delay minimize, modify another window, or acquire
// its pixels outside the existing protected-content-aware DWM path.
pub(super) unsafe fn start_minimize(plan:Plan,source:HWND){
    let Some(pid)=window_pid(source)else{return;};
    let req=MinimizeRequest{source,pid};
    if !req.valid(){return;}
    if source_allowed(source)==Some(pid)
        &&start_impl(plan,Direction::Minimize,None,Some(req),Some(source)){return;}
    if req.valid(){let _=start_impl(plan,Direction::Minimize,None,Some(req),None);}
}
pub(super) fn restoring(source:HWND)->bool{
    ACTIVE.get().and_then(|t|t.restore).is_some_and(|r|r.source==source)
}
pub(super) unsafe fn start_restore(plan:Plan,source:HWND)->bool{
    let Some(pid)=source_allowed(source)else{return false;};
    start_impl(plan,Direction::Restore,Some(RestoreRequest{source,pid,foreground:GetForegroundWindow()}),None,None)
}
// A separate transparent composition host is only used for synthetic
// minimize feedback when the user already has an active GPU Dock.
unsafe fn start_gpu_feedback(plan:Plan,class:&[u16],instance:HINSTANCE,minimize:Option<MinimizeRequest>)->bool{
    if !gpu_surface::genie_available(){return false;}
    let r=plan.host;
    let window=CreateWindowExW(
        WS_EX_TRANSPARENT|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE|WS_EX_NOREDIRECTIONBITMAP,
        class.as_ptr(),null(),WS_POPUP|WS_DISABLED,
        r.left,r.top,r.right-r.left,r.bottom-r.top,
        null_mut(),null_mut(),instance,null());
    if window.is_null(){return false;}
    let Some(gpu)=gpu_surface::prepare_genie_feedback(window,plan.source,plan.slot)else{
        DestroyWindow(window);return false;
    };
    ACTIVE.set(Some(Transition{window,plan,began:now_ms(),direction:Direction::Minimize,
        restore:None,minimize,final_frame_at:None}));
    GPU_FEEDBACK.set(Some(gpu));
    if SetWindowPos(window,HWND_TOPMOST,r.left,r.top,r.right-r.left,r.bottom-r.top,
        SWP_NOACTIVATE|SWP_SHOWWINDOW)==0{stop();return false;}
    if ACTIVE.get().is_none_or(|a|a.window!=window){return false;}
    let committed=GPU_FEEDBACK.with_borrow(|g|g.as_ref().is_some_and(|g|g.commit()));
    if !committed{stop();return false;}
    let Some(mut active)=ACTIVE.get().filter(|a|a.window==window)else{return false;};
    active.began=now_ms();
    ACTIVE.set(Some(active));
    // The compositor animates autonomously. Poll only for cancellation,
    // device removal and completion, not for rendering every frame.
    if SetTimer(window,1,16,None)==0{stop();return false;}
    true
}
unsafe fn start_impl(plan:Plan,direction:Direction,restore:Option<RestoreRequest>,minimize:Option<MinimizeRequest>,minimized_source:Option<HWND>)->bool{
    stop();
    let class=wide("ArctaRustGenieProxy");
    let instance=GetModuleHandleW(null());
    if !REGISTERED.get(){
        let wc=WNDCLASSW{lpfnWndProc:Some(proc),hInstance:instance,lpszClassName:class.as_ptr(),..zeroed()};
        if RegisterClassW(&wc)==0{return false;}
        REGISTERED.set(true);
    }
    let thumbnail_source=restore.map(|r|r.source).or(minimized_source);
    if thumbnail_source.is_none() && start_gpu_feedback(plan,&class,instance,minimize){return true;}
    let r=plan.host;
    // DWM draws the restore thumbnails into a regular top-level host.
    // Its region excludes the surrounding desktop and it cannot take focus.
    let ex=WS_EX_TRANSPARENT|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE
        |if thumbnail_source.is_some(){0}else{WS_EX_LAYERED};
    let window=CreateWindowExW(ex,
        class.as_ptr(),null(),WS_POPUP|WS_DISABLED,r.left,r.top,r.right-r.left,r.bottom-r.top,
        null_mut(),null_mut(),instance,null());
    if window.is_null(){return false;}
    if let Some(source)=thumbnail_source{
        if restore.is_some_and(|req|!req.valid()) || !clip_to_bands(window,plan,direction.progress(0)){
            DestroyWindow(window);return false;
        }
        let Some(bands)=ThumbnailBands::try_new(window,source,plan,direction)else{
            DestroyWindow(window);return false;
        };
        THUMBNAILS.set(Some(bands));
    }else if SetLayeredWindowAttributes(window,KEY,direction.opacity(0),LWA_COLORKEY|LWA_ALPHA)==0{
        DestroyWindow(window);return false;
    }
    ACTIVE.set(Some(Transition{window,plan,began:now_ms(),direction,restore,minimize,final_frame_at:None}));
    InvalidateRect(window,null(),0);
    UpdateWindow(window);
    if SetWindowPos(window,HWND_TOPMOST,r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_NOACTIVATE|SWP_SHOWWINDOW)==0{
        stop();return false;
    }
    // Preparation and visibility can take time. Start the elapsed clock
    // only once our host has been shown, not during window setup.
    let Some(mut active)=ACTIVE.get().filter(|a|a.window==window)else{return false;};
    active.began=now_ms();
    ACTIVE.set(Some(active));
    if SetTimer(window,1,16,None)==0{stop();return false;}
    true
}

// Keep the completed thumbnail present until the native restore call returns.
// Take ownership of the timer/handles before calling into the shell, which
// can itself dispatch foreground notifications.
unsafe fn finish_restore(t:Transition,keep_final_frame:bool){
    let Some(req)=t.restore else{stop();return;};
    if !req.valid(){stop();return;}
    if !keep_final_frame{
        stop();
        if req.valid(){super::bring_native(req.source);}
        return;
    }
    if ACTIVE.get().is_none_or(|a|a.window!=t.window){return;}
    ACTIVE.set(None);
    KillTimer(t.window,1);
    let bands=THUMBNAILS.take();
    if req.valid(){super::bring_native(req.source);}
    drop(bands);
    if IsWindow(t.window)!=0{DestroyWindow(t.window);}
}

unsafe fn restore_tick(t:Transition,elapsed:u64){
    let req=t.restore.expect("restore transition");
    let allowed=animate_ui()&&dock()&&visual_profile()==VisualProfile::Aesthetic;
    let age=t.final_frame_at.map(|at|now_ms().saturating_sub(at));
    match restore_step(req.valid(),allowed,age){
        RestoreStep::Cancel=>stop(),
        RestoreStep::Hold=>{},
        RestoreStep::Finish=>finish_restore(t,t.final_frame_at.is_some()),
        RestoreStep::Draw=>{
            let progress=t.direction.progress(elapsed);
            let ok=if let Some(bands)=THUMBNAILS.take(){
                let ok=clip_to_bands(t.window,t.plan,progress)&&bands.update(t.plan,progress,255);
                if ok&&ACTIVE.get().is_some_and(|a|a.window==t.window){
                    THUMBNAILS.set(Some(bands));
                    true
                }else{false}
            }else{false};
            if !ok{
                if ACTIVE.get().is_some_and(|a|a.window==t.window){finish_restore(t,false);}
            }else if elapsed>=DURATION_MS{
                // Keep the full-size thumbnail for a minimum elapsed
                // interval, even if the next timer arrives early.
                let mut final_state=t;
                final_state.final_frame_at=Some(now_ms());
                ACTIVE.set(Some(final_state));
            }
        }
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
                if t.restore.is_some(){restore_tick(t,elapsed);}
                else if elapsed>=DURATION_MS||!animate_ui()||!dock()||visual_profile()!=VisualProfile::Aesthetic
                    ||t.minimize.is_some_and(|request|!request.valid()){stop();}
                else if THUMBNAILS.with_borrow(|b|b.is_some()){
                    // No alternative content acquisition if DWM or the source becomes invalid.
                    let progress=t.direction.progress(elapsed);
                    let ok=if let Some(bands)=THUMBNAILS.take(){
                        let ok=clip_to_bands(h,t.plan,progress)&&bands.update(t.plan,progress,t.direction.content_opacity(elapsed));
                        if ok&&ACTIVE.get().is_some_and(|a|a.window==h){
                            THUMBNAILS.set(Some(bands));true
                        }else{false}
                    }else{false};
                    if !ok&&ACTIVE.get().is_some_and(|a|a.window==h){stop();}
                }
                else if GPU_FEEDBACK.with_borrow(|g|g.is_some()){
                    if !GPU_FEEDBACK.with_borrow(|g|g.as_ref().is_some_and(|g|g.healthy())){stop();}
                }
                else if SetLayeredWindowAttributes(h,KEY,t.direction.opacity(elapsed),LWA_COLORKEY|LWA_ALPHA)==0{stop();}
                else{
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
            if !dc.is_null() && !GPU_FEEDBACK.with_borrow(|g|g.is_some()){
                let transition=ACTIVE.get().filter(|t|t.window==h);
                let has_thumbnail=THUMBNAILS.with_borrow(|b|b.is_some())
                    || transition.is_some_and(|t|t.restore.is_some());
                solid(dc,rc,if has_thumbnail{rgb(28,32,38)}else{KEY});
                if let Some(t)=transition.filter(|_|!has_thumbnail){
                    let elapsed=now_ms().saturating_sub(t.began);
                    let p=t.direction.progress(elapsed);
                    for i in 0..BANDS{
                        if let Some(b)=strip(t.plan.source,t.plan.slot,i,BANDS,p){
                            let r=RECT{left:(b.left.floor() as i32).clamp(0,rc.right),
                                top:(b.top.round() as i32).clamp(0,rc.bottom),
                                right:(b.right.ceil() as i32).clamp(0,rc.right),
                                bottom:(b.bottom.round() as i32).clamp(0,rc.bottom)};
                            // Synthetic window silhouette only; use the
                            // same header, body and footer palette as GPU feedback.
                            let color=if i<3{rgb(84,116,148)}else if i>=BANDS-2{rgb(184,196,208)}else{rgb(218,225,232)};
                            solid(dc,r,color);
                        }
                    }
                }
            }
            EndPaint(h,&ps);
            0
        }
        WM_CLOSE=>{if ACTIVE.get().is_some_and(|t|t.window==h){stop();}else{DestroyWindow(h);}0}
        WM_DESTROY=>{KillTimer(h,1);if ACTIVE.get().is_some_and(|t|t.window==h){ACTIVE.set(None);drop(THUMBNAILS.take());drop(GPU_FEEDBACK.take());}0}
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
    fn thumbnail_initial_bands_match_direction(){
        let p=plan(rect(10,20,810,620),rect(400,900,450,950),1000,1000).unwrap();
        for direction in [Direction::Minimize,Direction::Restore]{
            let start=direction.progress(0);
            let first=destination_band(p,0,start).unwrap();
            let last=destination_band(p,BANDS-1,start).unwrap();
            let expected=if direction==Direction::Minimize{p.source}else{p.slot};
            assert_eq!(first.left,expected.left as i32);
            assert_eq!(first.top,expected.top as i32);
            assert_eq!(last.right,expected.right as i32);
            assert_eq!(last.bottom,expected.bottom as i32);
        }
    }
    #[test]
    fn directions_are_complementary_and_restore_stays_opaque(){
        assert_eq!(Direction::Minimize.progress(0),0.0);
        assert_eq!(Direction::Restore.progress(0),1.0);
        assert_eq!(Direction::Minimize.progress(DURATION_MS),1.0);
        assert_eq!(Direction::Restore.progress(DURATION_MS),0.0);
        assert_eq!(Direction::Minimize.opacity(DURATION_MS),0);
        assert_eq!(Direction::Minimize.opacity(0),Direction::Minimize.opacity(DURATION_MS/2));
        assert_eq!(Direction::Minimize.content_opacity(DURATION_MS/2),255);
        assert!(Direction::Minimize.content_opacity(DURATION_MS*9/10)<255);
        assert_eq!(Direction::Minimize.content_opacity(DURATION_MS),0);
        assert_eq!(Direction::Minimize.opacity(DURATION_MS+10),0);
        for t in [0,DURATION_MS/2,DURATION_MS,DURATION_MS+10]{
            assert_eq!(Direction::Restore.opacity(t),255);
        }
        for t in 0..=DURATION_MS{
            assert!((Direction::Minimize.progress(t)+Direction::Restore.progress(t)-1.0).abs()<0.00001);
        }
    }
    #[test]
    fn restore_handoff_waits_for_final_frame_and_respects_cancellation(){
        assert_eq!(restore_step(true,true,None),RestoreStep::Draw);
        assert_eq!(restore_step(true,true,Some(0)),RestoreStep::Hold);
        assert_eq!(restore_step(true,true,Some(FINAL_DWELL_MS-1)),RestoreStep::Hold);
        assert_eq!(restore_step(true,true,Some(FINAL_DWELL_MS)),RestoreStep::Finish);
        assert_eq!(restore_step(true,false,None),RestoreStep::Finish);
        assert_eq!(restore_step(true,false,Some(0)),RestoreStep::Finish);
        assert_eq!(restore_step(false,true,None),RestoreStep::Cancel);
        assert_eq!(restore_step(false,false,Some(FINAL_DWELL_MS)),RestoreStep::Cancel);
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
