//! Live Monitor Screen Stream (DXGI Desktop Duplication + WIC JPEG downscale + GDI BitBlt fallback)
//! Zero idle overhead: capture starts ONLY while a remote client is actively connected to `/remote/screen`.

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use windows::core::{Interface, BOOL};
use windows::Win32::Foundation::{HGLOBAL, LPARAM, RECT, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11Texture2D,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, GetObjectW, ReleaseDC, SelectObject,
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO,
    SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, ICONINFO,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::VARIANT;

use crate::logger;

static ACTIVE_STREAMS: AtomicUsize = AtomicUsize::new(0);

pub fn active_stream_count() -> usize {
    ACTIVE_STREAMS.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorDesc {
    pub index: usize,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
    pub primary: bool,
}

pub fn enumerate_monitors() -> Vec<MonitorDesc> {
    struct EnumCtx {
        list: Vec<(i32, i32, i32, i32, bool)>,
    }
    unsafe extern "system" fn proc_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcMonitor;
            let primary = (mi.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY = 1
            ctx.list.push((
                r.left,
                r.top,
                (r.right - r.left).max(1),
                (r.bottom - r.top).max(1),
                primary,
            ));
        }
        BOOL(1)
    }

    let mut ctx = EnumCtx { list: Vec::new() };
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(proc_cb),
            LPARAM(&mut ctx as *mut EnumCtx as isize),
        );
    }
    ctx.list.sort_by_key(|m| (!m.4, m.0, m.1));
    ctx.list
        .into_iter()
        .enumerate()
        .map(|(i, (x, y, width, height, primary))| MonitorDesc {
            index: i,
            name: if primary {
                format!("Display {} (Primary)", i + 1)
            } else {
                format!("Display {}", i + 1)
            },
            width,
            height,
            x,
            y,
            primary,
        })
        .collect()
}

struct DxgiDuplicator {
    _device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    dupl: IDXGIOutputDuplication,
    staging: Option<ID3D11Texture2D>,
    width: u32,
    height: u32,
    monitor_rect: (i32, i32, i32, i32),
}

impl DxgiDuplicator {
    fn open_for_monitor(mon: &MonitorDesc) -> Result<Self, String> {
        unsafe {
            let factory: IDXGIFactory1 =
                CreateDXGIFactory1().map_err(|e| format!("CreateDXGIFactory1 failed: {e}"))?;
            let mut a_idx = 0u32;
            while let Ok(adapter1) = factory.EnumAdapters1(a_idx) {
                let mut o_idx = 0u32;
                while let Ok(out) = adapter1.EnumOutputs(o_idx) {
                    if let Ok(desc) = out.GetDesc() {
                        let r = desc.DesktopCoordinates;
                        if r.left == mon.x && r.top == mon.y {
                            let adapter_base: IDXGIAdapter = adapter1
                                .cast()
                                .map_err(|e| format!("IDXGIAdapter cast failed: {e}"))?;
                            let mut device = None;
                            let mut ctx = None;
                            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
                            D3D11CreateDevice(
                                Some(&adapter_base),
                                D3D_DRIVER_TYPE_UNKNOWN,
                                windows::Win32::Foundation::HMODULE::default(),
                                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                                Some(&levels),
                                D3D11_SDK_VERSION,
                                Some(&mut device),
                                None,
                                Some(&mut ctx),
                            )
                            .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;

                            let device = device.ok_or_else(|| "No D3D11 device".to_string())?;
                            let ctx = ctx.ok_or_else(|| "No D3D11 context".to_string())?;
                            let out1: IDXGIOutput1 = out
                                .cast()
                                .map_err(|e| format!("IDXGIOutput1 cast failed: {e}"))?;
                            let dupl = out1
                                .DuplicateOutput(&device)
                                .map_err(|e| format!("DuplicateOutput failed: {e}"))?;

                            return Ok(Self {
                                _device: device,
                                ctx,
                                dupl,
                                staging: None,
                                width: mon.width.max(1) as u32,
                                height: mon.height.max(1) as u32,
                                monitor_rect: (mon.x, mon.y, mon.width.max(1), mon.height.max(1)),
                            });
                        }
                    }
                    o_idx += 1;
                }
                a_idx += 1;
            }
            Err(format!("No matching DXGI output for monitor at ({}, {})", mon.x, mon.y))
        }
    }

