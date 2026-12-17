//! Experimental Direct3D 11 -> DXGI -> Direct2D -> DirectComposition path.
//! Only constructed by the opt-in test. The live shell retains GDI.
//! No window capture, injection, new service or changes to system configuration.
#![allow(dead_code)]
use windows::core::{Interface, Result, Error};
use windows::Win32::{
    Foundation::{HMODULE, HWND, POINT, E_FAIL, E_INVALIDARG},
    Graphics::{
        Direct3D::D3D_DRIVER_TYPE_HARDWARE,
        Direct3D11::{D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION},
        Direct2D::{D2D1CreateDevice, ID2D1Device, ID2D1DeviceContext, D2D1_ROUNDED_RECT, Common::{D2D1_COLOR_F,D2D_RECT_F}},
        DirectComposition::{DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionSurface, IDCompositionTarget, IDCompositionVisual2},
        Dxgi::{IDXGIAdapter, IDXGIDevice, Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ALPHA_MODE_PREMULTIPLIED}},
    },
};
use super::compositor::animation_on;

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
    fn card(&self, width: u32, height: u32, bg: u32) -> Result<IDCompositionSurface> {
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
        let surface = self.card(240,64,0x302820)?;
        let root = unsafe { self.desktop.CreateVisual()? };
        let visual = unsafe { self.desktop.CreateVisual()? };
        let animation = animation_on(&self.desktop, &[0.0, 12.0, 0.0], 0.42)
            .ok_or_else(|| Error::from_hresult(E_FAIL))?;
        unsafe {
            visual.SetContent(&surface)?;
            visual.SetOffsetY(&animation)?;
            root.AddVisual(&visual,true,None::<&windows::Win32::Graphics::DirectComposition::IDCompositionVisual>)?;
            let target = self.desktop.CreateTargetForHwnd(hwnd,true)?;
            target.SetRoot(&root)?;
            self.desktop.Commit()?;
            Ok(Sample { gpu:self, target, _root:root, _visual:visual, _surface:surface, _animation:animation })
        }
    }
}

fn color(c: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r:(c & 255) as f32/255.0, g:((c>>8)&255) as f32/255.0,
        b:((c>>16)&255) as f32/255.0, a:alpha.clamp(0.0,1.0) }
}

struct Sample {
    gpu: Gpu,
    target: IDCompositionTarget,
    _root: IDCompositionVisual2,
    _visual: IDCompositionVisual2,
    _surface: IDCompositionSurface,
    _animation: windows::Win32::Graphics::DirectComposition::IDCompositionAnimation,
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
    fn colorref_channels_and_alpha() {
        let c=color(0x008040ff,1.5);
        assert_eq!(c.r,1.0);
        assert_eq!(c.g,64.0/255.0);
        assert_eq!(c.b,128.0/255.0);
        assert_eq!(c.a,1.0);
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
