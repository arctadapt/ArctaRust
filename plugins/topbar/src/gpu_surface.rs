//! Experimental Direct3D 11 -> DXGI -> Direct2D -> DirectComposition path.
//! Default shell remains GDI. An explicitly selected opaque horizontal Dock
//! may use the shared pixel presenter; errors revert to normal GDI.
//! No window capture, injection, new service or changes to system configuration.
#![allow(dead_code)]
use windows::core::{Interface, Result, Error};
use windows::Win32::{
    Foundation::{HMODULE, HWND, POINT, E_FAIL, E_INVALIDARG},
    Graphics::{
        Direct3D::D3D_DRIVER_TYPE_HARDWARE,
        Direct3D11::{D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION},
        Direct2D::{D2D1CreateDevice, ID2D1Device, ID2D1DeviceContext, D2D1_ROUNDED_RECT, Common::{D2D1_COLOR_F,D2D_RECT_F}},
        DirectComposition::{DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionSurface, IDCompositionTarget, IDCompositionVisual2, IDCompositionVisual3},
        Dxgi::{IDXGIAdapter, IDXGIDevice, Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED}},
    },
};
use super::compositor::{animation_on, tracks, GENIE_DURATION_SECONDS, GENIE_FRAMES};
use super::genie::Bounds;

#[derive(Clone)]
struct Gpu {
    // Keep the rendering devices alive for the lifetime of their compositor.
    _d3d: ID3D11Device,
    _d2d: ID2D1Device,
    desktop: IDCompositionDesktopDevice,
}

impl Gpu {
    /// Hardware only. A failure leaves callers on the existing GDI path;
    /// don't silently start a CPU-heavy WARP renderer.
    fn try_new() -> Result<Self> {
        unsafe {
            let mut d3d = None;
            D3D11CreateDevice(None::<&IDXGIAdapter>, D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None,
                D3D11_SDK_VERSION, Some(&mut d3d), None, None)?;
            let d3d = d3d.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let d2d = D2D1CreateDevice(&dxgi, None)?;
            let desktop: IDCompositionDesktopDevice = DCompositionCreateDevice2(&d2d)?;
            Ok(Self { _d3d: d3d, _d2d: d2d, desktop })
        }
    }

    /// Draw a small glass-inspired sample onto a premultiplied BGRA surface.
    /// This is tint and rim only, not a live desktop blur/refraction effect.
    fn card(&self, width: u32, height: u32, bg: u32, dock_preview: bool) -> Result<IDCompositionSurface> {
        if !(16..=2048).contains(&width) || !(16..=2048).contains(&height) {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        unsafe {
            let surface = self.desktop.CreateSurface(width,height,
                DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = surface.BeginDraw(None,&mut offset)?;
            // The surface owns BeginDraw/EndDraw, not the returned D2D context.
            // Always end the update, even if brush creation fails.
            let drawing = (|| -> Result<()> {
                dc.SetDpi(96.0,96.0);
                dc.Clear(Some(&color(0,0.0)));
                let material = winrust_common::visual_material::surface(bg);
                let rim = winrust_common::visual_material::rim(bg);
                let make_rect = |inset: f32,radius: f32| D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: offset.x as f32+inset, top: offset.y as f32+inset,
                        right: offset.x as f32+width as f32-inset,
                        bottom: offset.y as f32+height as f32-inset },
                    radiusX: radius, radiusY: radius,
                };
                let radius = (width.min(height) as f32 * 0.5).min(18.0);
                let edge = dc.CreateSolidColorBrush(&color(rim,0.85),None)?;
                dc.FillRoundedRectangle(&make_rect(0.0,radius),&edge);
                let tint = dc.CreateSolidColorBrush(&color(material,0.94),None)?;
                dc.FillRoundedRectangle(&make_rect(1.0,radius-1.0),&tint);
                if dock_preview {
                    draw_preview_tiles(&dc,offset,width,height)?;
                }
                Ok(())
            })();
            let ended = surface.EndDraw();
            drawing?;
            ended?;
            Ok(surface)
        }
    }

    /// Attach an animated sample to a caller-owned, dedicated test HWND.
    /// Never call with a third-party or existing shell window.
    unsafe fn attach_sample(self, hwnd: HWND) -> Result<Sample> {
        self.attach_card(hwnd, false)
    }

    fn attach_card(self, hwnd: HWND, dock_preview: bool) -> Result<Sample> {
        if dock_preview{return self.attach_composited_card(hwnd);}
        let surface=self.card(240,64,0x302820,false)?;
        self.attach_surface(hwnd,surface,true)
    }