    fn capture_bgra(&mut self, timeout_ms: u32, dst_bgra: &mut Vec<u8>) -> Result<Option<(u32, u32)>, String> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res_opt: Option<IDXGIResourceLike> = None;
            let mut desktop_res = None;
            let hr = self.dupl.AcquireNextFrame(timeout_ms, &mut info, &mut desktop_res);
            let _ = &mut res_opt;
            if let Err(e) = hr {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(None);
                }
                if e.code() == DXGI_ERROR_ACCESS_LOST {
                    return Err("DXGI_ERROR_ACCESS_LOST".into());
                }
                return Err(format!("AcquireNextFrame failed: {e}"));
            }

            struct FrameRelease<'a>(&'a IDXGIOutputDuplication);
            impl<'a> Drop for FrameRelease<'a> {
                fn drop(&mut self) {
                    unsafe {
                        let _ = self.0.ReleaseFrame();
                    }
                }
            }
            let _rel = FrameRelease(&self.dupl);

            let res = desktop_res.ok_or_else(|| "Empty DXGI desktop resource".to_string())?;
            let tex: ID3D11Texture2D = res
                .cast()
                .map_err(|e| format!("Desktop texture cast failed: {e}"))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            self.width = desc.Width.max(1);
            self.height = desc.Height.max(1);

            let need_new = self.staging.as_ref().is_none_or(|st| {
                let mut sd = D3D11_TEXTURE2D_DESC::default();
                st.GetDesc(&mut sd);
                sd.Width != desc.Width || sd.Height != desc.Height
            });
            if need_new {
                let mut sdesc = desc;
                sdesc.Usage = D3D11_USAGE_STAGING;
                sdesc.BindFlags = 0;
                sdesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                sdesc.MiscFlags = 0;
                let mut st_opt = None;
                self._device
                    .CreateTexture2D(&sdesc, None, Some(&mut st_opt))
                    .map_err(|e| format!("CreateTexture2D staging failed: {e}"))?;
                self.staging = st_opt;
            }
            let staging = self.staging.as_ref().unwrap();
            let src_res: ID3D11Resource = tex.cast().map_err(|e| format!("src cast: {e}"))?;
            let dst_res: ID3D11Resource = staging.cast().map_err(|e| format!("dst cast: {e}"))?;
            self.ctx.CopyResource(&dst_res, &src_res);

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(&dst_res, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| format!("Map staging failed: {e}"))?;

            let w = self.width as usize;
            let h = self.height as usize;
            let row_bytes = w * 4;
            dst_bgra.resize(row_bytes * h, 0);
            let src_ptr = mapped.pData as *const u8;
            let pitch = mapped.RowPitch as usize;
            for y in 0..h {
                let srow = std::slice::from_raw_parts(src_ptr.add(y * pitch), row_bytes);
                let drow = &mut dst_bgra[y * row_bytes..(y + 1) * row_bytes];
                drow.copy_from_slice(srow);
            }
            self.ctx.Unmap(&dst_res, 0);
            Ok(Some((self.width, self.height)))
        }
    }
}

struct IDXGIResourceLike;

fn capture_gdi_monitor_bgra(mon: &MonitorDesc, dst_bgra: &mut Vec<u8>) -> Result<(u32, u32), String> {
    let w = mon.width.max(1);
    let h = mon.height.max(1);
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err("GetDC(None) failed".into());
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        let old = SelectObject(mem_dc, bmp.into());
        let blit_ok = BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), mon.x, mon.y, SRCCOPY).is_ok();

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        dst_bgra.resize((w as usize) * (h as usize) * 4, 0);
        if blit_ok {
            let _ = GetDIBits(
                mem_dc,
                bmp,
                0,
                h as u32,
                Some(dst_bgra.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
        }
        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
        if !blit_ok {
            return Err("GDI BitBlt failed".into());
        }
        Ok((w as u32, h as u32))
    }
}

fn downscale_bgra_to_bgr24(
    src_bgra: &[u8],
    src_w: u32,
    src_h: u32,
    max_w: u32,
    bgr_out: &mut Vec<u8>,
) -> (u32, u32) {
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    let (dw, dh) = if sw > max_w && max_w >= 64 {
        let ratio = max_w as f64 / sw as f64;
        let nh = ((sh as f64 * ratio).round() as u32).max(2) & !1;
        (max_w & !1, nh)
    } else {
        (sw, sh)
    };
    bgr_out.resize((dw as usize) * (dh as usize) * 3, 0);
    for dy in 0..dh as usize {
        let sy = ((dy * sh as usize) / dh as usize).min(sh as usize - 1);
        let srow = sy * sw as usize * 4;
        let drow = dy * dw as usize * 3;
        for dx in 0..dw as usize {
            let sx = ((dx * sw as usize) / dw as usize).min(sw as usize - 1);
            let sp = srow + sx * 4;
            let dp = drow + dx * 3;
            bgr_out[dp] = src_bgra[sp];
            bgr_out[dp + 1] = src_bgra[sp + 1];
            bgr_out[dp + 2] = src_bgra[sp + 2];
        }
    }
    (dw, dh)
}

