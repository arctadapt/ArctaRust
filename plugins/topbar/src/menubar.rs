//! Primary-monitor menu strip, enabled only in floating Dock mode.
//! Runs on the existing topbar UI thread and uses its event/status refresh.
//! This is a first-stage shell surface, not an application menu interceptor.
use super::*;

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static HOVER: Cell<Option<Action>> = const { Cell::new(None) };
    static MODEL: RefCell<Option<Model>> = const { RefCell::new(None) };
    static STRIP_FONT: Cell<(HFONT,u64)> = const {Cell::new((null_mut(),0))};
    static APP_NAME: RefCell<(HWND,u64,String)> = const { RefCell::new((null_mut(),0,String::new())) };
}

#[derive(Clone, PartialEq, Eq)]
struct Model {
    app: String,
    status: String,
    time: String,
    media: Option<(String, bool)>,
    palette: [u32; 4],
    profile: VisualProfile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action { Apps, Search, Settings, Mission, Controls, Calendar }

#[derive(Clone, Copy)]
struct Zones {
    apps: (i32, i32),
    search: (i32, i32),
    settings: (i32, i32),
    mission: (i32, i32),
    app: (i32, i32),
    controls: (i32, i32),
    calendar: (i32, i32),
}

fn zones(width: i32, unit: i32) -> Zones {
    // Shrink evenly at small resolutions, never overlap hit targets.
    let u = unit.max(1).min((width / 10).max(1));
    let right = width.max(0);
    let calendar = ((right - 3 * u).max(0), right);
    let controls = ((calendar.0 - 3 * u).max(0), calendar.0);
    let apps = (0, u.min(controls.0));
    let search = (apps.1, (apps.1 + u).min(controls.0));
    let settings = (search.1, (search.1 + u).min(controls.0));
    let mission = (settings.1, (settings.1 + u).min(controls.0));
    Zones { apps, search, settings, mission, app: (mission.1, controls.0), controls, calendar }
}

impl Zones {
    fn bounds(self, action:Action)->(i32,i32){
        match action{Action::Apps=>self.apps,Action::Search=>self.search,
            Action::Settings=>self.settings,Action::Mission=>self.mission,
            Action::Controls=>self.controls,Action::Calendar=>self.calendar}
    }
    fn hit(self, x: i32) -> Option<Action> {
        [(self.apps, Action::Apps), (self.search, Action::Search),
         (self.settings, Action::Settings), (self.mission, Action::Mission), (self.controls, Action::Controls),
         (self.calendar, Action::Calendar)]
            .into_iter().find(|((a, b), _)| x >= *a && x < *b).map(|(_, action)| action)
    }
}

unsafe fn snapshot() -> Model {
    let fg = app_window();
    let now=now_ms();
    // Avoid opening the foreground process on each status repaint. Refresh
    // periodically to cover HWND reuse and retry failed process queries.
    let app=APP_NAME.with_borrow_mut(|cached| {
        if cached.0!=fg || cached.2.is_empty() || now.saturating_sub(cached.1)>=2000 {
            let exe=if fg.is_null(){String::new()}else{exe_of(fg)};
            let name=std::path::Path::new(&exe).file_stem()
                .map(|s|s.to_string_lossy().into_owned()).filter(|s|!s.is_empty())
                .unwrap_or_else(||"Desktop".into());
            *cached=(fg,now,name);
        }
        cached.2.clone()
    });
    let (level, muted) = VOL.get();
    let wifi = WIFI.get();
    let (battery, _) = BAT.get();
    let mut parts = Vec::with_capacity(3);
    if wifi >= 0 { parts.push(format!("Wi-Fi {wifi}%")); }
    if muted { parts.push("Muted".into()); }
    else if level >= 0 { parts.push(format!("Vol {level}%")); }
    if battery >= 0 { parts.push(format!("Bat {battery}%")); }
    let (time, date) = clock_texts();
    let media = quick::MEDIA.lock().ok().and_then(|m| m.as_ref().filter(|m| !m.title.is_empty()).map(|m| (m.title.clone(), m.playing)));
    let p = pal();
    Model { app, status: if parts.is_empty() { "Controls".into() } else { parts.join("  ·  ") },
        time: format!("{date}  {time}"), media, palette: [p.bg, p.text, p.line,p.accent],profile:visual_profile() }
}

/// Only hide duplicate Dock controls once the replacement window exists.
pub(super) fn active() -> bool { !WINDOW.get().is_null() }

/// Returns the reserved height only if the upper window actually exists.
pub(super) unsafe fn sync(bar: HWND, width: i32, height: i32) -> i32 {
    if !dock() || width < sc(720) || height < sc(120) {
        release();
        return 0;
    }
    let mut w = WINDOW.get();
    let h = sc(28).max(1);
    if w.is_null() {
        let class = wide("ArctaRustMenuBar");
        let hi = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..zeroed() });
        w = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class.as_ptr(), null(), WS_POPUP, 0, 0, width, h,
            null_mut(), null_mut(), hi, null());
        if w.is_null() { return 0; }
        WINDOW.set(w);
    }
    SetWindowPos(w, null_mut(), 0, 0, width, h, SWP_NOACTIVATE | SWP_NOZORDER);
    visibility(FULLSCREEN.load(Relaxed) || fullscreen_now(bar));
    refresh();
    InvalidateRect(w, null(), 0); // geometry / DPI / theme changes
    h
}