    /// Isolated native glass compositor. Only the material visual changes
    /// opacity; opaque app tiles are drawn once and kept in their own visual.
    /// The same sampled material used by the live GDI Dock is reused here.
    fn attach_composited_card(self,hwnd:HWND)->Result<Sample>{
        let (width,height)=(432,88);
        let pixels=glass_layer_pixels(width,height,0x302820).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        let material_surface=unsafe{self.desktop.CreateSurface(width,height,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_ALPHA_MODE_PREMULTIPLIED)?};
        self.write_region_mode(&material_surface,width,height,None,&pixels,true)?;
        let icon_surface=unsafe{self.desktop.CreateSurface(width,height,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_ALPHA_MODE_PREMULTIPLIED)?};
        unsafe{
            let mut offset=POINT::default();
            let dc:ID2D1DeviceContext=icon_surface.BeginDraw(None,&mut offset)?;
            let drawn=(||->Result<()>{
                dc.SetDpi(96.0,96.0);
                dc.Clear(Some(&color(0,0.0)));
                draw_preview_tiles(&dc,offset,width,height)
            })();
            let ended=icon_surface.EndDraw();
            drawn?;ended?;
            let root=self.desktop.CreateVisual()?;
            let material=self.desktop.CreateVisual()?;
            let icons=self.desktop.CreateVisual()?;
            material.SetContent(&material_surface)?;
            icons.SetContent(&icon_surface)?;
            let opacity:IDCompositionVisual3=material.cast()?;
            opacity.SetOpacity2(glass_opacity(2).unwrap_or(0.82))?;
            root.AddVisual(&material,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
            root.AddVisual(&icons,true,&material)?;
            let target=self.desktop.CreateTargetForHwnd(hwnd,true)?;
            target.SetRoot(&root)?;
            self.desktop.Commit()?;
            Ok(Sample{gpu:self,target,_root:root,content:Some(icons),bridge:None,material:Some(opacity)})
        }
    }

    /// Attach two independently reusable surfaces to the live Dock's own HWND.
    /// The optional opacity affects only the material visual.
    fn attach_live_layers(self,hwnd:HWND,base:&IDCompositionSurface,foreground:&IDCompositionSurface,opacity:Option<u8>)->Result<(Sample,IDCompositionVisual2)>{
        unsafe{
            let root=self.desktop.CreateVisual()?;
            let material=self.desktop.CreateVisual()?;
            let content=self.desktop.CreateVisual()?;
            material.SetContent(base)?;
            content.SetContent(foreground)?;
            let translucent=if let Some(percent)=opacity{
                let visual:IDCompositionVisual3=material.cast()?;
                visual.SetOpacity2(material_opacity(percent).ok_or_else(||Error::from_hresult(E_INVALIDARG))?)?;
                Some(visual)
            }else{None};
            root.AddVisual(&material,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
            root.AddVisual(&content,true,&material)?;
            let target=self.desktop.CreateTargetForHwnd(hwnd,true)?;
            target.SetRoot(&root)?;
            self.desktop.Commit()?;
            Ok((Sample{gpu:self,target,_root:root,content:Some(content),bridge:None,material:translucent},material))
        }
    }

    fn attach_surface(self,hwnd:HWND,surface:IDCompositionSurface,animated:bool)->Result<Sample> {
        let root = unsafe { self.desktop.CreateVisual()? };
        let visual = unsafe { self.desktop.CreateVisual()? };
        unsafe {
            visual.SetContent(&surface)?;
            if animated {
                let animation=animation_on(&self.desktop,&[0.0,12.0,0.0],0.42).ok_or_else(||Error::from_hresult(E_FAIL))?;
                visual.SetOffsetY(&animation)?;
            }
            root.AddVisual(&visual,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
            let target = self.desktop.CreateTargetForHwnd(hwnd,true)?;
            target.SetRoot(&root)?;
            self.desktop.Commit()?;
            Ok(Sample { gpu:self, target, _root:root,content:Some(visual),bridge:None,material:None })
        }
    }

    // Native Direct2D displacement effect. No custom shader compiler,
    // desktop capture, or new device is required. Only private textures.
    fn refracted_surface(&self,w:u32,h:u32)->Result<IDCompositionSurface>{
        use windows::Win32::Graphics::Direct2D::{
            CLSID_D2D1DisplacementMap,D2D1_DISPLACEMENTMAP_PROP_SCALE,
            D2D1_DISPLACEMENTMAP_PROP_X_CHANNEL_SELECT,D2D1_DISPLACEMENTMAP_PROP_Y_CHANNEL_SELECT,
            D2D1_CHANNEL_SELECTOR_R,D2D1_CHANNEL_SELECTOR_G,D2D1_PROPERTY_TYPE_FLOAT,D2D1_PROPERTY_TYPE_ENUM,
            D2D1_INTERPOLATION_MODE_LINEAR,
            ID2D1RenderTarget,D2D1_BITMAP_PROPERTIES,
            Common::{D2D_SIZE_U,D2D1_PIXEL_FORMAT,D2D1_ALPHA_MODE_IGNORE,D2D1_COMPOSITE_MODE_SOURCE_OVER},
        };
        let (pitch,_)=frame_layout(w,h).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        let base=super::refraction::scene(w,h,0.0).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        let map=super::refraction::displacement_map(w,h,1.0).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        unsafe{
            let surface=self.desktop.CreateSurface(w,h,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut offset=POINT::default();
            let dc:ID2D1DeviceContext=surface.BeginDraw(None,&mut offset)?;
            let drawing=(||->Result<()>{
                dc.SetDpi(96.0,96.0);
                let rt:&ID2D1RenderTarget=&dc;
                let props=D2D1_BITMAP_PROPERTIES{
                    pixelFormat:D2D1_PIXEL_FORMAT{format:DXGI_FORMAT_B8G8R8A8_UNORM,alphaMode:D2D1_ALPHA_MODE_IGNORE},
                    dpiX:96.0,dpiY:96.0,
                };
                let size=D2D_SIZE_U{width:w,height:h};
                let image=rt.CreateBitmap(size,Some(base.as_ptr().cast()),pitch,&props)?;
                let displacement=rt.CreateBitmap(size,Some(map.as_ptr().cast()),pitch,&props)?;
                let effect=dc.CreateEffect(&CLSID_D2D1DisplacementMap)?;
                effect.SetInput(0,&image,true);
                effect.SetInput(1,&displacement,true);
                effect.SetValue(D2D1_DISPLACEMENTMAP_PROP_SCALE.0 as u32,D2D1_PROPERTY_TYPE_FLOAT,&super::refraction::DISPLACEMENT_SCALE.to_le_bytes())?;
                effect.SetValue(D2D1_DISPLACEMENTMAP_PROP_X_CHANNEL_SELECT.0 as u32,D2D1_PROPERTY_TYPE_ENUM,&D2D1_CHANNEL_SELECTOR_R.0.to_le_bytes())?;
                effect.SetValue(D2D1_DISPLACEMENTMAP_PROP_Y_CHANNEL_SELECT.0 as u32,D2D1_PROPERTY_TYPE_ENUM,&D2D1_CHANNEL_SELECTOR_G.0.to_le_bytes())?;
                let output=effect.GetOutput()?;
                let target=windows_numerics::Vector2{X:offset.x as f32,Y:offset.y as f32};
                let bounds=D2D_RECT_F{left:0.0,top:0.0,right:w as f32,bottom:h as f32};
                let dest=D2D_RECT_F{left:target.X,top:target.Y,right:target.X+w as f32,bottom:target.Y+h as f32};
                // Initialize the complete surface before compositing the cropped effect.
                rt.DrawBitmap(&image,Some(&dest),1.0,windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,None);
                dc.DrawImage(&output,Some(&target),Some(&bounds),D2D1_INTERPOLATION_MODE_LINEAR,D2D1_COMPOSITE_MODE_SOURCE_OVER);
                let radius=(h as f32*0.32).min(36.0).max(8.0);
                let cx=(w as f32-1.0)*0.5;
                let cy=(h as f32-1.0)*0.5;
                let half=(cx-12.0-radius).max(0.0);
                let rect=D2D1_ROUNDED_RECT{
                    rect:D2D_RECT_F{left:target.X+cx-half-radius,top:target.Y+cy-radius,right:target.X+cx+half+radius,bottom:target.Y+cy+radius},
                    radiusX:radius,radiusY:radius,
                };
                let tint=dc.CreateSolidColorBrush(&color(0xe1d7cd,0.17),None)?;
                dc.FillRoundedRectangle(&rect,&tint);
                let rim=dc.CreateSolidColorBrush(&color(0xffffff,0.45),None)?;
                dc.DrawRoundedRectangle(&rect,&rim,1.0,None::<&windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle>);
                Ok(())
            })();
            let ended=surface.EndDraw();
            drawing?;ended?;
            Ok(surface)
        }
    }
    fn attach_refraction(self,hwnd:HWND)->Result<Sample>{
        let (w,h)=(432,88);
        let surface=self.refracted_surface(w,h).or_else(|_|{
            let pixels=super::refraction::scene(w,h,1.0).ok_or_else(||Error::from_hresult(E_FAIL))?;
            self.upload_frame(w,h,&pixels)
        })?;
        self.attach_surface(hwnd,surface,false)
    }

    /// Upload opaque, top-down BGRX pixels. GDI's fourth byte is not alpha.
    /// The upload copies the source during CreateBitmap; no borrowed memory
    /// is retained by the composition visual.
    fn upload_frame(&self,width:u32,height:u32,pixels:&[u8])->Result<IDCompositionSurface> {
        frame_layout(width,height).filter(|(_,len)|*len==pixels.len()).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        let surface=unsafe{self.desktop.CreateSurface(width,height,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_ALPHA_MODE_PREMULTIPLIED)?};
        self.write_region(&surface,width,height,None,pixels)?;
        Ok(surface)
    }

    // Initialize the full surface, then update only the affected rectangle.
    // Do not retain BeginDraw's device context after EndDraw.
    fn write_region(&self,surface:&IDCompositionSurface,width:u32,height:u32,region:Option<PixelRect>,pixels:&[u8])->Result<()> {
        self.write_region_mode(surface,width,height,region,pixels,false)
    }
    // Keep the existing BGRX upload contract. Only private, explicitly
    // premultiplied material pixels can use the alpha-aware path.
    fn write_region_mode(&self,surface:&IDCompositionSurface,width:u32,height:u32,region:Option<PixelRect>,pixels:&[u8],premultiplied:bool)->Result<()> {
        use windows::Win32::Graphics::Direct2D::{
            ID2D1RenderTarget,D2D1_BITMAP_PROPERTIES,D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            D2D1_ANTIALIAS_MODE_ALIASED,
            Common::{D2D_SIZE_U,D2D1_PIXEL_FORMAT,D2D1_ALPHA_MODE_IGNORE,D2D1_ALPHA_MODE_PREMULTIPLIED},
        };
        let bounds=region.unwrap_or(PixelRect{left:0,top:0,right:width,bottom:height});
        if !bounds.inside(width,height){return Err(Error::from_hresult(E_INVALIDARG));}
        let (width,height)=(bounds.right-bounds.left,bounds.bottom-bounds.top);
        let (pitch,len)=frame_layout(width,height).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        if pixels.len()!=len {return Err(Error::from_hresult(E_INVALIDARG));}
        let rect=windows::Win32::Foundation::RECT{left:bounds.left as i32,top:bounds.top as i32,right:bounds.right as i32,bottom:bounds.bottom as i32};
        unsafe {
            let mut offset=POINT::default();
            let dc:ID2D1DeviceContext=surface.BeginDraw(region.map(|_| &rect as *const _),&mut offset)?;
            let drawing=(||->Result<()>{
                let rt:&ID2D1RenderTarget=&dc;
                rt.SetDpi(96.0,96.0);
                let props=D2D1_BITMAP_PROPERTIES {
                    pixelFormat:D2D1_PIXEL_FORMAT {format:DXGI_FORMAT_B8G8R8A8_UNORM,alphaMode:if premultiplied{D2D1_ALPHA_MODE_PREMULTIPLIED}else{D2D1_ALPHA_MODE_IGNORE}},
                    dpiX:96.0,dpiY:96.0,
                };
                let image=rt.CreateBitmap(D2D_SIZE_U {width,height},Some(pixels.as_ptr().cast()),pitch,&props)?;
                let dest=D2D_RECT_F {left:offset.x as f32,top:offset.y as f32,right:offset.x as f32+width as f32,bottom:offset.y as f32+height as f32};
                // BeginDraw's returned offset may point into an atlas.
                // Clip the update at that offset before clearing transparent
                // pixels; otherwise Clear could affect neighboring content.
                // Every pixel in the requested update is initialized.
                if premultiplied{
                    rt.PushAxisAlignedClip(&dest,D2D1_ANTIALIAS_MODE_ALIASED);
                    rt.Clear(Some(&color(0,0.0)));
                }
                rt.DrawBitmap(&image,Some(&dest),1.0,D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,None);
                if premultiplied{rt.PopAxisAlignedClip();}
                Ok(())
            })();
            let ended=surface.EndDraw();
            drawing?;
            ended?;
            Ok(())
        }
    }

    fn attach_bridge(self,hwnd:HWND,overlay:bool)->Result<Sample>{
        let base=gdi_test_frame(BRIDGE_W,BRIDGE_H).ok_or_else(||Error::from_hresult(E_FAIL))?;
        let presenter=PixelPresenter::new(&self,BRIDGE_W,BRIDGE_H,&base,false)?;
        let mut sample=self.attach_surface(hwnd,presenter.surface.clone(),false)?;
        let tiles=bridge_tiles();
        let backend=if overlay {
            // A single movable overlay; no per-hover bitmap upload.
            let tile=tiles.first().ok_or_else(||Error::from_hresult(E_FAIL))?;
            let gpu=&sample.gpu;
            unsafe {
                let tint=gpu.desktop.CreateSurface(tile.right-tile.left,tile.bottom-tile.top,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                let mut offset=POINT::default();
                let dc:ID2D1DeviceContext=tint.BeginDraw(None,&mut offset)?;
                dc.Clear(Some(&color(0xffffff,0.12)));
                tint.EndDraw()?;
                let visual=gpu.desktop.CreateVisual()?;
                visual.SetContent(&tint)?;
                let (x,y)=overlay_position(&tiles,None).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
                visual.SetOffsetX2(x)?;
                visual.SetOffsetY2(y)?;
                sample._root.AddVisual(&visual,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
                gpu.desktop.Commit()?;
                BridgeBackend::Overlay{visual,_tint:tint}
            }
        } else {
            BridgeBackend::Partial{presenter,base,scratch:Vec::with_capacity(44*44*4)}
        };
        sample.bridge=Some(Bridge{backend,tiles,hover:None});
        Ok(sample)
    }

    // A small set of reusable opaque textures. Each Genie band receives its
    // own animated transform; the compositor retains the referenced objects.
    fn band_surface(&self, bg: u32) -> Result<IDCompositionSurface> {
        unsafe {
            let surface=self.desktop.CreateSurface(360,16,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_ALPHA_MODE_PREMULTIPLIED)?;
            let mut offset=POINT::default();
            let dc:ID2D1DeviceContext=surface.BeginDraw(None,&mut offset)?;
            dc.Clear(Some(&color(bg,1.0)));
            surface.EndDraw()?;
            Ok(surface)
        }
    }

    // Dedicated diagnostic HWND only. Use synthetic content, not captures of
    // applications. The existing minimize/restore path is not intercepted.
    fn attach_genie(self, hwnd: HWND, reverse: bool) -> Result<Sample> {
        let window=Bounds {left:60.0,top:18.0,right:420.0,bottom:234.0};
        let slot=Bounds {left:220.0,top:296.0,right:264.0,bottom:340.0};
        let data=tracks(window,slot,reverse).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        let dock=self.card(432,72,0x302820,true)?;
        let header=self.band_surface(0x947454)?;
        let content=self.band_surface(0xe8e1da)?;
        let footer=self.band_surface(0xd0c4b8)?;
        unsafe {
            let root=self.desktop.CreateVisual()?;
            let dock_visual=self.desktop.CreateVisual()?;
            dock_visual.SetContent(&dock)?;
            dock_visual.SetOffsetX2(24.0)?;
            dock_visual.SetOffsetY2(280.0)?;
            root.AddVisual(&dock_visual,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
            let animated=|v:&[f32], divisor:f32| {
                let values=preview_curve(v,divisor);
                animation_on(&self.desktop,&values,GENIE_DURATION_SECONDS*3.0).ok_or_else(||Error::from_hresult(E_FAIL))
            };
            for (i,b) in data.iter().enumerate() {
                let visual=self.desktop.CreateVisual()?;
                let scale=self.desktop.CreateScaleTransform()?;
                visual.SetContent(if i<3 {&header} else if i>=data.len()-2 {&footer} else {&content})?;
                scale.SetScaleX(&animated(&b.width,360.0)?)?;
                scale.SetScaleY(&animated(&b.height,16.0)?)?;
                visual.SetTransform(&scale)?;
                visual.SetOffsetX(&animated(&b.x,1.0)?)?;
                visual.SetOffsetY(&animated(&b.y,1.0)?)?;
                root.AddVisual(&visual,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
            }
            let target=self.desktop.CreateTargetForHwnd(hwnd,true)?;
            target.SetRoot(&root)?;
            self.desktop.Commit()?;
            Ok(Sample {gpu:self,target,_root:root,content:None,bridge:None,material:None})
        }
    }
}

// Live feedback owns a distinct temporary HWND and composition target.
// This is still synthetic minimize feedback, not a captured app surface.
pub(super) struct GpuGenie {
    sample: Sample,
}
impl GpuGenie {
    pub(super) fn commit(&self)->bool{
        unsafe{self.sample.gpu.desktop.Commit().is_ok()}
    }
    pub(super) fn healthy(&self)->bool{
        unsafe{self.sample.gpu._d3d.GetDeviceRemovedReason().is_ok()}
    }
}

// Reuse the already active opt-in GPU device instead of creating a D3D
// device for every minimize. Never enable GPU just because Genie is on.
pub(super) fn genie_available()->bool{
    live_eligible() && LIVE.with_borrow(|state|state.is_some())
}
pub(super) fn prepare_genie_feedback(
    hwnd:windows_sys::Win32::Foundation::HWND, window:Bounds, slot:Bounds
)->Option<GpuGenie>{
    if !genie_available(){return None;}
    let gpu=LIVE.with_borrow(|state|state.as_ref().map(|(sample,_)|sample.gpu.clone()))?;
    gpu.attach_genie_feedback(HWND(hwnd),window,slot).ok().map(|sample|GpuGenie{sample})
}
impl Gpu {
    fn attach_genie_feedback(self,hwnd:HWND,window:Bounds,slot:Bounds)->Result<Sample>{
        let data=tracks(window,slot,false).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        let header=self.band_surface(0x947454)?;
        let content=self.band_surface(0xe8e1da)?;
        let footer=self.band_surface(0xd0c4b8)?;
        unsafe{
            let root=self.desktop.CreateVisual()?;
            let opacity:IDCompositionVisual3=root.cast()?;
            opacity.SetOpacity2(0.8)?;
            let animated=|values:&[f32],divisor:f32|{
                let normalized:Vec<f32>=values.iter().map(|v|v/divisor).collect();
                animation_on(&self.desktop,&normalized,GENIE_DURATION_SECONDS)
                    .ok_or_else(||Error::from_hresult(E_FAIL))
            };
            for (i,band) in data.iter().enumerate(){
                let visual=self.desktop.CreateVisual()?;
                let scale=self.desktop.CreateScaleTransform()?;
                visual.SetContent(if i<3{&header}else if i>=data.len()-2{&footer}else{&content})?;
                scale.SetScaleX(&animated(&band.width,360.0)?)?;
                scale.SetScaleY(&animated(&band.height,16.0)?)?;
                visual.SetTransform(&scale)?;
                visual.SetOffsetX(&animated(&band.x,1.0)?)?;
                visual.SetOffsetY(&animated(&band.y,1.0)?)?;
                root.AddVisual(&visual,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
            }
            let target=self.desktop.CreateTargetForHwnd(hwnd,true)?;
            target.SetRoot(&root)?;
            // Caller shows the temporary host before committing its timeline.
            Ok(Sample{gpu:self,target,_root:root,content:None,bridge:None,material:None})
        }
    }
}

// Equal intervals of hold, motion and hold. The middle interval matches
// the live fallback's duration, independent of the track sample count.
fn preview_curve(values:&[f32], divisor:f32)->Vec<f32> {
    if values.len()!=GENIE_FRAMES+1 || !divisor.is_finite() || divisor<=0.0
        || !values.iter().all(|v|v.is_finite()) {return Vec::new();}
    let mut out=Vec::with_capacity(GENIE_FRAMES*3+1);
    out.extend(std::iter::repeat_n(values[0]/divisor,GENIE_FRAMES));
    out.extend(values.iter().map(|v|v/divisor));
    out.extend(std::iter::repeat_n(values[GENIE_FRAMES]/divisor,GENIE_FRAMES));
    out
}

// Bound diagnostic allocation to 16 MiB; reject overflow before Win32 calls.
pub(super) fn frame_layout(width:u32,height:u32)->Option<(u32,usize)>{
    if width==0 || height==0 || width>4096 || height>4096 {return None;}
    let pitch=width.checked_mul(4)?;
    let len=(pitch as usize).checked_mul(height as usize)?;
    (len<=16*1024*1024).then_some((pitch,len))
}

/// Draw only synthetic content into a caller-owned surface.
unsafe fn paint_test_tiles(dc:windows_sys::Win32::Graphics::Gdi::HDC,width:u32,height:u32,hover:Option<usize>,background:bool)->bool {
    use windows_sys::Win32::{Foundation::RECT,Graphics::Gdi::*};
    if frame_layout(width,height).is_none() || dc.is_null(){return false;}
    let paint=|r:RECT,c:u32|->bool{
        let brush=CreateSolidBrush(c);
        if brush.is_null(){return false;}
        let ok=FillRect(dc,&r,brush)!=0;
        DeleteObject(brush);
        ok
    };
    let mut ok=!background || paint(RECT{left:0,top:0,right:width as i32,bottom:height as i32},0x302820);
    for (i,[x,y,w,h]) in preview_tiles(width,height).into_iter().enumerate(){
        let [l,t,r,b]=[x as i32,y as i32,(x+w) as i32,(y+h) as i32];
        let base=[0xf2a263u32,0xdcc5aa,0x9acb57,0xce8ba1,0xe1c5f2,0x89aade][i];
        let color=if hover==Some(i){super::mix(base,0xffffff,0.25)}else{base};
        ok &= paint(RECT{left:l,top:t,right:r,bottom:b},color);
        ok &= paint(RECT{left:l+5,top:t+5,right:r-5,bottom:t+9},0xffffff);
    }
    ok
}

/// Paint a private DIB, never read the desktop or a foreign window.
fn gdi_test_frame(width:u32,height:u32)->Option<Vec<u8>>{
    frame_layout(width,height)?;
    unsafe{
        let mut frame=super::FrameBuffer::new(std::ptr::null_mut(),width as i32,height as i32,true)?;
        if !paint_test_tiles(frame.dc,width,height,None,true){return None;}
        frame.bgrx().map(|pixels|pixels.to_vec())
    }
}

fn preview_tiles(width: u32, height: u32) -> Vec<[f32;4]> {
    let size = 44.0_f32.min((width as f32 - 32.0)/6.0 - 8.0).min(height as f32 - 16.0);
    if size < 20.0 { return Vec::new(); }
    let gap=8.0;
    let left=(width as f32-(size*6.0+gap*5.0))*0.5;
    (0..6).map(|i| [left+i as f32*(size+gap),(height as f32-size)*0.5,size,size]).collect()
}

/// Native GPU visual opacity presets independent from pixel uploads.
fn glass_opacity(key:usize)->Option<f32>{
    match key{1=>Some(0.55),2=>Some(0.82),3=>Some(1.0),_=>None}
}

/// Convert the cached BGRX material to premultiplied BGRA. Rounded corners
/// use a one-pixel coverage ramp; the visual opacity is applied separately.
fn glass_layer_pixels(width:u32,height:u32,bg:u32)->Option<Vec<u8>>{
    let (_,len)=frame_layout(width,height)?;
    let source=super::dock_material_pixels(width as usize,height as usize,bg,super::VisualProfile::Aesthetic)?;
    let mut pixels=Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    let radius=(width.min(height) as f32*0.5).min(19.0);
    for (i,packed) in source.into_iter().enumerate(){
        let x=(i%width as usize) as f32+0.5;
        let y=(i/width as usize) as f32+0.5;
        let edge_distance=super::visual::squircle_edge_distance(
            x,y,width as f32,height as f32,radius);
        let coverage=(edge_distance+0.5).clamp(0.0,1.0);
        let a=(coverage*255.0).round() as u8;
        // The diagnostic layer uses the same material rim as the live Dock,
        // while keeping its one-pixel premultiplied coverage ramp.
        let packed=if a>0 && edge_distance<2.0{
            let rim=winrust_common::visual_material::dock_glass_rim(
                bg,x/width as f32,y<height as f32*0.5,1.0);
            super::mix(packed.swap_bytes()>>8,rim,(2.0-edge_distance).clamp(0.0,1.0)).swap_bytes()>>8
        }else{packed};
        let [b,g,r,_]=packed.to_le_bytes();
        let pm=|c:u8|((c as u16*a as u16+127)/255) as u8;
        pixels.extend_from_slice(&[pm(b),pm(g),pm(r),a]);
    }
    Some(pixels)
}

fn draw_preview_tiles(dc:&ID2D1DeviceContext,offset:POINT,width:u32,height:u32)->Result<()>{
    let palette=[0xf2a263,0xdcc5aa,0x9acb57,0xce8ba1,0xe1c5f2,0x89aade];
    unsafe{
        for (i,tile) in preview_tiles(width,height).into_iter().enumerate(){
            let [x,y,w,h]=tile;
            let x=x+offset.x as f32;
            let y=y+offset.y as f32;
            let rect=D2D_RECT_F{left:x,top:y,right:x+w,bottom:y+h};
            let brush=dc.CreateSolidColorBrush(&color(palette[i],1.0),None)?;
            dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT{rect,radiusX:9.0,radiusY:9.0},&brush);
            let shine=dc.CreateSolidColorBrush(&color(0xffffff,0.32),None)?;
            dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT{
                rect:D2D_RECT_F{left:x+8.0,top:y+6.0,right:x+w-8.0,bottom:y+12.0},
                radiusX:3.0,radiusY:3.0,
            },&shine);
        }
    }
    Ok(())
}

/// Preview is explicitly requested, before any shell initialization.
/// It owns only a temporary window and never hides Explorer or reserves work area.
pub(super) fn preview(genie: Option<bool>,bridge:bool,overlay:bool,refraction:bool) {
    use windows_sys::Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*};
    use std::ptr::{null,null_mut};
    unsafe extern "system" fn proc(h: windows_sys::Win32::Foundation::HWND, msg:u32, w:WPARAM,l:LPARAM)->LRESULT {
        unsafe {
            match msg {
                WM_CLOSE => { PostQuitMessage(0); 0 }
                WM_TIMER if w==1 => {PostQuitMessage(0);0}
                WM_KEYDOWN if w == 0x1b => { PostQuitMessage(0); 0 }
                WM_DESTROY => { PostQuitMessage(0); 0 }
                _ => DefWindowProcW(h,msg,w,l),
            }
        }
    }
    let wide=|s:&str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe {
        let class=wide("ArctaRustGpuPreview");
        let title=wide(if refraction {"ArctaRust Displacement Map preview"} else if genie.is_some() {"ArctaRust GPU Genie preview"} else if overlay {"ArctaRust GPU overlay preview"} else if bridge {"ArctaRust GDI-GPU bridge preview"} else {"ArctaRust GPU glass preview | 1 / 2 / 3 opacity"});
        let hi=GetModuleHandleW(null());
        let wc=WNDCLASSW {lpfnWndProc:Some(proc),hInstance:hi,
            hCursor:LoadCursorW(null_mut(),IDC_ARROW),lpszClassName:class.as_ptr(),..std::mem::zeroed()};
        if RegisterClassW(&wc)==0 { return; }
        let ex=WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW;
        let style=WS_CAPTION | WS_SYSMENU;
        let (width,height)=if genie.is_some() {(480,368)} else {(432,88)};
        let mut r=RECT {left:0,top:0,right:width,bottom:height};
        AdjustWindowRectEx(&mut r,style,0,ex);
        let h=CreateWindowExW(ex,class.as_ptr(),title.as_ptr(),style,
            CW_USEDEFAULT,CW_USEDEFAULT,r.right-r.left,r.bottom-r.top,
            null_mut(),null_mut(),hi,null());
        if h.is_null() {return;}
        // No WARP retry; the active shell's GDI backend is untouched.
        match Gpu::try_new().and_then(|gpu| match genie {None if refraction=>gpu.attach_refraction(HWND(h)),Some(reverse)=>gpu.attach_genie(HWND(h),reverse),None if bridge=>gpu.attach_bridge(HWND(h),overlay),None=>gpu.attach_card(HWND(h),true)}) {
            Ok(mut sample) => {
                if SetTimer(h,1,if sample.material.is_some(){30000}else{12000},None)!=0 {
                    ShowWindow(h,SW_SHOWNORMAL);
                    let health_timer=SetTimer(h,2,1000,None);
                    let mut msg:MSG=std::mem::zeroed();
                    let mut lost=None;
                    while GetMessageW(&mut msg,null_mut(),0,0)>0 {
                        if msg.hwnd==h && msg.message==WM_TIMER && msg.wParam==2 {
                            if let Err(err)=sample.gpu._d3d.GetDeviceRemovedReason() {
                                lost=Some(err);break;
                            }
                            if bridge && genie.is_none() {
                                let mut pt=windows_sys::Win32::Foundation::POINT::default();
                                if GetCursorPos(&mut pt)!=0 && windows_sys::Win32::Graphics::Gdi::ScreenToClient(h,&mut pt)!=0 {
                                    if let Err(err)=sample.update_bridge_at(pt.x,pt.y){lost=Some(err);break;}
                                }
                            }
                            continue;
                        }
                        if msg.hwnd==h && msg.message==WM_KEYDOWN && sample.material.is_some(){
                            if let Some(opacity)=msg.wParam.checked_sub(0x30).and_then(glass_opacity){
                                if let Err(err)=sample.set_material_opacity(opacity){lost=Some(err);break;}
                                continue;
                            }
                        }
                        if bridge && genie.is_none() && msg.hwnd==h && msg.message==WM_MOUSEMOVE {
                            let x=(msg.lParam & 0xffff) as i16 as i32;
                            let y=((msg.lParam>>16)&0xffff) as i16 as i32;
                            if let Err(err)=sample.update_bridge_at(x,y){lost=Some(err);break;}
                        }
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    KillTimer(h,1);
                    if health_timer!=0 {KillTimer(h,2);}
                    ShowWindow(h,SW_HIDE);
                    drop(sample);
                    if let Some(err)=lost {
                        let message=wide(&format!("GPU preview update failed: {err}. Preview closed; active GDI shell unchanged."));
                        MessageBoxW(h,message.as_ptr(),title.as_ptr(),MB_OK|MB_ICONINFORMATION);
                    }
                } else {drop(sample);}
            }
            Err(err) => {
                let message=wide(&format!("GPU preview unavailable: {err}. The active shell has not been changed."));
                MessageBoxW(h,message.as_ptr(),title.as_ptr(),MB_OK|MB_ICONINFORMATION);
            }
        }
        DestroyWindow(h);
    }
}

// Isolated, resizable presenter harness. The normal redirected HWND allows
// GDI to draw when its private composition target has been detached.
// Separate geometry for the interactive presenter: reserve 28% zoom
// headroom in every slot so adjacent icons cannot overlap.
// Preview-only menu bar; never reads tray, user settings or active apps.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum PreviewControl { Panel, Motion, Glass }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct PreviewControls { open:bool, reduce_motion:bool, glass_enabled:bool }
impl Default for PreviewControls {
    fn default()->Self{Self{open:false,reduce_motion:false,glass_enabled:true}}
}
impl PreviewControls{
    fn glass(self,profile:PreviewProfile)->bool{self.glass_enabled&&profile.glass()}
    fn zoom(self,profile:PreviewProfile)->f32{
        if self.reduce_motion||self.open{0.0}else{profile.zoom_factor()}
    }
    fn toggle(&mut self,action:PreviewControl,profile:PreviewProfile)->bool{
        match action{
            PreviewControl::Panel=>self.open=!self.open,
            PreviewControl::Motion=>self.reduce_motion=!self.reduce_motion,
            PreviewControl::Glass if profile.glass()=>self.glass_enabled=!self.glass_enabled,
            PreviewControl::Glass=>return false,
        }
        true
    }
}
fn presenter_control_rows(width:u32,height:u32)->Option<[[i32;4];2]>{
    let bar=presenter_menu_height(width,height) as i32;
    if bar==0{return None;}
    let w=(width as i32-24).min(300);
    let left=(width as i32-w)/2;
    let top=bar+(height as i32-bar-56)/2;
    Some([[left,top,left+w,top+26],[left,top+30,left+w,top+56]])
}
fn presenter_control_hit(width:u32,height:u32,x:i32,y:i32,open:bool)->Option<PreviewControl>{
    let bar=presenter_menu_height(width,height) as i32;
    if bar==0{return None;}
    let w=width as i32;
    if y>=0&&y<bar&&x>=w-140&&x<w-100{return Some(PreviewControl::Panel);}
    if !open{return None;}
    let rows=presenter_control_rows(width,height)?;
    rows.iter().position(|&[l,t,r,b]|x>=l&&x<r&&y>=t&&y<b)
        .map(|i|if i==0{PreviewControl::Motion}else{PreviewControl::Glass})
}
unsafe fn paint_presenter_controls(dc:windows_sys::Win32::Graphics::Gdi::HDC,width:u32,height:u32,profile:PreviewProfile,controls:PreviewControls)->bool{
    use windows_sys::Win32::{Foundation::RECT,Graphics::Gdi::*};
    let Some(rows)=presenter_control_rows(width,height)else{return true;};
    let old_mode=SetBkMode(dc,TRANSPARENT as i32);
    let old_color=SetTextColor(dc,0xffffff);
    let mut ok=true;
    let glass=if !profile.glass(){"Aesthetic only"}else if controls.glass_enabled{"On"}else{"Off"};
    for (i,[l,t,r,b]) in rows.into_iter().enumerate(){
        let brush=CreateSolidBrush(if i==1&&!profile.glass(){0x383838}else{0x584c40});
        if brush.is_null(){ok=false;continue;}
        let mut rect=RECT{left:l,top:t,right:r,bottom:b};
        ok &= FillRect(dc,&rect,brush)!=0;
        DeleteObject(brush);
        let label=if i==0{format!("Reduce motion: {}",if controls.reduce_motion{"On"}else{"Off"})}else{format!("Glass effect: {}",glass)};
        let wide:Vec<u16>=label.encode_utf16().chain([0]).collect();
        rect.left+=8;rect.right-=8;
        ok &= DrawTextW(dc,wide.as_ptr(),-1,&mut rect,DT_LEFT|DT_VCENTER|DT_SINGLELINE|DT_NOPREFIX|DT_END_ELLIPSIS)!=0;
    }
    SetTextColor(dc,old_color);
    if old_mode!=0{SetBkMode(dc,old_mode);}
    ok
}

const PREVIEW_MENU_H:u32=28;
fn presenter_menu_height(width:u32,height:u32)->u32{
    if width>=280 && height>=100 {PREVIEW_MENU_H}else{0}
}
fn presenter_profile_hit(width:u32,height:u32,x:i32,y:i32)->Option<PreviewProfile>{
    let bar=presenter_menu_height(width,height) as i32;
    if y<0||y>=bar||x<0||x>=width as i32-8{return None;}
    let left=width as i32-98;
    if x<left{return None;}
    match (x-left)/30{
        0=>Some(PreviewProfile::Performance),
        1=>Some(PreviewProfile::Balanced),
        2=>Some(PreviewProfile::Aesthetic),
        _=>None
    }
}
unsafe fn paint_presenter_menu(dc:windows_sys::Win32::Graphics::Gdi::HDC,width:u32,height:u32,profile:PreviewProfile,controls:PreviewControls)->bool{
    use windows_sys::Win32::{Foundation::RECT,Graphics::Gdi::*};
    let bar=presenter_menu_height(width,height) as i32;
    if bar==0{return true;}
    let paint=|rect:RECT,color:u32|->bool{
        let brush=CreateSolidBrush(color);
        if brush.is_null(){return false;}
        let ok=FillRect(dc,&rect,brush)!=0;
        DeleteObject(brush);
        ok
    };
    let w=width as i32;
    let mut ok=paint(RECT{left:0,top:0,right:w,bottom:bar},0x302a24);
    ok &= paint(RECT{left:0,top:bar-1,right:w,bottom:bar},0x635950);
    let old_mode=SetBkMode(dc,TRANSPARENT as i32);
    let old_color=SetTextColor(dc,0xffffff);
    let label=|value:&str,mut rect:RECT,flags:u32|->bool{
        let wide:Vec<u16>=value.encode_utf16().chain([0]).collect();
        DrawTextW(dc,wide.as_ptr(),-1,&mut rect,flags|DT_VCENTER|DT_SINGLELINE|DT_NOPREFIX|DT_END_ELLIPSIS)!=0
    };
    let left=w-98;
    let name=if w>=480{format!("ArctaRust     Preview     {}",profile.name())}else{"ArctaRust  Preview".to_string()};
    ok &= label(&name,RECT{left:10,top:0,right:w-146,bottom:bar},DT_LEFT);
    if controls.open{ok &= paint(RECT{left:w-138,top:3,right:w-102,bottom:bar-3},0x996b3c);}
    ok &= label("CC",RECT{left:w-140,top:0,right:w-100,bottom:bar},DT_CENTER);
    for (i,mode) in [PreviewProfile::Performance,PreviewProfile::Balanced,PreviewProfile::Aesthetic].into_iter().enumerate(){
        let x=left+i as i32*30;
        if profile==mode{
            ok &= paint(RECT{left:x+2,top:3,right:x+28,bottom:bar-3},0x996b3c);
        }
        let key=["1","2","3"][i];
        ok &= label(key,RECT{left:x,top:0,right:x+30,bottom:bar},DT_CENTER);
    }
    SetTextColor(dc,old_color);
    if old_mode!=0{SetBkMode(dc,old_mode);}
    ok
}

fn presenter_tiles(width:u32,height:u32)->Vec<[f32;4]>{
    if frame_layout(width,height).is_none(){return Vec::new();}
    let bar=presenter_menu_height(width,height) as f32;
    let body=height as f32-bar;
    let size=44.0_f32.min(((width as f32-32.0)/6.0-6.0)/1.28)
        .min((body-16.0)/1.28);
    if size<20.0{return Vec::new();}
    let stride=size*1.28+6.0;
    let first=(width as f32-stride*6.0)*0.5+stride*0.5;
    (0..6).map(|i|[first+i as f32*stride-size*0.5,
        bar+(body-size)*0.5,size,size]).collect()
}
fn presenter_hit(w:u32,h:u32,x:i32,y:i32)->Option<usize>{
    // Keep hit targets independent of magnification to avoid hover jitter.
    presenter_tiles(w,h).iter().position(|&[l,t,a,b]|
        (x as f32)>=l-a*0.14 && (x as f32)<l+a*1.14 &&
        (y as f32)>=t-b*0.14 && (y as f32)<t+b*1.14)
}
// Original synthetic glyphs on a 16x16 grid; no app enumeration, icon
// extraction, external assets or launching real programs in the preview.
const PRESENTER_GLYPHS: [[u16;16];6] = [
    // Files
    [0,0,0x3e00,0x7f00,0x7ffe,0x7ffe,0x4002,0x4002,0x4002,0x4002,0x4002,0x4002,0x7ffe,0,0,0],
    // Browser
    [0,0x07e0,0x1818,0x2424,0x4422,0x4822,0x5042,0x67c6,0x63e6,0x420a,0x4412,0x2424,0x1818,0x07e0,0,0],
    // Terminal
    [0,0,0x7ffe,0x4002,0x4002,0x5002,0x4802,0x4402,0x4802,0x5032,0x4032,0x4002,0x7ffe,0,0,0],
    // Music
    [0,0,0x07f0,0x0410,0x07f0,0x0410,0x0410,0x0410,0x1c70,0x3cf0,0x3cf0,0x1870,0,0,0,0],
    // Calendar
    [0,0x1010,0x1010,0x7ffe,0x4002,0x7ffe,0x4002,0x4992,0x4992,0x4002,0x4992,0x4992,0x4002,0x7ffe,0,0],
    // Settings
    [0,0x0180,0x0db0,0x1ff8,0x3e7c,0x360c,0x6406,0x6406,0x6406,0x360c,0x3e7c,0x1ff8,0x0db0,0x0180,0,0],
];

unsafe fn paint_presenter_glyph(dc:windows_sys::Win32::Graphics::Gdi::HDC,index:usize,bounds:windows_sys::Win32::Foundation::RECT)->bool {
    use windows_sys::Win32::{Foundation::RECT,Graphics::Gdi::*};
    let Some(rows)=PRESENTER_GLYPHS.get(index)else{return false;};
    let cell=((bounds.right-bounds.left).min(bounds.bottom-bounds.top)*3/5/16).max(1);
    let x=bounds.left+(bounds.right-bounds.left-16*cell)/2;
    let y=bounds.top+(bounds.bottom-bounds.top-16*cell)/2;
    let brush=CreateSolidBrush(0xffffff);
    if brush.is_null(){return false;}
    let mut ok=true;
    for (row,bits) in rows.iter().copied().enumerate(){
        let mut col=0;
        while col<16 {
            if bits & (1u16<<(15-col))==0 {col+=1;continue;}
            let start=col;
            while col<16 && bits & (1u16<<(15-col))!=0 {col+=1;}
            let rect=RECT{left:x+start*cell,top:y+row as i32*cell,
                right:x+col*cell,bottom:y+(row as i32+1)*cell};
            ok &= FillRect(dc,&rect,brush)!=0;
        }
    }
    DeleteObject(brush);
    ok
}

unsafe fn paint_presenter_tiles(dc:windows_sys::Win32::Graphics::Gdi::HDC,width:u32,height:u32,levels:[u8;6],background:bool,profile:PreviewProfile,controls:PreviewControls)->bool{
    use windows_sys::Win32::{Foundation::RECT,Graphics::Gdi::*};
    if dc.is_null()||frame_layout(width,height).is_none(){return false;}
    let paint=|r:RECT,c:u32|->bool{
        let brush=CreateSolidBrush(c);
        if brush.is_null(){return false;}
        let ok=FillRect(dc,&r,brush)!=0;
        DeleteObject(brush);
        ok
    };
    let mut ok=!background||paint(RECT{left:0,top:0,right:width as i32,bottom:height as i32},0x302820);
    if controls.open && presenter_menu_height(width,height)>0 {
        ok &= paint_presenter_controls(dc,width,height,profile,controls);
        return paint_presenter_menu(dc,width,height,profile,controls) && ok;
    }
    for (i,[x,y,w,h]) in presenter_tiles(width,height).into_iter().enumerate(){
        let level=levels[i].min(100) as f32/100.0;
        let scale=1.0+0.28*level;
        let (cx,cy)=(x+w*0.5,y+h*0.5);
        let (l,t,r,b)=((cx-w*scale*0.5).floor() as i32,(cy-h*scale*0.5).floor() as i32,
            (cx+w*scale*0.5).ceil() as i32,(cy+h*scale*0.5).ceil() as i32);
        let base=[0xf2a263u32,0xdcc5aa,0x9acb57,0xce8ba1,0xe1c5f2,0x89aade][i];
        let color=super::mix(base,0xffffff,0.25*level);
        // Rounded tile using only private GDI objects; restore selected objects.
        let brush=CreateSolidBrush(color);
        if brush.is_null(){return false;}
        let old_brush=SelectObject(dc,brush);
        let old_pen=SelectObject(dc,GetStockObject(NULL_PEN));
        if old_brush.is_null()||old_pen.is_null(){
            if !old_brush.is_null(){SelectObject(dc,old_brush);}
            if !old_pen.is_null(){SelectObject(dc,old_pen);}
            DeleteObject(brush);
            return false;
        }
        ok &= RoundRect(dc,l,t,r,b,12,12)!=0;
        SelectObject(dc,old_pen);
        SelectObject(dc,old_brush);
        DeleteObject(brush);
        ok &= paint_presenter_glyph(dc,i,RECT{left:l,top:t,right:r,bottom:b});
    }
    ok &= paint_presenter_menu(dc,width,height,profile,controls);
    ok
}

#[cfg(test)]
mod presenter_geometry_tests{
    use super::*;
    #[test]
    fn synthetic_icons_are_nonempty_and_distinct(){
        for (i,glyph) in PRESENTER_GLYPHS.iter().enumerate(){
            assert!(glyph.iter().any(|&row|row!=0));
            assert!(glyph.iter().all(|row|row & 0x8001==0));
            for other in &PRESENTER_GLYPHS[..i]{assert_ne!(glyph,other);}
        }
    }
    #[test]
    fn control_center_geometry_and_policy(){
        for (w,h) in [(320,100),(560,180),(1600,400)]{
            assert_eq!(presenter_control_hit(w,h,w as i32-120,14,false),Some(PreviewControl::Panel));
            for (i,[l,t,r,b]) in presenter_control_rows(w,h).unwrap().into_iter().enumerate(){
                assert!(l>=0 && t>=PREVIEW_MENU_H as i32 && r<=w as i32 && b<=h as i32);
                let (x,y)=((l+r)/2,(t+b)/2);
                assert_eq!(presenter_control_hit(w,h,x,y,false),None);
                assert_eq!(presenter_control_hit(w,h,x,y,true),Some(if i==0{PreviewControl::Motion}else{PreviewControl::Glass}));
            }
        }
        let mut c=PreviewControls::default();
        assert!(c.glass(PreviewProfile::Aesthetic));
        assert!(!c.toggle(PreviewControl::Glass,PreviewProfile::Performance));
        assert!(c.toggle(PreviewControl::Glass,PreviewProfile::Aesthetic));
        assert!(!c.glass(PreviewProfile::Aesthetic));
        assert!(c.toggle(PreviewControl::Motion,PreviewProfile::Aesthetic));
        assert_eq!(c.zoom(PreviewProfile::Aesthetic),0.0);
    }
    #[test]
    fn profile_buttons_respect_menu_bounds(){
        for (w,h) in [(320,100),(560,180),(1600,400)]{
            let left=w as i32-98;
            for (i,profile) in [PreviewProfile::Performance,PreviewProfile::Balanced,PreviewProfile::Aesthetic].into_iter().enumerate(){
                assert_eq!(presenter_profile_hit(w,h,left+15+i as i32*30,14),Some(profile));
            }
            assert_eq!(presenter_profile_hit(w,h,left+15,28),None);
            assert_eq!(presenter_profile_hit(w,h,left-1,14),None);
        }
        assert_eq!(presenter_profile_hit(432,72,350,14),None);
    }
    #[test]
    fn preview_slots_reserve_zoom_headroom(){
        for (w,h) in [(320,100),(432,72),(560,180),(1600,400)]{
            let tiles=presenter_tiles(w,h);
            assert_eq!(tiles.len(),6);
            for (i,&[x,y,a,b]) in tiles.iter().enumerate(){
                assert!(x-a*0.14>=0.0 && y-b*0.14>=presenter_menu_height(w,h) as f32);
                assert!(x+a*1.14<=w as f32 && y+b*1.14<=h as f32);
                assert_eq!(presenter_hit(w,h,(x+a/2.0) as i32,(y+b/2.0) as i32),Some(i));
                if i+1<tiles.len(){assert!(x+a*1.14<tiles[i+1][0]-tiles[i+1][2]*0.14);}
            }
        }
        assert!(presenter_tiles(16,16).is_empty());
        assert_eq!(presenter_hit(560,180,-1,-1),None);
    }
}

// Profiles are local to this diagnostic; they never change the live shell.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum PreviewProfile { Performance, Balanced, Aesthetic }
impl PreviewProfile {
    fn name(self)->&'static str {
        match self {Self::Performance=>"Performance",Self::Balanced=>"Balanced",Self::Aesthetic=>"Aesthetic"}
    }
    fn from_key(key:usize)->Option<Self>{
        match key {0x31=>Some(Self::Performance),0x32=>Some(Self::Balanced),0x33=>Some(Self::Aesthetic),_=>None}
    }
    fn zoom_factor(self)->f32{
        match self {Self::Performance=>0.0,Self::Balanced=>0.5,Self::Aesthetic=>1.0}
    }
    fn glass(self)->bool{self==Self::Aesthetic}
    fn gpu(self)->bool{self!=Self::Performance}
}

#[cfg(test)]
mod preview_profile_tests{
    use super::*;
    #[test]
    fn profile_controls_are_explicit_and_bounded(){
        assert_eq!(PreviewProfile::from_key(0x31),Some(PreviewProfile::Performance));
        assert_eq!(PreviewProfile::from_key(0x32),Some(PreviewProfile::Balanced));
        assert_eq!(PreviewProfile::from_key(0x33),Some(PreviewProfile::Aesthetic));
        assert_eq!(PreviewProfile::from_key(0x34),None);
        assert!(!PreviewProfile::Performance.gpu());
        assert!(!PreviewProfile::Balanced.glass());
        assert!(PreviewProfile::Aesthetic.glass());
        assert_eq!(PreviewProfile::Balanced.zoom_factor(),0.5);
    }
    #[test]
    fn profile_change_resets_private_animation(){
        let mut h=PresenterHarness::new(true);
        h.hover=Some(2);
        assert_eq!(h.targets()[2],1.0);
        assert!(h.set_profile(PreviewProfile::Balanced));
        assert_eq!(h.targets()[2],0.5);
        assert!(h.set_profile(PreviewProfile::Performance));
        assert_eq!(h.targets(),[0.0;6]);
        assert_eq!(h.levels(),[0;6]);
        assert!(!h.animating);
        assert!(!h.set_profile(PreviewProfile::Performance));
    }
}

// Bounded in-memory diagnostics for this private window. No telemetry,
// file output, desktop sampling, or additional periodic timer.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
struct PreviewMetrics{
    updates:u64,
    elapsed_us:u64,
    max_us:u64,
    ticks:u64,
    rebuilds:u64,
    cache_hits:u64,
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
struct PreviewRates{updates:u64,ticks:u64,rebuilds:u64}
impl PreviewMetrics{
    fn record_update(&mut self,elapsed:std::time::Duration){
        let us=elapsed.as_micros().min(u64::MAX as u128) as u64;
        self.updates=self.updates.saturating_add(1);
        self.elapsed_us=self.elapsed_us.saturating_add(us);
        self.max_us=self.max_us.max(us);
    }
    fn mean_us(self)->u64{self.elapsed_us.checked_div(self.updates).unwrap_or(0)}
    fn rates(self,previous:Self,interval:std::time::Duration)->PreviewRates{
        let millis=interval.as_millis().max(1);
        let rate=|a:u64,b:u64|((a.saturating_sub(b) as u128*1000)/millis).min(u64::MAX as u128) as u64;
        PreviewRates{updates:rate(self.updates,previous.updates),ticks:rate(self.ticks,previous.ticks),rebuilds:rate(self.rebuilds,previous.rebuilds)}
    }
}
#[cfg(test)]
mod preview_metrics_tests{
    use super::*;
    use std::time::Duration;
    #[test]
    fn tracks_wall_time_and_interval_rates(){
        let mut m=PreviewMetrics::default();
        assert_eq!(m.mean_us(),0);
        m.record_update(Duration::from_micros(100));
        m.record_update(Duration::from_micros(300));
        m.ticks=6;m.rebuilds=1;
        assert_eq!(m.mean_us(),200);
        assert_eq!(m.max_us,300);
        assert_eq!(m.rates(PreviewMetrics::default(),Duration::from_millis(500)),PreviewRates{updates:4,ticks:12,rebuilds:2});
        assert_eq!(m.rates(m,Duration::from_secs(1)),PreviewRates::default());
    }
    #[test]
    fn counters_are_saturating_and_reset_safe(){
        let mut m=PreviewMetrics{updates:u64::MAX,elapsed_us:u64::MAX,..Default::default()};
        m.record_update(Duration::from_secs(1));
        assert_eq!(m.updates,u64::MAX);
        assert_eq!(m.elapsed_us,u64::MAX);
        assert_eq!(PreviewMetrics::default().rates(m,Duration::ZERO),PreviewRates::default());
    }
}

struct PresenterHarness {
    frame:Option<super::FrameBuffer>,
    backend:Option<(Sample,PixelPresenter)>,
    try_gpu:bool,
    hover:Option<usize>,
    motion:[super::visual::Spring;6],
    painted_motion:[u8;6],
    last_tick:std::time::Instant,
    animating:bool,
    totals:UploadTotals,
    metrics:PreviewMetrics,
    last_metrics:PreviewMetrics,
    rates:PreviewRates,
    sample_at:std::time::Instant,
    last_title:String,
    profile:PreviewProfile,
    controls:PreviewControls,
    dirty:bool,
    glass_cache:Option<Vec<u8>>,
}
impl PresenterHarness {
    fn new(glass:bool)->Self{Self{frame:None,backend:None,try_gpu:true,hover:None,motion:[super::visual::Spring::default();6],painted_motion:[0;6],last_tick:std::time::Instant::now(),animating:false,totals:UploadTotals::default(),metrics:PreviewMetrics::default(),last_metrics:PreviewMetrics::default(),rates:PreviewRates::default(),sample_at:std::time::Instant::now(),last_title:String::new(),profile:if glass{PreviewProfile::Aesthetic}else{PreviewProfile::Balanced},controls:PreviewControls::default(),dirty:true,glass_cache:None}}
    fn set_profile(&mut self,profile:PreviewProfile)->bool{
        if self.profile==profile{return false;}
        self.profile=profile;
        self.reset_metrics();
        self.frame=None;
        self.glass_cache=None;
        self.motion=[super::visual::Spring::default();6];
        self.painted_motion=[0;6];
        self.animating=false;
        if !profile.gpu(){self.backend=None;}
        true
    }
    fn reset_metrics(&mut self){
        self.metrics=PreviewMetrics::default();
        self.last_metrics=self.metrics;
        self.rates=PreviewRates::default();
        self.totals=UploadTotals::default();
        self.sample_at=std::time::Instant::now();
    }
    fn sample_metrics(&mut self){
        let now=std::time::Instant::now();
        self.rates=self.metrics.rates(self.last_metrics,now.duration_since(self.sample_at));
        self.last_metrics=self.metrics;
        self.sample_at=now;
    }
    fn control(&mut self,action:PreviewControl)->bool{
        let previous_glass=self.controls.glass(self.profile);
        if !self.controls.toggle(action,self.profile){return false;}
        self.dirty=true;
        self.hover=None;
        self.motion=[super::visual::Spring::default();6];
        self.animating=false;
        if previous_glass!=self.controls.glass(self.profile){self.frame=None;self.glass_cache=None;}
        true
    }
    fn set_hover(&mut self,w:u32,h:u32,x:i32,y:i32)->bool{
        let next=if self.controls.open{None}else{presenter_hit(w,h,x,y)};
        if next==self.hover{return false;}
        self.hover=next;true
    }
    fn targets(&self)->[f32;6]{
        std::array::from_fn(|i|match self.hover {
            Some(j)=>super::visual::dock_zoom(
                (i==j) as u8 as f32,
                (i.abs_diff(j)==1) as u8 as f32,
                (i.abs_diff(j)==2) as u8 as f32)/0.28*self.controls.zoom(self.profile),
            None=>0.0,
        })
    }
    fn levels(&self)->[u8;6]{
        std::array::from_fn(|i|(self.motion[i].value()*100.0).round() as u8)
    }
    fn tick(&mut self)->(bool,bool){
        self.metrics.ticks=self.metrics.ticks.saturating_add(1);
        let now=std::time::Instant::now();
        let dt=now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick=now;
        let before=self.levels();
        let targets=self.targets();
        for (spring,target) in self.motion.iter_mut().zip(targets){spring.step(target,dt);}
        let active=self.motion.iter().zip(targets).any(|(s,t)|!s.settled(t));
        self.animating=active;
        (before!=self.levels(),active)
    }
    fn fallback(&mut self){
        self.backend=None;
        self.try_gpu=false;
    }
    unsafe fn update(&mut self,hw:windows_sys::Win32::Foundation::HWND,dc:windows_sys::Win32::Graphics::Gdi::HDC,w:i32,h:i32){
        use windows_sys::Win32::Graphics::Gdi::*;
        if frame_layout(w as u32,h as u32).is_none(){self.fallback();self.frame=None;return;}
        let resized=!self.frame.as_ref().is_some_and(|f|f.matches(w,h,true));
        if resized {
            self.frame=None;
            self.frame=super::FrameBuffer::new(dc,w,h,true);
            self.glass_cache=if self.controls.glass(self.profile){super::refraction::scene(w as u32,h as u32,1.0)}else{None};
        }
        let levels=self.levels();
        let profile=self.profile;
        let controls=self.controls;
        let changed=resized || self.dirty || self.painted_motion!=levels;
        if changed {
            self.metrics.rebuilds=self.metrics.rebuilds.saturating_add(1);
            self.dirty=false;
            self.painted_motion=levels;
            let background=self.glass_cache.as_ref();
            let ok=self.frame.as_mut().is_some_and(|f|{
                let copied=background.is_some_and(|pixels|f.copy_bgrx(pixels));
                paint_presenter_tiles(f.dc,w as u32,h as u32,levels,!copied,profile,controls)
            });
            if !ok{
                self.frame=None;
                self.fallback();
            }
        }else{
            self.metrics.cache_hits=self.metrics.cache_hits.saturating_add(1);
        }
        if self.backend.as_ref().is_some_and(|(sample,_)|sample.gpu._d3d.GetDeviceRemovedReason().is_err()){
            self.fallback();
        }
        if self.try_gpu && self.profile.gpu() {
            // The private frame is only written on a rebuild. After the
            // device health check, a retained visual needs no GDI flush,
            // pixel readback or damage scan until the next rebuild.
            if !changed && self.backend.is_some() {
                self.totals.record(w as u32,h as u32,Damage::None);
                return;
            }
            let result=(||->Result<Damage>{
                let pixels=self.frame.as_mut().and_then(|f|f.bgrx()).ok_or_else(||Error::from_hresult(E_FAIL))?;
                if let Some((sample,presenter))=self.backend.as_mut(){
                    let visual=sample.content.as_ref().ok_or_else(||Error::from_hresult(E_FAIL))?;
                    presenter.present(&sample.gpu,visual,w as u32,h as u32,pixels)
                }else{
                    let gpu=Gpu::try_new()?;
                    let presenter=PixelPresenter::new(&gpu,w as u32,h as u32,pixels,true)?;
                    let sample=gpu.attach_surface(HWND(hw),presenter.surface.clone(),false)?;
                    self.backend=Some((sample,presenter));
                    Ok(Damage::Full)
                }
            })();
            match result{Ok(damage)=>self.totals.record(w as u32,h as u32,damage),Err(_)=>self.fallback()};
        }
        // Only the private GDI content is rendered on fallback. No foreign
        // HWND or shell state is accessed. A failed allocation draws directly.
        if self.backend.is_none(){
            if let Some(frame)=self.frame.as_ref(){
                if BitBlt(dc,0,0,w,h,frame.dc,0,0,SRCCOPY)!=0{return;}
            }
            let _=paint_presenter_tiles(dc,w as u32,h as u32,levels,true,profile,controls);
        }
    }
}


 // Explicit controlled workload, separate from the normal shell and the
 // restricted alpha-preview entry point. Each profile uses a fresh process.
#[cfg(not(feature="alpha-preview-only"))]
mod benchmark {
    use super::{PresenterHarness,PreviewProfile};
    use std::{io::{self,Write},path::Path,ptr::{null,null_mut},time::{Duration,Instant}};
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::{
        IDXGIDevice,IDXGIAdapter3,DXGI_QUERY_VIDEO_MEMORY_INFO,
        DXGI_MEMORY_SEGMENT_GROUP_LOCAL,DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
    };
    use windows_sys::Win32::{
        Foundation::{HWND,FILETIME,LRESULT,WPARAM,LPARAM},
        Graphics::Gdi::{HDC,GetDC,ReleaseDC,BeginPaint,EndPaint,PAINTSTRUCT},
        System::{LibraryLoader::GetModuleHandleW,Threading::{GetCurrentProcess,GetProcessTimes},
            ProcessStatus::{K32GetProcessMemoryInfo,PROCESS_MEMORY_COUNTERS}},
        UI::WindowsAndMessaging::*,
    };
    const WIDTH:i32=900;
    const HEIGHT:i32=220;
    const FRAMES:usize=120;
    const FRAME_US:u64=16_667;

    struct Window { hwnd:HWND,dc:HDC }
    impl Drop for Window {
        fn drop(&mut self){unsafe{
            ReleaseDC(self.hwnd,self.dc);
            if IsWindow(self.hwnd)!=0 {DestroyWindow(self.hwnd);}
        }}
    }
    unsafe extern "system" fn proc(h:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
        if msg==WM_PAINT {
            let mut ps:PAINTSTRUCT=std::mem::zeroed();
            BeginPaint(h,&mut ps);EndPaint(h,&ps);
            return 0;
        }
        DefWindowProcW(h,msg,w,l)
    }
    fn open_window()->io::Result<Window>{unsafe{
        let name:Vec<u16>="ArctaRustBenchmark".encode_utf16().chain([0]).collect();
        let instance=GetModuleHandleW(null());
        let wc=WNDCLASSW{lpfnWndProc:Some(proc),hInstance:instance,lpszClassName:name.as_ptr(),..std::mem::zeroed()};
        if RegisterClassW(&wc)==0{return Err(io::Error::last_os_error());}
        let h=CreateWindowExW(WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,name.as_ptr(),name.as_ptr(),
            WS_POPUP,32,32,WIDTH,HEIGHT,null_mut(),null_mut(),instance,null());
        if h.is_null(){return Err(io::Error::last_os_error());}
        let dc=GetDC(h);
        if dc.is_null(){DestroyWindow(h);return Err(io::Error::last_os_error());}
        ShowWindow(h,SW_SHOWNOACTIVATE);
        Ok(Window{hwnd:h,dc})
    }}
    fn pump(h:HWND)->io::Result<()>{unsafe{
        let mut msg:MSG=std::mem::zeroed();
        for _ in 0..32 {
            if PeekMessageW(&mut msg,h,0,0,PM_REMOVE)==0{break;}
            if msg.message==WM_QUIT{return Err(io::Error::other("benchmark closed"));}
            TranslateMessage(&msg);DispatchMessageW(&msg);
        }
        if IsWindow(h)==0{return Err(io::Error::other("benchmark closed"));}
        Ok(())
    }}
    fn cpu_100ns()->Option<u64>{unsafe{
        let mut creation:FILETIME=std::mem::zeroed();
        let mut exit=creation;
        let mut kernel=creation;
        let mut user=creation;
        if GetProcessTimes(GetCurrentProcess(),&mut creation,&mut exit,&mut kernel,&mut user)==0{return None;}
        let ticks=|f:FILETIME|((f.dwHighDateTime as u64)<<32)|f.dwLowDateTime as u64;
        Some(ticks(kernel).saturating_add(ticks(user)))
    }}
    fn working_set()->Option<u64>{unsafe{
        let size=std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut info:PROCESS_MEMORY_COUNTERS=std::mem::zeroed();
        info.cb=size;
        if K32GetProcessMemoryInfo(GetCurrentProcess(),&mut info,size)==0{return None;}
        Some(info.WorkingSetSize as u64)
    }}
    fn gpu_memory(state:&PresenterHarness)->(Option<u64>,Option<u64>){unsafe{
        let Some((sample,_))=&state.backend else{return (None,None)};
        let Some(adapter)=sample.gpu._d3d.cast::<IDXGIDevice>().ok()
            .and_then(|dev|dev.GetAdapter().ok())
            .and_then(|adapter|adapter.cast::<IDXGIAdapter3>().ok()) else{return (None,None)};
        let query=|group|{
            let mut info=DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter.QueryVideoMemoryInfo(0,group,&mut info).ok().map(|_|info.CurrentUsage)
        };
        (query(DXGI_MEMORY_SEGMENT_GROUP_LOCAL),query(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL))
    }}
    #[derive(Default)]
    struct Peaks { ram:Option<u64>,local:Option<u64>,nonlocal:Option<u64> }
    impl Peaks{
        fn sample(&mut self,state:&PresenterHarness){
            self.ram=self.ram.max(working_set());
            let (local,nonlocal)=gpu_memory(state);
            self.local=self.local.max(local);
            self.nonlocal=self.nonlocal.max(nonlocal);
        }
    }
    fn value(v:Option<u64>)->String{v.map(|n|n.to_string()).unwrap_or_default()}
    fn p95(samples:&mut [u64])->u64{
        if samples.is_empty(){return 0;}
        samples.sort_unstable();
        samples[(samples.len()*95).div_ceil(100)-1]
    }
    fn update(state:&mut PresenterHarness,window:&Window,hover:Option<usize>)->io::Result<u64>{
        pump(window.hwnd)?;
        let start=Instant::now();
        state.hover=hover;
        let targets=state.targets();
        for (spring,target) in state.motion.iter_mut().zip(targets){spring.step(target,FRAME_US as f32/1_000_000.0);}
        unsafe{state.update(window.hwnd,window.dc,WIDTH,HEIGHT);}
        Ok(start.elapsed().as_micros() as u64)
    }
    fn wait_until(deadline:Instant){
        if let Some(remaining)=deadline.checked_duration_since(Instant::now()){
            std::thread::sleep(remaining);
        }
    }
    // Diagnostic scheduling delay, not display presentation latency.
    fn lateness_us(deadline:Instant,actual:Instant)->u64{
        actual.saturating_duration_since(deadline).as_micros().min(u64::MAX as u128) as u64
    }
    fn scenario(state:&mut PresenterHarness,window:&Window,hover:bool)->io::Result<String>{
        state.reset_metrics();
        let start=Instant::now();
        let cpu_start=cpu_100ns();
        let mut peaks=Peaks::default();
        peaks.sample(state);
        let mut samples=[0u64;FRAMES];
        let mut over_budget=0;
        let mut late=[0u64;FRAMES];
        let mut gpu_updates=0usize;
        let mut gdi_updates=0usize;
        for (i,sample) in samples.iter_mut().enumerate(){
            // Every profile gets the identical input and update cadence.
            late[i]=lateness_us(start+Duration::from_micros(i as u64*FRAME_US),Instant::now());
            *sample=update(state,window,if hover{Some((i/15)%6)}else{None})?;
            if state.backend.is_some(){gpu_updates+=1;}else{gdi_updates+=1;}
            if *sample>FRAME_US{over_budget+=1;}
            if i%30==29 {peaks.sample(state);}
            wait_until(start+Duration::from_micros((i as u64+1)*FRAME_US));
        }
        let elapsed=start.elapsed().as_micros();
        let cpu=cpu_start.zip(cpu_100ns()).map(|(a,b)|b.saturating_sub(a)/10);
        let backend=if state.backend.is_some(){"GPU"}else if state.profile.gpu(){"GDI-fallback"}else{"GDI"};
        let mean=samples.iter().sum::<u64>()/FRAMES as u64;
        let max=samples.iter().copied().max().unwrap_or(0);
        let percentile=p95(&mut samples);
        let totals=state.totals;
        let late_p95=p95(&mut late);
        Ok(format!("{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            state.profile.name(),if hover{"scripted-hover"}else{"steady-check"},backend,
            WIDTH,HEIGHT,FRAMES,elapsed,mean,percentile,max,over_budget,value(cpu),
            value(peaks.ram),value(peaks.local),value(peaks.nonlocal),state.metrics.rebuilds,
            state.metrics.cache_hits,totals.full,totals.partial,totals.skipped,totals.bytes,
            late_p95,gpu_updates,gdi_updates))
    }
    pub(crate) fn run(profile:&str,output:&Path)->io::Result<()> {
        let profile=match profile.to_ascii_lowercase().as_str(){
            "performance"=>PreviewProfile::Performance,"balanced"=>PreviewProfile::Balanced,
            "aesthetic"=>PreviewProfile::Aesthetic,
            _=>return Err(io::Error::new(io::ErrorKind::InvalidInput,"invalid benchmark profile")),
        };
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(output)?;
        let window=open_window()?;
        let mut state=PresenterHarness::new(profile.glass());
        state.set_profile(profile);
        // Device initialization, initial raster and composition warm-up are
        // excluded; each scenario measures steady-state update calls.
        let warmup=Instant::now();
        for i in 0..30{
            update(&mut state,&window,None)?;
            wait_until(warmup+Duration::from_micros((i+1)*FRAME_US));
        }
        let steady=scenario(&mut state,&window,false)?;
        let hover=scenario(&mut state,&window,true)?;
        file.write_all(b"profile,scenario,backend,width,height,updates,elapsed_us,mean_update_us,p95_update_us,max_update_us,updates_over_16667us,process_cpu_us,sampled_peak_working_set_bytes,sampled_peak_gpu_local_bytes,sampled_peak_gpu_nonlocal_bytes,rebuilds,cache_hits,full_uploads,partial_uploads,skipped_uploads,upload_bytes,p95_schedule_lateness_us,gpu_backend_updates,gdi_backend_updates\n")?;
        file.write_all(steady.as_bytes())?;
        file.write_all(hover.as_bytes())?;
        file.flush()
    }
    #[cfg(test)]
    mod tests{
        use super::*;
        #[test]
        fn scheduling_lateness_is_nonnegative(){
            let start=Instant::now();
            let end=start+Duration::from_micros(250);
            assert_eq!(lateness_us(start,end),250);
            assert_eq!(lateness_us(end,start),0);
        }
        #[test]
        fn percentiles_are_nearest_rank(){
            assert_eq!(p95(&mut []),0);
            let mut values=std::array::from_fn::<_,100,_>(|i|100-i as u64);
            assert_eq!(p95(&mut values),95);
            assert_eq!(p95(&mut [99]),99);
        }
    }
}
#[cfg(not(feature="alpha-preview-only"))]
pub(super) use benchmark::run as run_benchmark;

pub(super) fn presenter_preview(glass:bool){
    use windows_sys::Win32::{Foundation::*,Graphics::Gdi::*,System::LibraryLoader::GetModuleHandleW,UI::WindowsAndMessaging::*};
    use std::{cell::RefCell,ptr::{null,null_mut}};
    thread_local!{
        static HARNESS:RefCell<Option<PresenterHarness>>=const{RefCell::new(None)};
    }
    fn refresh_title(h:HWND){
        let next=HARNESS.with_borrow_mut(|slot|{
            let state=slot.as_mut()?;
            let backend=if state.backend.is_some(){"GPU"}else{"GDI"};
            let name=format!("ArctaRust | {} {} | {}/s update, {}/s tick, {}/s rebuild | {:.2}/{:.2} ms avg/max | {} KiB | R reset",
                state.profile.name(),backend,state.rates.updates,state.rates.ticks,state.rates.rebuilds,
                state.metrics.mean_us() as f64/1000.0,state.metrics.max_us as f64/1000.0,state.totals.bytes/1024);
            if state.last_title==name{return None;}
            state.last_title=name.clone();
            Some(name)
        });
        if let Some(name)=next{
            let text:Vec<u16>=name.encode_utf16().chain([0]).collect();
            unsafe{SetWindowTextW(h,text.as_ptr());}
        }
    }
    // Only the private preview HWND gets animation ticks. The one-second
    // health timer remains independent; no frame timer runs once settled.
    fn start_motion(h:HWND){
        HARNESS.with_borrow_mut(|slot|{
            if let Some(state)=slot.as_mut(){
                if !state.animating && state.controls.zoom(state.profile)>0.0{
                    state.last_tick=std::time::Instant::now();
                    state.animating=unsafe{SetTimer(h,2,16,None)}!=0;
                    if !state.animating{
                        let targets=state.targets();
                        for (s,t) in state.motion.iter_mut().zip(targets){s.step(t,0.25);}
                        unsafe{InvalidateRect(h,null(),0);}
                    }
                }
            }
        });
    }
    fn apply_profile(h:HWND,profile:PreviewProfile){
        let changed=HARNESS.with_borrow_mut(|slot|slot.as_mut().is_some_and(|state|state.set_profile(profile)));
        if changed{
            unsafe{KillTimer(h,2);}
            start_motion(h);
            unsafe{InvalidateRect(h,null(),0);}
            refresh_title(h);
        }
    }
    fn apply_control(h:HWND,action:PreviewControl){
        let changed=HARNESS.with_borrow_mut(|slot|slot.as_mut().is_some_and(|state|state.control(action)));
        if changed{
            unsafe{KillTimer(h,2);InvalidateRect(h,null(),0);}
        }
    }
    unsafe extern "system" fn proc(h:windows_sys::Win32::Foundation::HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
        match msg{
            WM_GETMINMAXINFO=>{
                let info=&mut *(l as *mut MINMAXINFO);
                info.ptMinTrackSize=windows_sys::Win32::Foundation::POINT{x:340,y:120};
                info.ptMaxTrackSize=windows_sys::Win32::Foundation::POINT{x:1600,y:400};
                0
            }
            WM_SIZE=>{InvalidateRect(h,null(),0);0}
            WM_ERASEBKGND=>1,
            WM_PAINT=>{
                let mut ps:PAINTSTRUCT=std::mem::zeroed();
                let dc=BeginPaint(h,&mut ps);
                let mut rc:RECT=std::mem::zeroed();
                GetClientRect(h,&mut rc);
                let state=HARNESS.take();
                if let Some(mut state)=state{
                    let was_gpu=state.backend.is_some();
                    if !dc.is_null() && rc.right>0 && rc.bottom>0{
                        let began=std::time::Instant::now();
                        state.update(h,dc,rc.right,rc.bottom);
                        state.metrics.record_update(began.elapsed());
                    }
                    let gpu=state.backend.is_some();
                    EndPaint(h,&ps);
                    HARNESS.set(Some(state));
                    if was_gpu!=gpu {refresh_title(h);}
                }else{EndPaint(h,&ps);}
                0
            }
            WM_MOUSEMOVE=>{
                let mut rc:RECT=std::mem::zeroed();GetClientRect(h,&mut rc);
                let x=(l&0xffff) as i16 as i32;let y=((l>>16)&0xffff) as i16 as i32;
                if HARNESS.with_borrow_mut(|slot|slot.as_mut().is_some_and(|state|state.set_hover(rc.right.max(0) as u32,rc.bottom.max(0) as u32,x,y))){start_motion(h);}
                0
            }
            WM_TIMER if w==1=>{
                let mut rc:RECT=std::mem::zeroed();GetClientRect(h,&mut rc);
                let mut pt:windows_sys::Win32::Foundation::POINT=std::mem::zeroed();
                let cursor=GetCursorPos(&mut pt)!=0 && ScreenToClient(h,&mut pt)!=0;
                let changed=HARNESS.with_borrow_mut(|slot|slot.as_mut().is_some_and(|state|state.set_hover(rc.right.max(0) as u32,rc.bottom.max(0) as u32,if cursor{pt.x}else{-1},if cursor{pt.y}else{-1})));
                if changed{start_motion(h);}
                let failed=HARNESS.with_borrow_mut(|slot|{
                    let Some(state)=slot.as_mut()else{return false};
                    if state.backend.as_ref().is_some_and(|(sample,_)|sample.gpu._d3d.GetDeviceRemovedReason().is_err()){
                        state.fallback();true
                    }else{false}
                });
                if failed{InvalidateRect(h,null(),0);}
                HARNESS.with_borrow_mut(|slot|{if let Some(state)=slot.as_mut(){state.sample_metrics();}});
                refresh_title(h);
                0
            }
            WM_TIMER if w==2=>{
                let (changed,active)=HARNESS.with_borrow_mut(|slot|slot.as_mut().map_or((false,false),|state|state.tick()));
                if changed{InvalidateRect(h,null(),0);}
                if !active{KillTimer(h,2);}
                0
            }
            WM_LBUTTONUP=>{
                let mut rc:RECT=std::mem::zeroed();GetClientRect(h,&mut rc);
                let x=(l&0xffff) as i16 as i32;let y=((l>>16)&0xffff) as i16 as i32;
                let (width,height)=(rc.right.max(0) as u32,rc.bottom.max(0) as u32);
                let open=HARNESS.with_borrow(|slot|slot.as_ref().is_some_and(|state|state.controls.open));
                if let Some(action)=presenter_control_hit(width,height,x,y,open){apply_control(h,action);}
                else if let Some(profile)=presenter_profile_hit(width,height,x,y){apply_profile(h,profile);}
                0
            }
            WM_KEYDOWN if PreviewProfile::from_key(w).is_some()=>{
                apply_profile(h,PreviewProfile::from_key(w).unwrap());
                0
            }
            WM_KEYDOWN if w==0x52=>{
                HARNESS.with_borrow_mut(|slot|{if let Some(state)=slot.as_mut(){state.reset_metrics();}});
                refresh_title(h);0
            }
            WM_KEYDOWN if w==0x43=>{apply_control(h,PreviewControl::Panel);0}
            WM_KEYDOWN if w==0x46=>{
                HARNESS.with_borrow_mut(|slot|{if let Some(state)=slot.as_mut(){state.fallback();}});
                refresh_title(h);
                InvalidateRect(h,null(),0);
                0
            }
            WM_KEYDOWN if w==0x1b=>{
                let open=HARNESS.with_borrow(|slot|slot.as_ref().is_some_and(|state|state.controls.open));
                if open{apply_control(h,PreviewControl::Panel);}else{PostMessageW(h,WM_CLOSE,0,0);}
                0
            }
            WM_CLOSE=>{KillTimer(h,1);KillTimer(h,2);drop(HARNESS.take());DestroyWindow(h);0}
            WM_DESTROY=>{KillTimer(h,1);KillTimer(h,2);drop(HARNESS.take());PostQuitMessage(0);0}
            _=>DefWindowProcW(h,msg,w,l),
        }
    }
    unsafe{
        let class:Vec<u16>="ArctaRustPresenterHarness".encode_utf16().chain([0]).collect();
        let hi=GetModuleHandleW(null());
        let wc=WNDCLASSW{lpfnWndProc:Some(proc),hInstance:hi,hCursor:LoadCursorW(null_mut(),IDC_ARROW),lpszClassName:class.as_ptr(),..std::mem::zeroed()};
        if RegisterClassW(&wc)==0{return;}
        let h=CreateWindowExW(WS_EX_TOOLWINDOW,class.as_ptr(),class.as_ptr(),
            WS_CAPTION|WS_SYSMENU|WS_THICKFRAME,CW_USEDEFAULT,CW_USEDEFAULT,900,220,
            null_mut(),null_mut(),hi,null());
        if h.is_null(){return;}
        HARNESS.set(Some(PresenterHarness::new(glass)));
        refresh_title(h);
        SetTimer(h,1,1000,None);
        ShowWindow(h,SW_SHOWNORMAL);
        InvalidateRect(h,null(),0);
        let mut msg:MSG=std::mem::zeroed();
        while GetMessageW(&mut msg,null_mut(),0,0)>0{
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop(HARNESS.take());
        if IsWindow(h)!=0{DestroyWindow(h);}
    }
}

fn color(c: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r:(c & 255) as f32/255.0, g:((c>>8)&255) as f32/255.0,
        b:((c>>16)&255) as f32/255.0, a:alpha.clamp(0.0,1.0) }
}

const BRIDGE_W:u32=432;
const BRIDGE_H:u32=72;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct PixelRect {left:u32,top:u32,right:u32,bottom:u32}
impl PixelRect {
    fn inside(self,w:u32,h:u32)->bool {
        self.left<self.right && self.top<self.bottom && self.right<=w && self.bottom<=h
    }
    fn hit(self,x:i32,y:i32)->bool {
        x>=self.left as i32 && x<self.right as i32 && y>=self.top as i32 && y<self.bottom as i32
    }
}
fn bridge_tiles()->Vec<PixelRect>{
    preview_tiles(BRIDGE_W,BRIDGE_H).into_iter().map(|[x,y,w,h]|PixelRect{
        left:x as u32,top:y as u32,right:(x+w) as u32,bottom:(y+h) as u32
    }).collect()
}
enum BridgeBackend {
    Partial{presenter:PixelPresenter,base:Vec<u8>,scratch:Vec<u8>},
    Overlay{visual:IDCompositionVisual2,_tint:IDCompositionSurface},
}
struct Bridge {
    backend:BridgeBackend,
    tiles:Vec<PixelRect>,
    hover:Option<usize>,
}
fn overlay_position(tiles:&[PixelRect],hover:Option<usize>)->Option<(f32,f32)> {
    match hover {
        Some(i)=>tiles.get(i).map(|r|(r.left as f32,r.top as f32)),
        None=>Some((-(BRIDGE_W as f32),-(BRIDGE_H as f32))),
    }
}
fn bridge_hit(tiles:&[PixelRect],x:i32,y:i32)->Option<usize>{
    tiles.iter().position(|r|r.hit(x,y))
}
/// Produce a tightly packed rectangle from the original opaque frame.
fn pack_tile(base:&[u8],out:&mut Vec<u8>,rect:PixelRect,highlight:bool)->bool {
    let Some((pitch,len))=frame_layout(BRIDGE_W,BRIDGE_H) else{return false};
    if base.len()!=len || !rect.inside(BRIDGE_W,BRIDGE_H){return false;}
    let stride=(rect.right-rect.left) as usize*4;
    out.clear();
    for y in rect.top..rect.bottom {
        let p=y as usize*pitch as usize+rect.left as usize*4;
        out.extend_from_slice(&base[p..p+stride]);
    }
    if highlight {
        for pixel in out.chunks_exact_mut(4){
            for c in &mut pixel[..3] {*c=c.saturating_add(24);}
        }
    }
    true
}
// Compare visible BGR channels, not GDI's unused fourth byte. At most one
// bounding rectangle per update, with a full upload for widely spread damage.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Damage { None, Region(PixelRect), Full }
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
struct UploadTotals{full:u64,partial:u64,skipped:u64,bytes:u64}
impl UploadTotals {
    fn record(&mut self,w:u32,h:u32,damage:Damage){
        match damage{
            Damage::None=>self.skipped=self.skipped.saturating_add(1),
            Damage::Full=>{self.full=self.full.saturating_add(1);self.bytes=self.bytes.saturating_add(u64::from(w)*u64::from(h)*4);}
            Damage::Region(r)=>{self.partial=self.partial.saturating_add(1);self.bytes=self.bytes.saturating_add(u64::from(r.right-r.left)*u64::from(r.bottom-r.top)*4);}
        }
    }
}
fn tile_at(w:u32,h:u32,x:i32,y:i32)->Option<usize>{
    if frame_layout(w,h).is_none(){return None;}
    preview_tiles(w,h).iter().position(|&[l,t,a,b]| (x as f32)>=l && (x as f32)<l+a && (y as f32)>=t && (y as f32)<t+b)
}
fn frame_damage(width:u32,height:u32,old:&[u8],new:&[u8])->Option<Damage>{
    let (pitch,len)=frame_layout(width,height)?;
    if old.len()!=len || new.len()!=len{return None;}
    let mut r=PixelRect{left:width,top:height,right:0,bottom:0};
    for (y,(a,b)) in old.chunks_exact(pitch as usize).zip(new.chunks_exact(pitch as usize)).enumerate(){
        if a==b{continue;}
        // Only the two outermost changed RGB pixels affect a bounding
        // rectangle. Skip the interior of a changed row once found.
        let mut pairs=a.chunks_exact(4).zip(b.chunks_exact(4));
        let Some(first)=pairs.position(|(p,q)|p[..3]!=q[..3])else{continue;};
        let last=pairs.rposition(|(p,q)|p[..3]!=q[..3])
            .map_or(first,|offset|first+1+offset);
        r.left=r.left.min(first as u32);
        r.right=r.right.max(last as u32+1);
        r.top=r.top.min(y as u32);
        r.bottom=r.bottom.max(y as u32+1);
    }
    if !r.inside(width,height){return Some(Damage::None);}
    let area=(r.right-r.left) as u64*(r.bottom-r.top) as u64;
    if area*5 >= width as u64*height as u64*3 {Some(Damage::Full)}else{Some(Damage::Region(r))}
}
fn pack_region(width:u32,height:u32,pixels:&[u8],rect:PixelRect,out:&mut Vec<u8>)->bool {
    let Some((pitch,len))=frame_layout(width,height)else{return false};
    if pixels.len()!=len || !rect.inside(width,height){return false;}
    let row=(rect.right-rect.left) as usize*4;
    let Some(bytes)=row.checked_mul((rect.bottom-rect.top) as usize)else{return false;};
    out.clear();
    // Amortize growth across hover frames and handle allocation failure.
    if out.try_reserve(bytes).is_err(){return false;}
    for y in rect.top..rect.bottom {
        let offset=y as usize*pitch as usize+rect.left as usize*4;
        out.extend_from_slice(&pixels[offset..offset+row]);
    }
    true
}

// Keep the comparison buffer in sync only after a successful commit.
// Damage ignores BGRX padding, so bytes outside a partial update may
// differ in the unused fourth channel without changing the next diff.
fn sync_snapshot(width:u32,height:u32,old:&mut [u8],pixels:&[u8],damage:Damage)->Option<()> {
    let (pitch,len)=frame_layout(width,height)?;
    if old.len()!=len || pixels.len()!=len{return None;}
    match damage {
        Damage::None=>{},
        Damage::Full=>old.copy_from_slice(pixels),
        Damage::Region(rect)=>{
            if !rect.inside(width,height){return None;}
            let row_bytes=(rect.right-rect.left) as usize*4;
            for y in rect.top..rect.bottom {
                let start=y as usize*pitch as usize+rect.left as usize*4;
                old[start..start+row_bytes].copy_from_slice(&pixels[start..start+row_bytes]);
            }
        }
    }
    Some(())
}

/// Owns one initialized pixel surface. Resize replaces only this surface,
/// not the device, HWND target, or visual tree.
struct PixelPresenter {
    surface:IDCompositionSurface,
    width:u32,
    height:u32,
    previous:Option<Vec<u8>>,
    scratch:Vec<u8>,
}
impl PixelPresenter {
    fn new(gpu:&Gpu,width:u32,height:u32,pixels:&[u8],track_damage:bool)->Result<Self>{
        let surface=gpu.upload_frame(width,height,pixels)?;
        Ok(Self{surface,width,height,previous:track_damage.then(||pixels.to_vec()),scratch:Vec::new()})
    }
    fn present(&mut self,gpu:&Gpu,visual:&IDCompositionVisual2,width:u32,height:u32,pixels:&[u8])->Result<Damage>{
        frame_layout(width,height).filter(|(_,len)|*len==pixels.len()).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        if (width,height)==(self.width,self.height){
            let damage=self.previous.as_ref().and_then(|old|frame_damage(width,height,old,pixels)).unwrap_or(Damage::Full);
            match damage {
                Damage::None=>return Ok(Damage::None),
                Damage::Full=>gpu.write_region(&self.surface,width,height,None,pixels)?,
                Damage::Region(rect)=>{
                    if !pack_region(width,height,pixels,rect,&mut self.scratch){return Err(Error::from_hresult(E_INVALIDARG));}
                    gpu.write_region(&self.surface,width,height,Some(rect),&self.scratch)?;
                }
            }
            unsafe{gpu.desktop.Commit()?;}
            if let Some(old)=self.previous.as_mut(){
                sync_snapshot(width,height,old,pixels,damage).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
            }
            Ok(damage)
        }else{
            let replacement=Self::new(gpu,width,height,pixels,self.previous.is_some())?;
            unsafe{visual.SetContent(&replacement.surface)?;gpu.desktop.Commit()?;}
            *self=replacement;
            Ok(Damage::Full)
        }
    }
    fn region(&mut self,gpu:&Gpu,rect:PixelRect,pixels:&[u8])->Result<()>{
        // Explicit region clients already track damage themselves. Do not
        // retain a potentially stale comparison frame across external writes.
        self.previous=None;
        gpu.write_region(&self.surface,self.width,self.height,Some(rect),pixels)
    }
}
// Conservative extraction: transparent pixels exactly match the already
// painted background. The opaque path retains the previous binary mask.
// The translucent path estimates edge coverage, but never claims to
// recover the unknown original icon alpha from a single GDI composite.
fn split_foreground(width:u32,height:u32,base:&[u8],frame:&[u8],out:&mut[u8])->Option<Damage>{
    split_foreground_mode(width,height,base,frame,out,false)
}

/// Solve C = P + B*(1-alpha) under 0 <= P <= alpha. The largest
/// channel constraint bounds alpha from below. Keep a high coverage floor
/// to avoid thinning text and solid one-pixel details. Premultiplied RGB
/// reconstructs the original composite over the opaque material.
fn estimated_edge(background:&[u8],pixel:&[u8])->[u8;4]{
    const MIN_EDGE_ALPHA:u32=160;
    let mut alpha=MIN_EDGE_ALPHA;
    for i in 0..3{
        let b=u32::from(background[i]);
        let c=u32::from(pixel[i]);
        let minimum=if c>b{
            ((c-b)*255).div_ceil(255-b)
        }else if c<b{
            ((b-c)*255).div_ceil(b)
        }else{0};
        alpha=alpha.max(minimum);
    }
    let channel=|i:usize|{
        let b=u32::from(background[i]);
        let c=u32::from(pixel[i]);
        let remaining=(b*(255-alpha)+127)/255;
        c.saturating_sub(remaining).min(alpha) as u8
    };
    [channel(0),channel(1),channel(2),alpha as u8]
}
fn edge_neighbor(base:&[u8],frame:&[u8],x:usize,y:usize,w:usize,h:usize)->bool{
    let stride=w*4;
    let idx=y*stride+x*4;
    let mut clear=0;
    let mut solid=0;
    let mut check=|p:usize|{
        if base[p..p+3]==frame[p..p+3]{clear+=1;}else{solid+=1;}
    };
    if x>0{check(idx-4);}
    if x+1<w{check(idx+4);}
    if y>0{check(idx-stride);}
    if y+1<h{check(idx+stride);}
    // Isolated single pixels and interiors remain fully opaque.
    clear>0 && solid>0
}
fn split_foreground_mode(width:u32,height:u32,base:&[u8],frame:&[u8],out:&mut[u8],recover_edges:bool)->Option<Damage>{
    let len=split_layout(width,height)?;
    if base.len()!=len || frame.len()!=len || out.len()!=len{return None;}
    let stride=width as usize*4;
    let mut rect=PixelRect{left:width,top:height,right:0,bottom:0};
    for (y,((base_row,frame_row),out_row)) in base.chunks_exact(stride).zip(frame.chunks_exact(stride)).zip(out.chunks_exact_mut(stride)).enumerate(){
        // Completely unchanged clear rows need neither per-pixel alpha
        // reconstruction nor edge-neighbor checks. A previously drawn row
        // still goes through the normal path to erase its old foreground.
        if base_row==frame_row && out_row.iter().all(|&b|b==0){continue;}
        for (x,((background,pixel),dst)) in base_row.chunks_exact(4).zip(frame_row.chunks_exact(4)).zip(out_row.chunks_exact_mut(4)).enumerate(){
            let next=if background[..3]==pixel[..3]{[0,0,0,0]}
                else if recover_edges && edge_neighbor(base,frame,x,y,width as usize,height as usize){estimated_edge(background,pixel)}
                else{[pixel[0],pixel[1],pixel[2],255]};
            // Compare all four output channels. Becoming transparent must
            // damage the old icon location just as becoming opaque does.
            if &*dst!=next.as_slice(){
                dst.copy_from_slice(&next);
                let (x,y)=(x as u32,y as u32);
                rect.left=rect.left.min(x);rect.right=rect.right.max(x+1);
                rect.top=rect.top.min(y);rect.bottom=rect.bottom.max(y+1);
            }
        }
    }
    if !rect.inside(width,height){return Some(Damage::None);}
    let area=u64::from(rect.right-rect.left)*u64::from(rect.bottom-rect.top);
    // Same full-upload threshold as the opaque presenter; only the
    // foreground is transferred, never the unchanged material.
    if area*5>=u64::from(width)*u64::from(height)*3{Some(Damage::Full)}
    else{Some(Damage::Region(rect))}
}
const MAX_SPLIT_BYTES:usize=4*1024*1024;
fn split_layout(width:u32,height:u32)->Option<usize>{
    let (_,len)=frame_layout(width,height)?;
    (len<=MAX_SPLIT_BYTES).then_some(len)
}
fn zeroed_pixels(len:usize)->Result<Vec<u8>>{
    let mut out=Vec::new();
    out.try_reserve_exact(len).map_err(|_|Error::from_hresult(E_FAIL))?;
    out.resize(len,0);
    Ok(out)
}

/// Snapshot only our own cached background DC, and only when its key changes.
/// Two CPU buffers are bounded to 4 MiB each; the temporary DIB is dropped
/// before uploading the surfaces. No desktop sampling or foreign HWND access.
struct SplitBuffers{
    width:u32,height:u32,key:u64,
    base:Vec<u8>,
    foreground:Vec<u8>,
}
impl SplitBuffers{
    unsafe fn new(background:windows_sys::Win32::Graphics::Gdi::HDC,key:u64,width:u32,height:u32,frame:&[u8],recover_edges:bool)->Result<Self>{
        use windows_sys::Win32::Graphics::Gdi::{BitBlt,SRCCOPY};
        let len=split_layout(width,height).filter(|&len|len==frame.len()).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        if background.is_null() || key==0{return Err(Error::from_hresult(E_INVALIDARG));}
        let mut dib=super::FrameBuffer::new(background,width as i32,height as i32,true).ok_or_else(||Error::from_hresult(E_FAIL))?;
        if BitBlt(dib.dc,0,0,width as i32,height as i32,background,0,0,SRCCOPY)==0{return Err(Error::from_hresult(E_FAIL));}
        let mut base=zeroed_pixels(len)?;
        base.copy_from_slice(dib.bgrx().filter(|p|p.len()==len).ok_or_else(||Error::from_hresult(E_FAIL))?);
        drop(dib);
        let mut foreground=zeroed_pixels(len)?;
        split_foreground_mode(width,height,&base,frame,&mut foreground,recover_edges).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        Ok(Self{width,height,key,base,foreground})
    }
    fn matches(&self,width:u32,height:u32,key:u64)->bool{
        (self.width,self.height,self.key)==(width,height,key)
    }
    fn surfaces(&self,gpu:&Gpu)->Result<(IDCompositionSurface,IDCompositionSurface)>{
        let base=gpu.upload_frame(self.width,self.height,&self.base)?;
        let foreground=unsafe{gpu.desktop.CreateSurface(self.width,self.height,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_ALPHA_MODE_PREMULTIPLIED)?};
        gpu.write_region_mode(&foreground,self.width,self.height,None,&self.foreground,true)?;
        Ok((base,foreground))
    }
}
struct SplitPresenter{
    buffers:SplitBuffers,
    material_visual:IDCompositionVisual2,
    foreground_surface:IDCompositionSurface,
    scratch:Vec<u8>,
    opacity:Option<u8>,
    uploads:UploadTotals,
    material_uploads:u64,
    material_bytes:u64,
    opacity_updates:u64,
}
impl SplitPresenter{
    unsafe fn start(gpu:Gpu,hwnd:HWND,background:windows_sys::Win32::Graphics::Gdi::HDC,key:u64,w:u32,h:u32,pixels:&[u8],opacity:Option<u8>)->Result<(Sample,Self)>{
        let buffers=SplitBuffers::new(background,key,w,h,pixels,opacity.is_some())?;
        let (base,foreground_surface)=buffers.surfaces(&gpu)?;
        let (sample,material_visual)=gpu.attach_live_layers(hwnd,&base,&foreground_surface,opacity)?;
        let mut uploads=UploadTotals::default();
        uploads.record(w,h,Damage::Full);
        Ok((sample,Self{buffers,material_visual,foreground_surface,scratch:Vec::new(),opacity,
            uploads,material_uploads:1,material_bytes:u64::from(w)*u64::from(h)*4,opacity_updates:0}))
    }
    unsafe fn present(&mut self,sample:&Sample,background:windows_sys::Win32::Graphics::Gdi::HDC,key:u64,w:u32,h:u32,pixels:&[u8],opacity:Option<u8>)->Result<Damage>{
        if background.is_null() || key==0 || self.opacity.is_some()!=opacity.is_some(){return Err(Error::from_hresult(E_INVALIDARG));}
        let opacity_changed=self.opacity!=opacity;
        if opacity_changed{
            let value=opacity.and_then(material_opacity).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
            sample.material.as_ref().ok_or_else(||Error::from_hresult(E_FAIL))?.SetOpacity2(value)?;
        }
        if self.buffers.matches(w,h,key){
            let damage=split_foreground_mode(w,h,&self.buffers.base,pixels,&mut self.buffers.foreground,opacity.is_some()).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
            match damage{
                Damage::None=>{
                    if opacity_changed{sample.gpu.desktop.Commit()?;self.opacity=opacity;self.opacity_updates=self.opacity_updates.saturating_add(1);}
                    self.uploads.record(w,h,Damage::None);
                    return Ok(Damage::None);
                }
                Damage::Full=>sample.gpu.write_region_mode(&self.foreground_surface,w,h,None,&self.buffers.foreground,true)?,
                Damage::Region(rect)=>{
                    if !pack_region(w,h,&self.buffers.foreground,rect,&mut self.scratch){return Err(Error::from_hresult(E_INVALIDARG));}
                    sample.gpu.write_region_mode(&self.foreground_surface,w,h,Some(rect),&self.scratch,true)?;
                }
            }
            sample.gpu.desktop.Commit()?;
            self.opacity=opacity;
            if opacity_changed{self.opacity_updates=self.opacity_updates.saturating_add(1);}
            self.uploads.record(w,h,damage);
            Ok(damage)
        }else{
            let buffers=SplitBuffers::new(background,key,w,h,pixels,opacity.is_some())?;
            let (base,foreground)=buffers.surfaces(&sample.gpu)?;
            let visual=sample.content.as_ref().ok_or_else(||Error::from_hresult(E_FAIL))?;
            self.material_visual.SetContent(&base)?;
            visual.SetContent(&foreground)?;
            sample.gpu.desktop.Commit()?;
            let resized=(self.buffers.width,self.buffers.height)!=(w,h);
            self.buffers=buffers;
            self.foreground_surface=foreground;
            self.opacity=opacity;
            // Keep scratch capacity on palette-only updates. Release it
            // on resize so a smaller Dock does not retain an oversized buffer.
            if resized{self.scratch=Vec::new();}else{self.scratch.clear();}
            self.uploads.record(w,h,Damage::Full);
            self.material_uploads=self.material_uploads.saturating_add(1);
            self.material_bytes=self.material_bytes.saturating_add(u64::from(w)*u64::from(h)*4);
            if opacity_changed{self.opacity_updates=self.opacity_updates.saturating_add(1);}
            Ok(Damage::Full)
        }
    }
}
enum LivePresenter{Flat(PixelPresenter),Split(SplitPresenter)}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum LiveMode{Flat,Split,Translucent}
impl LiveMode{
    pub(super) fn from_flags(flat:bool,split:bool,translucent:bool)->Option<Self>{
        if translucent{Some(Self::Translucent)}else if split{Some(Self::Split)}else if flat{Some(Self::Flat)}else{None}
    }
    fn material_percent(self,saved:u8)->Option<u8>{
        (self==Self::Translucent).then_some(saved)
    }
}
/// Conservative range until foreground antialias coverage is independently
/// recovered from GDI. Lower opacity still uses the normal layered GDI path.
fn material_opacity(percent:u8)->Option<f32>{
    (80..=100).contains(&percent).then(||f32::from(percent)/100.0)
}

// Only the primary, explicitly selected Dock may own this presenter.
// Secondary bars and flyouts retain the original layered GDI backend.
thread_local! {
    static LIVE_HWND:std::cell::Cell<windows_sys::Win32::Foundation::HWND>=const{std::cell::Cell::new(std::ptr::null_mut())};
    static LIVE:std::cell::RefCell<Option<(Sample,LivePresenter)>>=const{std::cell::RefCell::new(None)};
    static LIVE_MODE:std::cell::Cell<LiveMode>=const{std::cell::Cell::new(LiveMode::Flat)};
}
fn live_policy(mode:LiveMode,dock:bool,vertical:bool,opacity:u8,performance:bool)->bool{
    dock && !vertical && !performance && match mode{
        LiveMode::Flat|LiveMode::Split=>opacity==100,
        LiveMode::Translucent=>material_opacity(opacity).is_some(),
    }
}
pub(super) fn live_eligible_for(mode:LiveMode)->bool{
    live_policy(mode,super::dock(),super::vert(),winrust_common::style::bar_opacity(),super::visual_profile()==super::VisualProfile::Performance)
}
pub(super) fn live_eligible()->bool{live_eligible_for(LIVE_MODE.get())}
pub(super) fn register_live(hwnd:windows_sys::Win32::Foundation::HWND,mode:LiveMode){LIVE_HWND.set(hwnd);LIVE_MODE.set(mode);}
pub(super) fn is_live_window(hwnd:windows_sys::Win32::Foundation::HWND)->bool{
    !hwnd.is_null() && LIVE_HWND.get()==hwnd
}
pub(super) fn live_status(hwnd:windows_sys::Win32::Foundation::HWND)->&'static str{
    if !is_live_window(hwnd){"Renderer: native GDI"}
    else if LIVE.with_borrow(|state|matches!(state.as_ref(),Some((_,LivePresenter::Split(p))) if p.opacity.is_some())){"Renderer: experimental GPU translucent glass"}
    else if LIVE.with_borrow(|state|matches!(state.as_ref(),Some((_,LivePresenter::Split(_))))){ "Renderer: experimental GPU glass layers" }
    else if LIVE.with_borrow(|state|state.is_some()){"Renderer: experimental GPU active"}
    else{"Renderer: GPU waiting for visible Dock"}
}
/// Payload counters for the currently allocated split renderer. These
/// count successful logical uploads, not driver traffic or GPU allocation.
pub(super) fn live_metrics(hwnd:windows_sys::Win32::Foundation::HWND)->Option<[String;3]>{
    if !is_live_window(hwnd){return None;}
    LIVE.with_borrow(|state|{
        let Some((_,LivePresenter::Split(p)))=state.as_ref()else{return None;};
        let capacity=p.buffers.base.capacity()+p.buffers.foreground.capacity()+p.scratch.capacity();
        Some([
            format!("Foreground: {} full / {} partial / {} skipped",p.uploads.full,p.uploads.partial,p.uploads.skipped),
            format!("Material: {} uploads / {} opacity changes",p.material_uploads,p.opacity_updates),
            format!("Payload: {} KiB | CPU buffers: {} KiB",p.uploads.bytes.saturating_add(p.material_bytes)/1024,capacity/1024),
        ])
    })
}
pub(super) fn release_live(){drop(LIVE.take());}
pub(super) fn unregister_live(hwnd:windows_sys::Win32::Foundation::HWND){if is_live_window(hwnd){LIVE_HWND.set(std::ptr::null_mut());LIVE_MODE.set(LiveMode::Flat);release_live();}}
/// The existing one-second shell tick checks device health even when the
/// cached frame is unchanged. No new worker or timer is needed.
pub(super) unsafe fn check_live_health(hwnd:windows_sys::Win32::Foundation::HWND){
    if !is_live_window(hwnd){return;}
    let failed=LIVE.with_borrow(|state|state.as_ref().is_some_and(|(sample,_)|sample.gpu._d3d.GetDeviceRemovedReason().is_err()));
    if failed || !live_eligible(){
        disable_live(hwnd);
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd,std::ptr::null(),0);
    }else if LIVE_MODE.get()==LiveMode::Translucent{
        let opacity=winrust_common::style::bar_opacity();
        let changed=LIVE.with_borrow(|state|matches!(state.as_ref(),Some((_,LivePresenter::Split(p))) if p.opacity!=Some(opacity)));
        if changed{windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd,std::ptr::null(),0);}
    }
}
/// Restore normal redirected layered rendering while preserving unrelated
/// extended styles. Verify the style and actual Win32 fallback results.
unsafe fn restore_layered_window(hwnd:windows_sys::Win32::Foundation::HWND,opacity:u8)->bool{
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let style=GetWindowLongW(hwnd,GWL_EXSTYLE) as u32;
    let desired=(style&!WS_EX_NOREDIRECTIONBITMAP)|WS_EX_LAYERED;
    SetWindowLongW(hwnd,GWL_EXSTYLE,desired as i32);
    let actual=GetWindowLongW(hwnd,GWL_EXSTYLE) as u32;
    if actual&(WS_EX_NOREDIRECTIONBITMAP|WS_EX_LAYERED)!=WS_EX_LAYERED{return false;}
    if SetWindowPos(hwnd,std::ptr::null_mut(),0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOZORDER|SWP_NOACTIVATE|SWP_FRAMECHANGED)==0{return false;}
    SetLayeredWindowAttributes(hwnd,0,(255*u32::from(opacity.min(100))/100) as u8,LWA_ALPHA)!=0
}

/// Before touching the actual taskbar, probe fallback on a hidden private
/// window. Rejected conversion leaves the normal Dock startup unchanged.
pub(super) unsafe fn translucent_fallback_probe()->bool{
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use std::ptr::{null,null_mut};
    let class:Vec<u16>="STATIC".encode_utf16().chain([0]).collect();
    let hwnd=CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,class.as_ptr(),null(),
        WS_POPUP,0,0,32,16,null_mut(),null_mut(),null_mut(),null());
    if hwnd.is_null(){return false;}
    let style=GetWindowLongW(hwnd,GWL_EXSTYLE) as u32;
    let ok=style&WS_EX_NOREDIRECTIONBITMAP!=0 && restore_layered_window(hwnd,85);
    DestroyWindow(hwnd);
    ok
}

/// Disable GPU for this session on any error or incompatible settings.
/// Keep the same HWND, input, geometry and normal taskbar recovery.
pub(super) unsafe fn disable_live(hwnd:windows_sys::Win32::Foundation::HWND){
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if !is_live_window(hwnd){return;}
    LIVE_HWND.set(std::ptr::null_mut());
    LIVE_MODE.set(LiveMode::Flat);
    release_live();
    if restore_layered_window(hwnd,winrust_common::style::bar_opacity()){
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd,std::ptr::null(),0);
    }else{
        // Normal WM_DESTROY cleanup restores Explorer's taskbar and work area.
        PostMessageW(hwnd,WM_CLOSE,0,0);
    }
}
/// The live Dock's own, already-rendered DIB. No screen capture or
/// foreign-window content. False means the caller must paint normally.
pub(super) unsafe fn present_live(hwnd:windows_sys::Win32::Foundation::HWND,frame:&mut super::FrameBuffer,background:windows_sys::Win32::Graphics::Gdi::HDC,key:u64)->bool{
    if !is_live_window(hwnd){return false;}
    if !live_eligible(){disable_live(hwnd);return false;}
    let (w,h)=(frame.width as u32,frame.height as u32);
    let Some(pixels)=frame.bgrx()else{disable_live(hwnd);return false;};
    let mode=LIVE_MODE.get();
    let opacity=mode.material_percent(winrust_common::style::bar_opacity());
    let mut current=LIVE.take();
    let result=(||->Result<()>{
        if let Some((sample,presenter))=current.as_mut(){
            sample.gpu._d3d.GetDeviceRemovedReason()?;
            match presenter{
                LivePresenter::Flat(p)=>{
                    let visual=sample.content.as_ref().ok_or_else(||Error::from_hresult(E_FAIL))?;
                    p.present(&sample.gpu,visual,w,h,pixels)?;
                }
                LivePresenter::Split(p)=>{p.present(sample,background,key,w,h,pixels,opacity)?;}
            }
        }else{
            let gpu=Gpu::try_new()?;
            if mode!=LiveMode::Flat{
                let (sample,presenter)=SplitPresenter::start(gpu,HWND(hwnd),background,key,w,h,pixels,opacity)?;
                current=Some((sample,LivePresenter::Split(presenter)));
            }else{
                let presenter=PixelPresenter::new(&gpu,w,h,pixels,true)?;
                let sample=gpu.attach_surface(HWND(hwnd),presenter.surface.clone(),false)?;
                current=Some((sample,LivePresenter::Flat(presenter)));
            }
        }
        Ok(())
    })();
    if result.is_ok() && is_live_window(hwnd){LIVE.set(current);true}else{
        drop(current);
        disable_live(hwnd);
        false
    }
}
struct Sample {
    gpu: Gpu,
    target: IDCompositionTarget,
    _root: IDCompositionVisual2,
    content:Option<IDCompositionVisual2>,
    bridge:Option<Bridge>,
    material:Option<IDCompositionVisual3>,
}
impl Sample {
    fn set_material_opacity(&self,opacity:f32)->Result<()>{
        if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity){return Err(Error::from_hresult(E_INVALIDARG));}
        let material=self.material.as_ref().ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
        unsafe{material.SetOpacity2(opacity)?;self.gpu.desktop.Commit()?;}
        Ok(())
    }
    fn update_bridge_at(&mut self,x:i32,y:i32)->Result<()> {
        let Some(b)=self.bridge.as_mut()else{return Ok(())};
        let hover=bridge_hit(&b.tiles,x,y);
        if b.hover==hover{return Ok(());}
        match &mut b.backend {
            BridgeBackend::Partial{presenter,base,scratch}=>{
                for (index,highlight) in [(b.hover,false),(hover,true)] {
                    let Some(i)=index else{continue};
                    let rect=*b.tiles.get(i).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
                    if !pack_tile(base,scratch,rect,highlight){return Err(Error::from_hresult(E_INVALIDARG));}
                    presenter.region(&self.gpu,rect,scratch)?;
                }
            }
            BridgeBackend::Overlay{visual,..}=>{
                let (x,y)=overlay_position(&b.tiles,hover).ok_or_else(||Error::from_hresult(E_INVALIDARG))?;
                unsafe{visual.SetOffsetX2(x)?;visual.SetOffsetY2(y)?;}
            }
        }
        unsafe{self.gpu.desktop.Commit()?;}
        b.hover=hover;
        Ok(())
    }
}
impl Drop for Sample {
    fn drop(&mut self) {
        unsafe {
            let _ = self.target.SetRoot(None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>);
            let _ = self.gpu.desktop.Commit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glass_layers_have_premultiplied_corners_and_opaque_centers(){
        let (w,h)=(432,88);
        let pixels=glass_layer_pixels(w,h,0x302820).unwrap();
        assert_eq!(pixels.len(),w as usize*h as usize*4);
        assert_eq!(&pixels[..4],&[0,0,0,0]);
        assert_eq!(pixels[(h as usize/2*w as usize+w as usize/2)*4+3],255);
        assert!(pixels.chunks_exact(4).all(|p|p[..3].iter().all(|&c|c<=p[3])));
        assert!(pixels.chunks_exact(4).any(|p|p[3]>0 && p[3]<255));
        assert!(glass_layer_pixels(0,88,0).is_none());
        assert!(glass_layer_pixels(u32::MAX,88,0).is_none());
        assert_eq!(glass_opacity(1),Some(0.55));
        assert_eq!(glass_opacity(2),Some(0.82));
        assert_eq!(glass_opacity(3),Some(1.0));
        assert_eq!(glass_opacity(4),None);
    }
    #[test]
    fn split_foreground_reconstructs_opaque_frame_and_clears_old_pixels(){
        let base=[10,20,30,0, 40,50,60,1, 0,0,0,255];
        let frame=[10,20,30,255, 41,50,60,0, 255,255,255,0];
        let mut out=[0;12];
        assert_eq!(split_foreground(3,1,&base,&frame,&mut out),Some(Damage::Full));
        assert_eq!(out,[0,0,0,0, 41,50,60,255, 255,255,255,255]);
        for ((background,foreground),expected) in base.chunks_exact(4).zip(out.chunks_exact(4)).zip(frame.chunks_exact(4)){
            let composited=if foreground[3]==0{&background[..3]}else{&foreground[..3]};
            assert_eq!(composited,&expected[..3]);
        }
        assert_eq!(split_foreground(3,1,&base,&frame,&mut out),Some(Damage::None));
        assert_eq!(split_foreground(3,1,&base,&base,&mut out),Some(Damage::Full));
        assert_eq!(out,[0;12]);
        assert_eq!(split_foreground(3,1,&base,&frame[..8],&mut out),None);
        assert_eq!(split_foreground(1,1,&base[..3],&frame[..3],&mut out[..3]),None);
        assert_eq!(split_layout(1024,1024),Some(MAX_SPLIT_BYTES));
        assert!(split_layout(2048,1024).is_none());
        assert!(split_layout(0,120).is_none());
    }
    #[test]
    fn clear_row_fast_path_still_erases_previous_foreground(){
        let (w,h)=(8u32,4u32);
        let base=vec![42u8;(w*h*4) as usize];
        let mut frame=base.clone();
        let mut out=vec![0u8;base.len()];
        assert_eq!(split_foreground_mode(w,h,&base,&frame,&mut out,true),Some(Damage::None));
        let p=((2*w+3)*4) as usize;
        frame[p]=200;
        assert_eq!(split_foreground_mode(w,h,&base,&frame,&mut out,true),Some(Damage::Region(PixelRect{left:3,top:2,right:4,bottom:3})));
        frame[p]=base[p];
        assert_eq!(split_foreground_mode(w,h,&base,&frame,&mut out,true),Some(Damage::Region(PixelRect{left:3,top:2,right:4,bottom:3})));
        assert!(out.iter().all(|&b|b==0));
        assert_eq!(split_foreground_mode(w,h,&base,&frame,&mut out,true),Some(Damage::None));
    }
    #[test]
    fn split_damage_tracks_moved_and_erased_pixels_and_ignores_gdi_x(){
        let (w,h)=(20,10);
        let base=vec![42;w*h*4];
        let mut frame=base.clone();
        let mut layer=vec![0;base.len()];
        let item=(3*w+4)*4;
        frame[item]=7;
        let first=PixelRect{left:4,top:3,right:5,bottom:4};
        assert_eq!(split_foreground(w as u32,h as u32,&base,&frame,&mut layer),Some(Damage::Region(first)));
        frame[item+3]=255; // unused GDI byte, not real alpha
        assert_eq!(split_foreground(w as u32,h as u32,&base,&frame,&mut layer),Some(Damage::None));
        let moved=(4*w+6)*4;
        frame[item]=42;
        frame[moved]=7;
        let second=PixelRect{left:4,top:3,right:7,bottom:5};
        assert_eq!(split_foreground(w as u32,h as u32,&base,&frame,&mut layer),Some(Damage::Region(second)));
        let mut packed=Vec::new();
        assert!(pack_region(w as u32,h as u32,&layer,second,&mut packed));
        assert_eq!(packed.len(),24);
        assert_eq!(&packed[..4],&[0,0,0,0]);
        assert_eq!(&packed[20..24],&[7,42,42,255]);
        frame[0]=9;
        frame[(w*h-1)*4]=9;
        assert_eq!(split_foreground(w as u32,h as u32,&base,&frame,&mut layer),Some(Damage::Full));
    }
    #[test]
    fn edge_estimate_is_bounded_and_reconstructs_original_composite(){
        for b in 0u8..=255{
            for c in 0u8..=255{
                let p=estimated_edge(&[b,b,b],&[c,c,c]);
                assert!(p[3]>=160 && p[..3].iter().all(|&v|v<=p[3]));
                let restored=u32::from(p[0])+(u32::from(b)*u32::from(255-p[3])+127)/255;
                assert_eq!(restored,u32::from(c),"b={b} c={c}");
            }
        }
        let p=estimated_edge(&[20,100,220],&[80,30,250]);
        for (i,b) in [20u32,100,220].into_iter().enumerate(){
            assert_eq!(u32::from(p[i])+(b*u32::from(255-p[3])+127)/255,[80,30,250][i]);
        }
    }
    #[test]
    fn edge_recovery_preserves_interiors_and_opaque_mode(){
        let (w,h)=(7u32,7u32);
        let base=vec![100u8;(w*h*4) as usize];
        let mut frame=base.clone();
        for y in 2..5{for x in 2..5{
            let i=((y*w+x)*4) as usize;
            frame[i]=110;
        }}
        // Isolated detail stays opaque.
        frame[0]=115;
        let mut out=vec![0;frame.len()];
        split_foreground_mode(w,h,&base,&frame,&mut out,true).unwrap();
        let center=((3*w+3)*4) as usize;
        let edge=((2*w+2)*4) as usize;
        assert_eq!(out[center+3],255);
        assert_eq!(out[0+3],255);
        assert!((160..255).contains(&out[edge+3]));
        assert_eq!(out[4+3],0);
        assert_eq!(split_foreground_mode(w,h,&base,&frame,&mut out,true),Some(Damage::None));
        assert_ne!(split_foreground_mode(w,h,&base,&frame,&mut out,false),Some(Damage::None));
        assert_eq!(out[edge+3],255);
    }
    #[test]
    fn live_policy_keeps_transparent_vertical_and_performance_on_gdi(){
        for mode in [LiveMode::Flat,LiveMode::Split]{
            assert!(live_policy(mode,true,false,100,false));
            assert!(!live_policy(mode,true,false,94,false));
            assert!(!live_policy(mode,true,true,100,false));
            assert!(!live_policy(mode,true,false,100,true));
            assert!(!live_policy(mode,false,false,100,false));
        }
        assert_eq!(LiveMode::from_flags(false,false,false),None);
        assert_eq!(LiveMode::from_flags(true,false,false),Some(LiveMode::Flat));
        assert_eq!(LiveMode::from_flags(true,true,false),Some(LiveMode::Split));
        assert_eq!(LiveMode::from_flags(true,true,true),Some(LiveMode::Translucent));
        for opacity in [80,85,92,100]{
            assert!(live_policy(LiveMode::Translucent,true,false,opacity,false));
            assert_eq!(material_opacity(opacity),Some(f32::from(opacity)/100.0));
            assert!(!live_policy(LiveMode::Translucent,true,false,opacity,true));
        }
        for opacity in [0,30,70,79,101,255]{
            assert!(!live_policy(LiveMode::Translucent,true,false,opacity,false));
        }
        assert!(!live_policy(LiveMode::Translucent,true,true,85,false));
        assert!(!live_policy(LiveMode::Translucent,false,false,85,false));
    }
    #[test]
    fn overlay_position_matches_tile_and_hides_outside_client() {
        let tiles=bridge_tiles();
        for (i,r) in tiles.iter().enumerate(){
            assert_eq!(overlay_position(&tiles,Some(i)),Some((r.left as f32,r.top as f32)));
        }
        let (x,y)=overlay_position(&tiles,None).unwrap();
        assert!(x+44.0<=0.0 && y+44.0<=0.0);
        assert_eq!(overlay_position(&tiles,Some(999)),None);
    }
    #[test]
    fn bridge_tile_update_is_packed_and_preserves_alpha() {
        let (_,len)=frame_layout(BRIDGE_W,BRIDGE_H).unwrap();
        let base=vec![10;len];
        let mut scratch=Vec::with_capacity(44*44*4);
        let tiles=bridge_tiles();
        let rect=tiles[0];
        assert_eq!(bridge_hit(&tiles,rect.left as i32,rect.top as i32),Some(0));
        assert_eq!(bridge_hit(&tiles,-1,0),None);
        assert!(pack_tile(&base,&mut scratch,rect,true));
        assert_eq!(scratch.len(),44*44*4);
        assert_eq!(&scratch[..4],&[34,34,34,10]);
        assert!(pack_tile(&base,&mut scratch,rect,false));
        assert!(scratch.iter().all(|&x|x==10));
        assert!(!pack_tile(&base,&mut scratch,PixelRect{left:0,top:0,right:433,bottom:1},false));
        assert_eq!(scratch.capacity(),44*44*4);
    }
    #[test]
    fn upload_totals_count_actual_payload_categories() {
        let mut totals=UploadTotals::default();
        totals.record(432,72,Damage::Full);
        totals.record(432,72,Damage::Region(PixelRect{left:0,top:0,right:44,bottom:44}));
        totals.record(432,72,Damage::None);
        assert_eq!(totals,UploadTotals{full:1,partial:1,skipped:1,bytes:132160});
        let tile=preview_tiles(432,72)[0];
        assert_eq!(tile_at(432,72,(tile[0]+10.0) as i32,(tile[1]+10.0) as i32),Some(0));
        assert_eq!(tile_at(432,72,-1,-1),None);
    }
    #[test]
    fn snapshot_tracks_successive_edits_and_erasure_at_edges() {
        let mut old=vec![0u8;8*6*4];
        let mut frame=old.clone();
        for (x,y,value) in [(7usize,5usize,42u8),(0,0,17),(7,5,0),(0,0,0)] {
            frame[(y*8+x)*4+1]=value;
            frame[3]^=255;
            let damage=frame_damage(8,6,&old,&frame).unwrap();
            assert!(matches!(damage,Damage::Region(_)));
            sync_snapshot(8,6,&mut old,&frame,damage).unwrap();
            assert_eq!(frame_damage(8,6,&old,&frame),Some(Damage::None));
        }
        frame.fill(29);
        sync_snapshot(8,6,&mut old,&frame,Damage::Full).unwrap();
        assert_eq!(old,frame);
    }
    #[test]
    fn snapshot_copies_only_valid_damage_rows() {
        let mut old=vec![0u8;8*6*4];
        let frame=vec![1u8;old.len()];
        let region=|right|Damage::Region(PixelRect{left:3,top:2,right,bottom:5});
        assert!(sync_snapshot(8,6,&mut old,&frame,region(9)).is_none());
        assert!(sync_snapshot(8,6,&mut old,&[],Damage::Full).is_none());
        assert!(old.iter().all(|&b|b==0));
        sync_snapshot(8,6,&mut old,&frame,region(5)).unwrap();
        for (i,pixel) in old.chunks_exact(4).enumerate(){
            let changed=(3..5).contains(&(i%8)) && (2..5).contains(&(i/8));
            assert_eq!(pixel,&[u8::from(changed);4]);
        }
    }
    #[test]
    fn damage_row_extremes_match_sparse_rgb_changes(){
        let (w,h)=(32u32,8u32);
        let old=vec![0u8;(w*h*4) as usize];
        let mut new=old.clone();
        for (x,y) in [(3,2),(8,2),(14,2),(6,4)]{
            new[((y*w+x)*4) as usize]=200;
        }
        new[((7*w+31)*4+3) as usize]=255;
        assert_eq!(frame_damage(w,h,&old,&new),Some(Damage::Region(PixelRect{
            left:3,top:2,right:15,bottom:5
        })));
    }
    #[test]
    fn frame_damage_skips_equal_and_ignored_alpha() {
        let a=vec![0u8;8*6*4];
        let mut b=a.clone();
        assert_eq!(frame_damage(8,6,&a,&b),Some(Damage::None));
        for px in b.chunks_exact_mut(4){px[3]=255;}
        assert_eq!(frame_damage(8,6,&a,&b),Some(Damage::None));
        assert_eq!(frame_damage(8,6,&a,&[]),None);
    }
    #[test]
    fn damage_bounds_and_packed_rows_are_exact() {
        let a=vec![0u8;8*6*4];
        let mut b=a.clone();
        b[(2*8+3)*4]=7;b[(3*8+4)*4+2]=9;
        let rect=PixelRect{left:3,top:2,right:5,bottom:4};
        assert_eq!(frame_damage(8,6,&a,&b),Some(Damage::Region(rect)));
        let mut scratch=Vec::new();
        assert!(pack_region(8,6,&b,rect,&mut scratch));
        assert_eq!(scratch.len(),16);
        assert_eq!(scratch[0],7);assert_eq!(scratch[14],9);
        b[0]=1;b[(8*6-1)*4]=1;
        assert_eq!(frame_damage(8,6,&a,&b),Some(Damage::Full));
    }
    #[test]
    fn frame_layout_bounds_uploads() {
        assert_eq!(frame_layout(432,72),Some((1728,124416)));
        assert_eq!(frame_layout(0,72),None);
        assert_eq!(frame_layout(4096,4096),None);
        assert_eq!(frame_layout(u32::MAX,72),None);
    }
    #[test]
    fn gdi_frame_has_expected_bgr_channels() {
        let frame=gdi_test_frame(432,72).expect("private DIB");
        assert_eq!(frame.len(),124416);
        assert_eq!(&frame[0..3],&[0x30,0x28,0x20]);
    }
    #[test]
    fn preview_curve_preserves_duration_and_scale() {
        let values:Vec<f32>=(0..=32).map(|i|i as f32).collect();
        let c=preview_curve(&values,32.0);
        assert_eq!(c.len(),97);
        assert_eq!(c[32],0.0);
        assert_eq!(c[48],0.5);
        assert_eq!(c[64],1.0);
        assert_eq!(c[96],1.0);
        assert!(preview_curve(&values,0.0).is_empty());
    }
    #[test]
    fn preview_tiles_are_disjoint_and_inside_surface() {
        let tiles=preview_tiles(432,72);
        assert_eq!(tiles.len(),6);
        for &[x,y,w,h] in &tiles { assert!(x>=0.0 && y>=0.0 && x+w<=432.0 && y+h<=72.0); }
        assert!(tiles.windows(2).all(|p|p[0][0]+p[0][2]<=p[1][0]));
        assert!(preview_tiles(16,16).is_empty());
    }
    #[test]
    fn colorref_channels_and_alpha() {
        let c=color(0x008040ff,1.5);
        assert_eq!(c.r,1.0);
        assert_eq!(c.g,64.0/255.0);
        assert_eq!(c.b,128.0/255.0);
        assert_eq!(c.a,1.0);
    }

    // Opt-in hardware test: resize and update our own private diagnostic
    // window, including invalid input. Does not change shell state.
    #[test]
    #[ignore = "requires a hardware GPU and interactive Windows compositor"]
    fn native_pixel_presenter_resize_and_reuse_smoke() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        use std::ptr::{null,null_mut};
        struct TestWindow(windows_sys::Win32::Foundation::HWND);
        impl Drop for TestWindow {
            fn drop(&mut self){unsafe{DestroyWindow(self.0);}}
        }
        let class:Vec<u16>="STATIC".encode_utf16().chain([0]).collect();
        let h=unsafe{CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP|WS_EX_TOOLWINDOW,
            class.as_ptr(),null(),WS_POPUP,0,0,432,88,
            null_mut(),null_mut(),null_mut(),null())};
        assert!(!h.is_null());
        let window=TestWindow(h);
        let gpu=Gpu::try_new().expect("hardware device");
        let frame=gdi_test_frame(432,72).expect("private DIB");
        let mut presenter=PixelPresenter::new(&gpu,432,72,&frame,true).expect("surface");
        let sample=gpu.attach_surface(HWND(window.0),presenter.surface.clone(),false).expect("target");
        let visual=sample.content.as_ref().unwrap();
        let before=presenter.surface.clone();
        presenter.present(&sample.gpu,visual,432,72,&frame).expect("same size update");
        assert_eq!(before.as_raw(),presenter.surface.as_raw());
        let mut changed=frame.clone();changed[0]=changed[0].wrapping_add(1);
        presenter.present(&sample.gpu,visual,432,72,&changed).expect("partial update");
        assert_eq!(presenter.scratch.len(),4);
        assert!(presenter.present(&sample.gpu,visual,432,72,&[]).is_err());
        let resized=gdi_test_frame(360,64).expect("resized DIB");
        presenter.present(&sample.gpu,visual,360,64,&resized).expect("resized surface");
        assert_eq!((presenter.width,presenter.height),(360,64));
        assert_ne!(before.as_raw(),presenter.surface.as_raw());
        unsafe{sample.gpu.desktop.WaitForCommitCompletion().expect("commit");}
        drop(presenter);
        drop(sample);
        drop(window);
    }