fn encode_bgr24_jpeg(
    factory: &IWICImagingFactory,
    w: u32,
    h: u32,
    bgr: &[u8],
    quality: u8,
) -> Result<Vec<u8>, String> {
    if w == 0 || h == 0 || bgr.len() < (w as usize * h as usize * 3) {
        return Err("Invalid BGR24 dimensions".into());
    }
    unsafe {
        let bmp = factory
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat24bppBGR, w * 3, bgr)
            .map_err(|e| format!("WIC CreateBitmapFromMemory: {e}"))?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
            .map_err(|e| format!("CreateStreamOnHGlobal: {e}"))?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| format!("CreateEncoder JPEG: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("Encoder Init: {e}"))?;

        let mut frame = None;
        let mut props: Option<IPropertyBag2> = None;
        encoder
            .CreateNewFrame(&mut frame, &mut props)
            .map_err(|e| format!("CreateNewFrame: {e}"))?;
        let frame = frame.ok_or_else(|| "No JPEG frame".to_string())?;
        if let Some(bag) = props {
            let q_f = (quality.clamp(25, 95) as f32) / 100.0;
            let name_w: Vec<u16> = "ImageQuality\0".encode_utf16().collect();
            let pb = PROPBAG2 {
                pstrName: windows::core::PWSTR(name_w.as_ptr() as *mut _),
                ..Default::default()
            };
            let val = VARIANT::from(q_f);
            let _ = bag.Write(1, &pb, &val);
            let _ = frame.Initialize(Some(&bag));
        } else {
            frame.Initialize(None).map_err(|e| format!("Frame Init: {e}"))?;
        }
        frame.SetSize(w, h).map_err(|e| format!("SetSize: {e}"))?;
        frame
            .WriteSource(&bmp, std::ptr::null())
            .map_err(|e| format!("WriteSource: {e}"))?;
        frame.Commit().map_err(|e| format!("Frame Commit: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("Encoder Commit: {e}"))?;

        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| format!("Seek: {e}"))?;
        let mut stat = STATSTG::default();
        stream
            .Stat(&mut stat, STATFLAG_NONAME)
            .map_err(|e| format!("Stat: {e}"))?;
        let sz = stat.cbSize as usize;
        let mut out = vec![0u8; sz];
        let mut read = 0u32;
        let _ = stream
            .Read(out.as_mut_ptr() as *mut _, sz as u32, Some(&mut read))
            .ok();
        out.truncate(read as usize);
        Ok(out)
    }
}

pub fn probe_dxgi_health() -> (bool, String, usize) {
    let mons = enumerate_monitors();
    let count = mons.len();
    let Some(first) = mons.first() else {
        return (false, "No displays detected".into(), 0);
    };
    match DxgiDuplicator::open_for_monitor(first) {
        Ok(_) => (true, "DXGI Desktop Duplication".into(), count),
        Err(e) => (true, format!("GDI Fallback ({e})"), count),
    }
}

struct ComInitGuard(bool);
impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn draw_fallback_arrow_cursor(bgra: &mut [u8], w: u32, h: u32, px: i32, py: i32) {
    // Crisp 12x18 standard pointer shape (0=transparent, 1=black outline, 2=white fill)
    const SPRITE: [&str; 18] = [
        "1...........",
        "11..........",
        "121.........",
        "1221........",
        "12221.......",
        "122221......",
        "1222221.....",
        "12222221....",
        "122222221...",
        "1222222221..",
        "12222211111.",
        "1221221.....",
        "121.1221....",
        "11..1221....",
        "1....1221...",
        ".....1221...",
        "......11....",
        "............",
    ];
    for (dy, row) in SPRITE.iter().enumerate() {
        let yy = py + dy as i32;
        if yy < 0 || yy >= h as i32 {
            continue;
        }
        for (dx, ch) in row.bytes().enumerate() {
            if ch == b'.' {
                continue;
            }
            let xx = px + dx as i32;
            if xx < 0 || xx >= w as i32 {
                continue;
            }
            let off = ((yy as usize * w as usize) + xx as usize) * 4;
            if off + 3 < bgra.len() {
                if ch == b'1' {
                    bgra[off] = 10;
                    bgra[off + 1] = 10;
                    bgra[off + 2] = 12;
                } else {
                    bgra[off] = 250;
                    bgra[off + 1] = 250;
                    bgra[off + 2] = 252;
                }
                bgra[off + 3] = 255;
            }
        }
    }
}

/// Composites the live Windows mouse cursor directly onto a full-res monitor BGRA buffer.
unsafe fn composite_cursor_onto_bgra(mon: &MonitorDesc, bgra: &mut [u8], w: u32, h: u32) {
    if w == 0 || h == 0 || bgra.len() < (w as usize * h as usize * 4) {
        return;
    }
    let mut ci = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    if GetCursorInfo(&mut ci).is_err() || (ci.flags.0 & CURSOR_SHOWING.0) == 0 || ci.hCursor.is_invalid() {
        return;
    }

    let mut ii = ICONINFO::default();
    let mut hot_x = 0i32;
    let mut hot_y = 0i32;
    let mut cw = 32i32;
    let mut ch = 32i32;
    let has_info = GetIconInfo(ci.hCursor.into(), &mut ii).is_ok();
    if has_info {
        hot_x = ii.xHotspot as i32;
        hot_y = ii.yHotspot as i32;
        let bmp_probe = if !ii.hbmColor.is_invalid() { ii.hbmColor } else { ii.hbmMask };
        if !bmp_probe.is_invalid() {
            let mut bm = BITMAP::default();
            if GetObjectW(bmp_probe.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) > 0 {
                cw = bm.bmWidth.clamp(16, 64);
                let raw_h = if ii.hbmColor.is_invalid() && bm.bmHeight >= 2 * cw {
                    bm.bmHeight / 2
                } else {
                    bm.bmHeight
                };
                ch = raw_h.clamp(16, 64);
            }
        }
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor.into());
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask.into());
        }
    }

    let origin_x = ci.ptScreenPos.x - mon.x - hot_x;
    let origin_y = ci.ptScreenPos.y - mon.y - hot_y;
    if origin_x >= w as i32 || origin_y >= h as i32 || origin_x + cw <= 0 || origin_y + ch <= 0 {
        return;
    }

    // Render cursor onto black AND white 32bpp DIBs to recover accurate alpha even for XOR/monochrome I-beams.
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cw,
            biHeight: -ch,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let screen_dc = GetDC(None);
    let mem_dc = CreateCompatibleDC(Some(screen_dc));
    if mem_dc.is_invalid() {
        let _ = ReleaseDC(None, screen_dc);
        draw_fallback_arrow_cursor(bgra, w, h, ci.ptScreenPos.x - mon.x, ci.ptScreenPos.y - mon.y);
        return;
    }

    let mut blk_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut wht_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let blk_bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut blk_ptr, None, 0);
    let wht_bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut wht_ptr, None, 0);

    let mut blended_any = false;
    if let (Ok(hb), Ok(hw)) = (&blk_bmp, &wht_bmp) {
        if !blk_ptr.is_null() && !wht_ptr.is_null() {
            let px_count = (cw * ch) as usize;
            let blk_slice = std::slice::from_raw_parts_mut(blk_ptr as *mut u8, px_count * 4);
            let wht_slice = std::slice::from_raw_parts_mut(wht_ptr as *mut u8, px_count * 4);
            blk_slice.fill(0);
            wht_slice.fill(255);

            let old = SelectObject(mem_dc, (*hb).into());
            let ok_blk = DrawIconEx(mem_dc, 0, 0, ci.hCursor.into(), cw, ch, 0, None, DI_NORMAL).is_ok();
            SelectObject(mem_dc, (*hw).into());
            let ok_wht = DrawIconEx(mem_dc, 0, 0, ci.hCursor.into(), cw, ch, 0, None, DI_NORMAL).is_ok();
            SelectObject(mem_dc, old);

            if ok_blk && ok_wht {
                for py in 0..ch {
                    let dy = origin_y + py;
                    if dy < 0 || dy >= h as i32 {
                        continue;
                    }
                    for px in 0..cw {
                        let dx = origin_x + px;
                        if dx < 0 || dx >= w as i32 {
                            continue;
                        }
                        let si = ((py * cw + px) * 4) as usize;
                        let bb = blk_slice[si] as i32;
                        let bg = blk_slice[si + 1] as i32;
                        let br = blk_slice[si + 2] as i32;
                        let ba = blk_slice[si + 3] as i32;

                        let wb = wht_slice[si] as i32;
                        let wg = wht_slice[si + 1] as i32;
                        let wr = wht_slice[si + 2] as i32;

                        // Diff across white vs black backdrop yields background transmittance.
                        let avg_diff = ((wb - bb) + (wg - bg) + (wr - br)) / 3;
                        let a = if ba > 0 {
                            ba.clamp(0, 255)
                        } else {
                            (255 - avg_diff).clamp(0, 255)
                        };
                        if a == 0 {
                            continue;
                        }
                        blended_any = true;
                        let di = ((dy as usize * w as usize) + dx as usize) * 4;
                        let inv_a = 255 - a;
                        // Source on black already equals (rgb * a / 255) for alpha cursors or straight RGB for opaque parts
                        let src_b = if ba > 0 { bb } else { (bb * a / 255).clamp(0, 255) };
                        let src_g = if ba > 0 { bg } else { (bg * a / 255).clamp(0, 255) };
                        let src_r = if ba > 0 { br } else { (br * a / 255).clamp(0, 255) };
                        bgra[di] = (src_b + (bgra[di] as i32 * inv_a) / 255).clamp(0, 255) as u8;
                        bgra[di + 1] = (src_g + (bgra[di + 1] as i32 * inv_a) / 255).clamp(0, 255) as u8;
                        bgra[di + 2] = (src_r + (bgra[di + 2] as i32 * inv_a) / 255).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }

    if let Ok(hb) = blk_bmp {
        let _ = DeleteObject(hb.into());
    }
    if let Ok(hw) = wht_bmp {
        let _ = DeleteObject(hw.into());
    }
    let _ = DeleteDC(mem_dc);
    let _ = ReleaseDC(None, screen_dc);

    if !blended_any {
        draw_fallback_arrow_cursor(bgra, w, h, ci.ptScreenPos.x - mon.x, ci.ptScreenPos.y - mon.y);
    }
}

/// Captures a single clean JPEG screenshot of `monitor_idx` using DXGI (with GDI fallback).
pub fn capture_monitor_screenshot_jpeg(
    monitor_idx: usize,
    quality: u8,
    max_width: u32,
) -> Result<Vec<u8>, String> {
    let mons = enumerate_monitors();
    let mon = mons
        .get(monitor_idx)
        .or_else(|| mons.first())
        .cloned()
        .ok_or_else(|| "No monitor found".to_string())?;
    let q = quality.clamp(35, 95);
    let max_w = if max_width == 0 {
        0
    } else {
        max_width.clamp(320, 3840)
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("COM init failed: {hr:?}"));
        }
        let _com_guard = ComInitGuard(should_uninit);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory failed: {e}"))?;

        let mut raw_bgra = Vec::<u8>::new();
        let (gw, gh) = capture_gdi_monitor_bgra(&mon, &mut raw_bgra)?;
        composite_cursor_onto_bgra(&mon, &mut raw_bgra, gw, gh);
        let mut bgr_buf = Vec::<u8>::new();
        let (dw, dh) = downscale_bgra_to_bgr24(&raw_bgra, gw, gh, max_w, &mut bgr_buf);
        encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q)
    }
}

