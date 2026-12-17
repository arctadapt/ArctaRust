//! Live minimize feedback using a synthetic shape, not a captured window.
//! Uses the existing MIT-attributed Genie geometry. Never reads window pixels,
//! installs hooks, modifies foreign window state, or retains source handles.
use super::*;
use super::genie::{Bounds,strip};

const DURATION_MS:u64=420;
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
#[derive(Clone,Copy)]
struct Transition{window:HWND,plan:Plan,began:u64}
thread_local!{
    static ACTIVE:Cell<Option<Transition>>=const{Cell::new(None)};
    static REGISTERED:Cell<bool>=const{Cell::new(false)};
}

pub(super) unsafe fn stop(){
    if let Some(t)=ACTIVE.replace(None){
        KillTimer(t.window,1);
        DestroyWindow(t.window);
    }
}

pub(super) unsafe fn start(plan:Plan){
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
    if SetLayeredWindowAttributes(window,KEY,205,LWA_COLORKEY|LWA_ALPHA)==0{
        DestroyWindow(window);return;
    }
    ACTIVE.set(Some(Transition{window,plan,began:now_ms()}));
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
                if now_ms().saturating_sub(t.began)>=DURATION_MS||!animate_ui()||!dock()||visual_profile()!=VisualProfile::Aesthetic{stop();}
                else{InvalidateRect(h,null(),0);}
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
                    let p=visual::dock_ease((elapsed as f32/DURATION_MS as f32).clamp(0.0,1.0));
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
        WM_CLOSE=>{stop();0}
        WM_DESTROY=>{KillTimer(h,1);if ACTIVE.get().is_some_and(|t|t.window==h){ACTIVE.set(None);}0}
        _=>DefWindowProcW(h,msg,w,l),
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    fn rect(left:i32,top:i32,right:i32,bottom:i32)->RECT{RECT{left,top,right,bottom}}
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