fn overlaps_header(app:RECT,header:RECT)->bool{
    app.right>app.left && app.bottom>app.top
        && header.right>header.left && header.bottom>header.top
        && app.left<header.right && app.right>header.left
        && app.top<header.bottom.saturating_sub(1) && app.bottom>header.top
}

// Custom-frame applications may fill the screen without reporting
// IsZoomed. Yield the header when a maximized or screen-width app
// overlaps it, but keep it for ordinary smaller floating windows.
fn header_obstructs(app:RECT,header:RECT,zoomed:bool)->bool{
    overlaps_header(app,header) && (zoomed ||
        (app.left<=header.left.saturating_add(2) &&
         app.right>=header.right.saturating_sub(2)))
}

unsafe fn foreground_overlaps_header(header:HWND)->bool{
    let app=GetForegroundWindow();
    if app.is_null()||IsWindowVisible(app)==0||IsIconic(app)!=0
        ||window_pid(app)==Some(std::process::id()){return false;}
    let monitor=MonitorFromWindow(header,MONITOR_DEFAULTTONULL);
    if monitor.is_null()||MonitorFromWindow(app,MONITOR_DEFAULTTONULL)!=monitor{return false;}
    let mut cls=[0u16;64];
    let n=GetClassNameW(app,cls.as_mut_ptr(),64).max(0) as usize;
    if matches!(String::from_utf16_lossy(&cls[..n]).as_str(),
        "Progman"|"WorkerW"|"Shell_TrayWnd"|"Shell_SecondaryTrayWnd"|"RustExplorer"){return false;}
    let mut strip:RECT=zeroed();
    if GetWindowRect(header,&mut strip)==0{return false;}
    header_obstructs(frame(app),strip,IsZoomed(app)!=0)
}

pub(super) unsafe fn visibility(fullscreen: bool) {
    let w = WINDOW.get();
    if w.is_null() { return; }
    let visible = IsWindowVisible(w) != 0;
    let hide=fullscreen||foreground_overlaps_header(w);
    if hide && visible {
        HOVER.set(None);
        ShowWindow(w, SW_HIDE);
    } else if !hide && !visible {
        ShowWindow(w, SW_SHOWNOACTIVATE);
        refresh();
    }
}

pub(super) unsafe fn refresh() {
    let w = WINDOW.get();
    if w.is_null() || IsWindowVisible(w) == 0 { return; }
    let new = snapshot();
    let changed = MODEL.with_borrow_mut(|model| {
        if model.as_ref() == Some(&new) { false } else { *model = Some(new); true }
    });
    if changed { InvalidateRect(w, null(), 0); }
}

pub(super) unsafe fn release() {
    HOVER.set(None);
    let w = WINDOW.replace(null_mut());
    if !w.is_null() { DestroyWindow(w); }
    MODEL.with_borrow_mut(|model| *model = None);
    APP_NAME.set((null_mut(),0,String::new()));
    let (font,_)=STRIP_FONT.replace((null_mut(),0));
    if !font.is_null(){DeleteObject(font);}
}

fn island_bounds(z: Zones, unit: i32) -> Option<(i32, i32)> {
    let u = unit.max(1);
    if z.app.1 - z.app.0 < 4 * u { return None; }
    // Prefer the screen center but reserve a full unit for the app label.
    let w = 3 * u;
    let low=z.app.0+u;
    let high=z.app.1-w;
    let left=(z.calendar.1/2-w/2).clamp(low,high);
    Some((left,left+w))
}