    #[test]
    #[ignore = "requires a hardware GPU and interactive Windows compositor"]
    fn native_live_split_reuses_layers_and_replaces_background(){
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        use std::ptr::{null,null_mut};
        struct TestWindow(windows_sys::Win32::Foundation::HWND);
        impl Drop for TestWindow{fn drop(&mut self){unsafe{DestroyWindow(self.0);}}}
        unsafe{
            let class:Vec<u16>="STATIC".encode_utf16().chain([0]).collect();
            let hwnd=CreateWindowExW(WS_EX_TOOLWINDOW,class.as_ptr(),null(),WS_POPUP,
                0,0,64,32,null_mut(),null_mut(),null_mut(),null());
            assert!(!hwnd.is_null());
            let window=TestWindow(hwnd);
            let mut bg=super::super::FrameBuffer::new(null_mut(),64,32,true).expect("private background");
            let base=vec![42;64*32*4];
            assert!(bg.copy_bgrx(&base));
            let mut frame=base.clone();
            frame[0]=60;
            let (sample,mut presenter)=SplitPresenter::start(Gpu::try_new().expect("hardware GPU"),
                HWND(window.0),bg.dc,1,64,32,&frame,None).expect("live split");
            let before=presenter.foreground_surface.clone();
            let visual=presenter.material_visual.clone();
            assert_eq!(presenter.present(&sample,bg.dc,1,64,32,&frame,None).unwrap(),Damage::None);
            frame[0]=42;
            assert_eq!(presenter.present(&sample,bg.dc,1,64,32,&frame,None).unwrap(),Damage::Region(PixelRect{left:0,top:0,right:1,bottom:1}));
            assert_eq!(presenter.scratch.as_slice(),&[0,0,0,0]);
            assert_eq!(presenter.foreground_surface.as_raw(),before.as_raw());
            assert_eq!(&presenter.buffers.foreground[..4],&[0,0,0,0]);
            let changed=vec![75;64*32*4];
            assert!(bg.copy_bgrx(&changed));
            assert_eq!(presenter.present(&sample,bg.dc,2,64,32,&changed,None).unwrap(),Damage::Full);
            assert_eq!(presenter.buffers.key,2);
            assert_eq!(presenter.material_visual.as_raw(),visual.as_raw());
            assert_ne!(presenter.foreground_surface.as_raw(),before.as_raw());
            sample.gpu.desktop.WaitForCommitCompletion().unwrap();
        }
    }
    #[test]
    #[ignore = "requires a hardware GPU and interactive Windows compositor"]
    fn native_translucent_live_style_and_opacity_smoke(){
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        use std::ptr::{null,null_mut};
        struct TestWindow(windows_sys::Win32::Foundation::HWND);
        impl Drop for TestWindow{fn drop(&mut self){unsafe{DestroyWindow(self.0);}}}
        unsafe{
            assert!(translucent_fallback_probe());
            let class:Vec<u16>="STATIC".encode_utf16().chain([0]).collect();
            let hwnd=CreateWindowExW(WS_EX_TOOLWINDOW|WS_EX_NOREDIRECTIONBITMAP,class.as_ptr(),null(),WS_POPUP,
                0,0,64,32,null_mut(),null_mut(),null_mut(),null());
            assert!(!hwnd.is_null());
            let window=TestWindow(hwnd);
            let mut bg=super::super::FrameBuffer::new(null_mut(),64,32,true).expect("private background");
            let base=vec![42;64*32*4];
            assert!(bg.copy_bgrx(&base));
            let mut frame=base.clone();
            frame[0]=60;
            let (sample,mut presenter)=SplitPresenter::start(Gpu::try_new().expect("hardware GPU"),
                HWND(window.0),bg.dc,1,64,32,&frame,Some(85)).expect("translucent layers");
            let original=presenter.foreground_surface.clone();
            assert_eq!(presenter.present(&sample,bg.dc,1,64,32,&frame,Some(92)).unwrap(),Damage::None);
            assert_eq!(presenter.opacity,Some(92));
            assert_eq!(presenter.opacity_updates,1);
            assert_eq!(presenter.uploads.full,1);
            assert_eq!(presenter.uploads.skipped,1);
            assert_eq!(presenter.material_uploads,1);
            assert_eq!(original.as_raw(),presenter.foreground_surface.as_raw());
            assert!(presenter.present(&sample,bg.dc,1,64,32,&frame,Some(70)).is_err());
            sample.gpu.desktop.WaitForCommitCompletion().unwrap();
            drop(presenter);drop(sample);
            assert!(restore_layered_window(window.0,85));
        }
    }
    #[test]
    #[ignore = "requires a hardware GPU and interactive Windows compositor"]
    fn native_glass_compositor_opacity_smoke(){
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        use std::ptr::{null,null_mut};
        struct TestWindow(windows_sys::Win32::Foundation::HWND);
        impl Drop for TestWindow {fn drop(&mut self){unsafe{DestroyWindow(self.0);}}}
        let class:Vec<u16>="STATIC".encode_utf16().chain([0]).collect();
        let h=unsafe{CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP|WS_EX_TOOLWINDOW,class.as_ptr(),null(),
            WS_POPUP,0,0,432,88,null_mut(),null_mut(),null_mut(),null())};
        assert!(!h.is_null());
        let window=TestWindow(h);
        let sample=Gpu::try_new().expect("hardware GPU").attach_composited_card(HWND(window.0)).expect("glass layers");
        let before=sample.content.as_ref().unwrap().as_raw();
        for key in 1..=3{
            sample.set_material_opacity(glass_opacity(key).unwrap()).expect("opacity commit");
            assert_eq!(before,sample.content.as_ref().unwrap().as_raw());
        }
        assert!(sample.set_material_opacity(f32::NAN).is_err());
        unsafe{sample.gpu.desktop.WaitForCommitCompletion().expect("composition commit");}
    }
    #[test]
    #[ignore = "requires a hardware GPU and interactive Windows compositor"]
    fn native_displacement_surface_smoke(){
        let gpu=Gpu::try_new().expect("hardware device");
        let _surface=gpu.refracted_surface(432,88).expect("native displacement effect");
        unsafe{gpu.desktop.Commit().expect("commit");}
    }
    #[test]
    #[ignore = "requires a hardware GPU and interactive Windows compositor"]
    fn native_gpu_surface_and_visual_tree_smoke() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        use std::ptr::{null,null_mut};
        struct TestWindow(windows_sys::Win32::Foundation::HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) { unsafe { DestroyWindow(self.0); } }
        }
        let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
        let h = unsafe { CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            class.as_ptr(), null(), WS_POPUP,0,0,256,96,
            null_mut(),null_mut(),null_mut(),null()) };
        assert!(!h.is_null(),"could not create dedicated smoke-test HWND");
        let test_window = TestWindow(h);
        let gpu=Gpu::try_new().expect("hardware D3D/D2D device unavailable");
        let sample=unsafe { gpu.attach_sample(HWND(test_window.0)) }.expect("GPU visual tree failed");
        unsafe { sample.gpu.desktop.WaitForCommitCompletion().expect("GPU commit failed"); }
        drop(sample);
        drop(test_window);
    }
}