pub fn stream_monitor_mjpeg(
    stream: &mut TcpStream,
    monitor_idx: usize,
    fps: u32,
    quality: u8,
    max_width: u32,
    chunked_enc_key: Option<[u8; 32]>,
) {
    struct StreamGuard;
    impl Drop for StreamGuard {
        fn drop(&mut self) {
            ACTIVE_STREAMS.fetch_sub(1, Ordering::Relaxed);
        }
    }
    ACTIVE_STREAMS.fetch_add(1, Ordering::Relaxed);
    let _active_guard = StreamGuard;

    let mons = enumerate_monitors();
    let Some(mon) = mons.get(monitor_idx).or_else(|| mons.first()).cloned() else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };

    let fps_clamped = fps.clamp(3, 24);
    let frame_period = Duration::from_millis((1000 / fps_clamped) as u64);
    let q = quality.clamp(30, 92);
    let max_w = max_width.clamp(320, 1920);

    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return;
        }
        let _com_guard = ComInitGuard(should_uninit);

        let wic: IWICImagingFactory =
            match CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) {
                Ok(f) => f,
                Err(_) => return,
            };

        let mut dupl = DxgiDuplicator::open_for_monitor(&mon).ok();
        logger::event(&format!(
            "[screen-stream] started monitor {} ({}x{}, backend={}, fps={}, q={})",
            mon.index,
            mon.width,
            mon.height,
            if dupl.is_some() { "DXGI" } else { "GDI" },
            fps_clamped,
            q
        ));

        let hdr = if chunked_enc_key.is_some() {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nX-Nens-Orig-Content-Type: multipart/x-mixed-replace; boundary=nensframe\r\nX-Nens-Stream-Enc: {}\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n",
                crate::widgets::phone_drop::STREAM_ENC_HEADER_VALUE
            )
        } else {
            "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=nensframe\r\nCache-Control: no-cache, no-store\r\nConnection: close\r\n\r\n".to_string()
        };
        if stream.write_all(hdr.as_bytes()).is_err() {
            return;
        }
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let mut raw_bgra = Vec::<u8>::with_capacity((mon.width.max(1) * mon.height.max(1) * 4) as usize);
        let mut last_dims = (mon.width.max(1) as u32, mon.height.max(1) as u32);
        let mut bgr_buf = Vec::<u8>::new();
        let mut last_jpeg: Option<Vec<u8>> = None;

        // Seed initial frame with GDI so client immediately gets frame #0 even on an idle DXGI desktop!
        if let Ok((gw, gh)) = capture_gdi_monitor_bgra(&mon, &mut raw_bgra) {
            last_dims = (gw, gh);
            composite_cursor_onto_bgra(&mon, &mut raw_bgra, gw, gh);
            let (dw, dh) = downscale_bgra_to_bgr24(&raw_bgra, gw, gh, max_w, &mut bgr_buf);
            if let Ok(jpg) = encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q) {
                last_jpeg = Some(jpg);
            }
        }

        loop {
            let t0 = Instant::now();
            let mut got_new = false;

            if let Some(ref mut d) = dupl {
                let _ = d.monitor_rect;
                match d.capture_bgra(50, &mut raw_bgra) {
                    Ok(Some((w, h))) => {
                        last_dims = (w, h);
                        got_new = true;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        dupl = DxgiDuplicator::open_for_monitor(&mon).ok();
                    }
                }
            }
            if !got_new && dupl.is_none() {
                if let Ok((gw, gh)) = capture_gdi_monitor_bgra(&mon, &mut raw_bgra) {
                    last_dims = (gw, gh);
                    got_new = true;
                }
            }

            if got_new && !raw_bgra.is_empty() {
                composite_cursor_onto_bgra(&mon, &mut raw_bgra, last_dims.0, last_dims.1);
                let (dw, dh) =
                    downscale_bgra_to_bgr24(&raw_bgra, last_dims.0, last_dims.1, max_w, &mut bgr_buf);
                if let Ok(jpg) = encode_bgr24_jpeg(&wic, dw, dh, &bgr_buf, q) {
                    last_jpeg = Some(jpg);
                }
            }

            if let Some(ref jpg) = last_jpeg {
                let part_hdr = format!(
                    "--nensframe\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                    jpg.len()
                );
                if let Some(ref key) = chunked_enc_key {
                    let mut frame_buf = Vec::with_capacity(part_hdr.len() + jpg.len() + 2);
                    frame_buf.extend_from_slice(part_hdr.as_bytes());
                    frame_buf.extend_from_slice(jpg);
                    frame_buf.extend_from_slice(b"\r\n");
                    let mut write_ok = true;
                    for chunk in frame_buf.chunks(65_536) {
                        if crate::widgets::phone_drop::write_chunked_aes_gcm_frame(stream, key, chunk).is_err() {
                            write_ok = false;
                            break;
                        }
                    }
                    if !write_ok || stream.flush().is_err() {
                        break;
                    }
                } else if stream.write_all(part_hdr.as_bytes()).is_err()
                    || stream.write_all(jpg).is_err()
                    || stream.write_all(b"\r\n").is_err()
                    || stream.flush().is_err()
                {
                    break;
                }
            }

            let elapsed = t0.elapsed();
            if elapsed < frame_period {
                std::thread::sleep(frame_period - elapsed);
            }
        }
        logger::event("[screen-stream] client disconnected");
    }
}