unsafe fn paint_strip(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let model = MODEL.with_borrow(|model| model.clone()).unwrap_or_else(|| snapshot());
    let [bg,fg,line,accent]=model.palette;
    let detail=model.profile.glass_detail();
    let material=winrust_common::visual_material::glass_body(bg,accent,0.35,detail);
    fill(dc,rc,material,0);
    if detail>0.0 && rc.bottom>=3 {
        let top=winrust_common::visual_material::glass_body(bg,accent,0.0,detail);
        fill(dc,RECT{bottom:1,..rc},top,0);
    }
    fill(dc, RECT { top: rc.bottom - 1, ..rc }, line, 0);
    let key=key_of((ui_face(),sc(12)));
    let (mut font,previous)=STRIP_FONT.get();
    if font.is_null() || key!=previous {
        let face=wide(ui_face());
        let next=CreateFontW(-sc(12).max(1),0,0,0,500,0,0,0,1,0,0,5,0,face.as_ptr());
        if !next.is_null(){
            if !font.is_null(){DeleteObject(font);}
            font=next;
            STRIP_FONT.set((font,key));
        }
    }
    let old=if font.is_null(){null_mut()}else{SelectObject(dc,font)};
    SetBkMode(dc, TRANSPARENT as i32);
    let z = zones(rc.right, sc(68));
    if let Some(action)=HOVER.get(){
        let (left,right)=z.bounds(action);
        if right-left>sc(8) && rc.bottom>sc(6){
            let hover= mix(material,fg,if model.profile==VisualProfile::Performance{0.08}else{0.10});
            fill(dc,RECT{left:left+sc(3),right:right-sc(3),top:sc(2),bottom:rc.bottom-sc(2)},hover,sc(10));
        }
    }
    let label = |s: &str, bounds: (i32, i32), flags: u32| {
        if bounds.1 - bounds.0 > 2 * sc(4) {
            text(dc, s, RECT { left: bounds.0 + sc(4), right: bounds.1 - sc(4), top: 0, bottom: rc.bottom - 1 }, fg, flags);
        }
    };
    label("Apps", z.apps, DT_CENTER);
    label("Search", z.search, DT_CENTER);
    label("Settings", z.settings, DT_CENTER);
    label("Windows", z.mission, DT_CENTER);
    let island = model.media.as_ref().and_then(|_| island_bounds(z, sc(68)));
    label(&model.app, (z.app.0, island.map_or(z.app.1, |i| i.0)), DT_LEFT);
    if let (Some((left, right)), Some((title, playing))) = (island, model.media.as_ref()) {
        let capsule = RECT { left, top: sc(3), right, bottom: rc.bottom - sc(3) };
        let base=rgb(16,16,19);
        fill(dc,capsule,mix(base,rgb(255,255,255),detail*0.12),sc(22));
        fill(dc,RECT{left:left+1,right:right-1,top:capsule.top+1,bottom:capsule.bottom-1},base,sc(20));
        let button=RECT{left:left+sc(5),right:left+sc(25),..capsule};
        text(dc,if *playing {"Ⅱ"}else{"▶"},button,rgb(245,245,247),DT_CENTER);
        text(dc,title,RECT{left:left+sc(29),right:right-sc(10),..capsule},rgb(245,245,247),DT_LEFT|DT_END_ELLIPSIS|DT_SINGLELINE);
    }
    label(&model.status, z.controls, DT_RIGHT);
    label(&model.time, z.calendar, DT_RIGHT);
    if !old.is_null() && old as isize != -1 {SelectObject(dc,old);}
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => { paint_strip(hwnd); 0 }
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let mut rc:RECT=zeroed();
            GetClientRect(hwnd,&mut rc);
            let next=zones(rc.right,sc(68)).hit((lp&0xffff) as i16 as i32);
            if HOVER.replace(next)!=next{InvalidateRect(hwnd,null(),0);}
            let mut track=TRACKMOUSEEVENT{cbSize:size_of::<TRACKMOUSEEVENT>() as u32,dwFlags:TME_LEAVE,hwndTrack:hwnd,dwHoverTime:0};
            TrackMouseEvent(&mut track);
            0
        }
        WM_MOUSELEAVE => {if HOVER.replace(None).is_some(){InvalidateRect(hwnd,null(),0);}0}
        WM_LBUTTONUP => {
            let mut rc: RECT = zeroed();
            GetClientRect(hwnd, &mut rc);
            let x = (lp & 0xffff) as i16 as i32;
            let z = zones(rc.right, sc(68));
            let anchor = |(left, right)| RECT { left, right, top: 0, bottom: rc.bottom };
            let island = MODEL.with_borrow(|m| m.as_ref().and_then(|m| m.media.as_ref()).is_some()).then(|| island_bounds(z, sc(68))).flatten();
            if island.is_some_and(|(a,b)| x >= a && x < b) {
                quick::media(1);
                refresh();
                return 0;
            }
            match z.hit(x) {
                Some(Action::Apps) => fly::toggle_from_menu(fly::Kind::Start, anchor(z.apps)),
                Some(Action::Search) => {
                    // Reuse the native search launcher, with an anchored Start fallback.
                    if !open_launcher() { fly::toggle_from_menu(fly::Kind::Start, anchor(z.search)); }
                }
                Some(Action::Settings) => bar_settings(),
                Some(Action::Mission) => mission_toggle(),
                Some(Action::Controls) => fly::toggle_from_menu(fly::Kind::Quick, anchor(z.controls)),
                Some(Action::Calendar) => fly::toggle_from_menu(fly::Kind::Cal, anchor(z.calendar)),
                None => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlapping_maximized_frame_hides_header_only_on_intersection(){
        let header=RECT{left:0,top:0,right:1920,bottom:28};
        assert!(overlaps_header(RECT{left:0,top:0,right:1920,bottom:1080},header));
        assert!(!overlaps_header(RECT{left:0,top:28,right:1920,bottom:1080},header));
        assert!(!overlaps_header(RECT{left:1920,top:0,right:3200,bottom:1080},header));
    }
    #[test]
    fn custom_frame_apps_yield_header_without_is_zoomed(){
        let header=RECT{left:0,top:0,right:1920,bottom:28};
        assert!(header_obstructs(RECT{left:1,top:0,right:1919,bottom:1040},header,false));
        assert!(!header_obstructs(RECT{left:20,top:0,right:900,bottom:700},header,false));
        assert!(header_obstructs(RECT{left:20,top:0,right:900,bottom:700},header,true));
        assert!(!header_obstructs(RECT{left:0,top:28,right:1920,bottom:1040},header,false));
    }
    #[test]
    fn media_island_stays_in_app_zone_and_prefers_center(){
        let z=zones(1920,68);
        let (a,b)=island_bounds(z,68).unwrap();
        assert_eq!((a+b)/2,960);
        for width in [720,900,1280,1920,3840]{
            let z=zones(width,68);
            if let Some((a,b))=island_bounds(z,68){
                assert!(a>=z.app.0+68 && b<=z.app.1);
                assert_eq!(b-a,204);
            }
        }
    }
    #[test]
    fn hover_bounds_match_click_targets(){
        for width in [240,720,1920]{
            let z=zones(width,68);
            for action in [Action::Apps,Action::Search,Action::Settings,Action::Mission,Action::Controls,Action::Calendar]{
                let (a,b)=z.bounds(action);
                if a<b{assert_eq!(z.hit(a),Some(action));assert_eq!(z.hit(b-1),Some(action));}
            }
        }
    }
    #[test]
    fn zones_are_disjoint_even_on_narrow_screens() {
        for width in [0, 1, 240, 640, 1920, 3840] {
            let z = zones(width, 68);
            let all = [z.apps, z.search, z.settings, z.mission, z.app, z.controls, z.calendar];
            assert_eq!(all[0].0, 0);
            assert_eq!(all[6].1, width);
            assert!(all.iter().all(|&(a,b)| a <= b));
            assert!(all.windows(2).all(|p| p[0].1 == p[1].0));
        }
    }
    #[test]
    fn clicks_match_visible_zones() {
        let z = zones(1920, 68);
        assert_eq!(z.hit(0), Some(Action::Apps));
        assert_eq!(z.hit(68), Some(Action::Search));
        assert_eq!(z.hit(136), Some(Action::Settings));
        assert_eq!(z.hit(204), Some(Action::Mission));
        assert_eq!(z.hit(400), None);
        let (a,b) = island_bounds(z, 68).unwrap();
        assert!(a >= z.app.0 && b <= z.app.1);
        assert!(island_bounds(zones(640, 68), 68).is_none());
        assert_eq!(z.hit(z.controls.0), Some(Action::Controls));
        assert_eq!(z.hit(1919), Some(Action::Calendar));
        assert_eq!(z.hit(1920), None);
    }
}
