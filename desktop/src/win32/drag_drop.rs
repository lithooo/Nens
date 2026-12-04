//! Native OLE Drag-and-Drop support:
//! - IDropTarget (`RegisterDragDrop`) for dropping files onto Shelf or images onto Gemini AI tab
//!   (stores path references only for Shelf; zero file contents buffered into RAM).
//! - IDropSource + IDataObject (`CF_HDROP` + `DoDragDrop`) for dragging files OUT of the Shelf.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use windows::core::{implement, BOOL, HRESULT, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    COLORREF, DRAGDROP_E_INVALIDHWND, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP,
    DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, E_INVALIDARG, E_NOTIMPL, E_UNEXPECTED,
    HGLOBAL, HWND, LPARAM, POINT, POINTL, SIZE, S_FALSE, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeMedianCut,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumFORMATETC_Impl,
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0,
    TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{
    DoDragDrop, ReleaseStgMedium, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, DragQueryFileW, IDragSourceHelper, DROPFILES, HDROP, SHDRAGIMAGE,
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, PostMessageW, DI_NORMAL,
};

use crate::logger;

pub const WM_APP_DRAG_ENTER: u32 = 0x8000 + 25;
pub const WM_APP_DRAG_LEAVE: u32 = 0x8000 + 26;
pub const WM_APP_FILES_DROPPED: u32 = 0x8000 + 27;
pub const WM_APP_DRAG_OVER: u32 = 0x8000 + 59;

const CF_HDROP_FORMAT: u16 = 15;
const MK_LBUTTON_FLAG: u32 = 0x0001;

#[derive(Debug, Default, Clone)]
pub struct DropMailbox {
    pub paths: Vec<PathBuf>,
    pub hover_screen_pt: Option<(i32, i32)>,
    pub valid_hdrop: bool,
}

#[implement(IDropTarget)]
pub struct NotchDropTarget {
    hwnd_raw: usize,
    mailbox: Arc<Mutex<DropMailbox>>,
}

impl NotchDropTarget {
    pub fn new(hwnd: HWND, mailbox: Arc<Mutex<DropMailbox>>) -> Self {
        Self {
            hwnd_raw: hwnd.0 as usize,
            mailbox,
        }
    }

    fn has_hdrop(data: &IDataObject) -> bool {
        let fmt = FORMATETC {
            cfFormat: CF_HDROP_FORMAT,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        unsafe { data.QueryGetData(&fmt).is_ok() }
    }

    fn extract_paths(data: &IDataObject) -> Vec<PathBuf> {
        let fmt = FORMATETC {
            cfFormat: CF_HDROP_FORMAT,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let mut paths = Vec::new();
        unsafe {
            let Ok(mut medium) = data.GetData(&fmt) else {
                return paths;
            };
            let hdrop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            for idx in 0..count {
                let len = DragQueryFileW(hdrop, idx, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                DragQueryFileW(hdrop, idx, Some(&mut buf));
                paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])));
            }
            windows::Win32::System::Ole::ReleaseStgMedium(&mut medium);
        }
        paths
    }
}

impl IDropTarget_Impl for NotchDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: windows_core::Ref<IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let valid = pdataobj.as_ref().map(NotchDropTarget::has_hdrop).unwrap_or(false);
        if let Ok(mut g) = self.mailbox.lock() {
            g.valid_hdrop = valid;
            g.hover_screen_pt = if valid { Some((pt.x, pt.y)) } else { None };
        }
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if valid {
                    DROPEFFECT_COPY | DROPEFFECT_LINK
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
        if valid {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as _)),
                    WM_APP_DRAG_ENTER,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let mut valid = true;
        let mut notify = false;
        if let Ok(mut g) = self.mailbox.lock() {
            valid = g.valid_hdrop;
            if valid {
                let prev = g.hover_screen_pt;
                if prev.map_or(true, |(px, py)| (px - pt.x).abs() >= 4 || (py - pt.y).abs() >= 4) {
                    g.hover_screen_pt = Some((pt.x, pt.y));
                    notify = true;
                }
            }
        }
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if valid {
                    DROPEFFECT_COPY | DROPEFFECT_LINK
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
        if notify && valid {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as _)),
                    WM_APP_DRAG_OVER,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows_core::Result<()> {
        if let Ok(mut g) = self.mailbox.lock() {
            g.valid_hdrop = false;
            g.hover_screen_pt = None;
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd_raw as _)),
                WM_APP_DRAG_LEAVE,
                WPARAM(0),
                LPARAM(0),
            );
        }
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: windows_core::Ref<IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows_core::Result<()> {
        let paths = pdataobj
            .as_ref()
            .map(NotchDropTarget::extract_paths)
            .unwrap_or_default();
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if paths.is_empty() {
                    DROPEFFECT_NONE
                } else {
                    DROPEFFECT_COPY
                };
            }
        }
        if !paths.is_empty() {
            if let Ok(mut g) = self.mailbox.lock() {
                g.paths.extend(paths);
            }
            unsafe {
                let packed = ((pt.y as i16 as u16 as usize) << 16) | (pt.x as i16 as u16 as usize);
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as _)),
                    WM_APP_FILES_DROPPED,
                    WPARAM(packed),
                    LPARAM(0),
                );
            }
        } else {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as _)),
                    WM_APP_DRAG_LEAVE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        Ok(())
    }
}

#[implement(IDropSource)]
struct NotchDropSource;

impl IDropSource_Impl for NotchDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if (grfkeystate.0 & MK_LBUTTON_FLAG) == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IEnumFORMATETC)]
struct MultiFormatEnum {
    formats: Vec<FORMATETC>,
    index: Mutex<usize>,
}

impl IEnumFORMATETC_Impl for MultiFormatEnum_Impl {
    fn Next(&self, celt: u32, rgelt: *mut FORMATETC, pceltfetched: *mut u32) -> HRESULT {
        if celt == 0 {
            return S_OK;
        }
        if rgelt.is_null() {
            return E_UNEXPECTED;
        }
        let mut idx = match self.index.lock() {
            Ok(g) => g,
            Err(_) => return E_UNEXPECTED,
        };
        let mut fetched = 0u32;
        while fetched < celt && *idx < self.formats.len() {
            unsafe {
                *rgelt.add(fetched as usize) = self.formats[*idx];
            }
            *idx += 1;
            fetched += 1;
        }
        if !pceltfetched.is_null() {
            unsafe {
                *pceltfetched = fetched;
            }
        }
        if fetched == celt { S_OK } else { S_FALSE }
    }

    fn Skip(&self, celt: u32) -> windows_core::Result<()> {
        let mut idx = self.index.lock().map_err(|_| windows_core::Error::from(E_UNEXPECTED))?;
        let next = (*idx).saturating_add(celt as usize);
        let exhausted = next > self.formats.len();
        *idx = next.min(self.formats.len());
        if exhausted {
            Err(S_FALSE.into())
        } else {
            Ok(())
        }
    }

    fn Reset(&self) -> windows_core::Result<()> {
        let mut idx = self.index.lock().map_err(|_| windows_core::Error::from(E_UNEXPECTED))?;
        *idx = 0;
        Ok(())
    }

    fn Clone(&self) -> windows_core::Result<IEnumFORMATETC> {
        let idx = self.index.lock().map(|g| *g).unwrap_or(0);
        Ok(MultiFormatEnum {
            formats: self.formats.clone(),
            index: Mutex::new(idx),
        }
        .into())
    }
}

#[implement(IDataObject)]
struct HdropDataObject {
    paths: Vec<PathBuf>,
    extra_data: Mutex<Vec<(FORMATETC, STGMEDIUM)>>,
}

impl Drop for HdropDataObject {
    fn drop(&mut self) {
        if let Ok(mut items) = self.extra_data.lock() {
            for (_, med) in items.iter_mut() {
                unsafe { ReleaseStgMedium(med) };
            }
            items.clear();
        }
    }
}

fn clone_hglobal(src: HGLOBAL) -> windows_core::Result<HGLOBAL> {
    unsafe {
        let sz = GlobalSize(src);
        if sz == 0 {
            return Err(E_UNEXPECTED.into());
        }
        let dst = GlobalAlloc(GMEM_MOVEABLE, sz)?;
        let sp = GlobalLock(src);
        let dp = GlobalLock(dst);
        if !sp.is_null() && !dp.is_null() {
            std::ptr::copy_nonoverlapping(sp as *const u8, dp as *mut u8, sz);
        }
        let _ = GlobalUnlock(src);
        let _ = GlobalUnlock(dst);
        Ok(dst)
    }
}

fn clone_stgmedium(_fmt: &FORMATETC, src: &STGMEDIUM) -> windows_core::Result<STGMEDIUM> {
    unsafe {
        if src.tymed == TYMED_HGLOBAL.0 as u32 {
            let dup = clone_hglobal(src.u.hGlobal)?;
            return Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: dup },
                pUnkForRelease: std::mem::ManuallyDrop::new(None),
            });
        }
        Err(DV_E_FORMATETC.into())
    }
}

impl IDataObject_Impl for HdropDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> windows_core::Result<STGMEDIUM> {
        if pformatetcin.is_null() {
            return Err(DV_E_FORMATETC.into());
        }
        let fmt = unsafe { &*pformatetcin };
        if fmt.cfFormat == CF_HDROP_FORMAT && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0 {
            let hglobal = build_hdrop_hglobal(&self.paths)?;
            return Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: std::mem::ManuallyDrop::new(None),
            });
        }
        if let Ok(items) = self.extra_data.lock() {
            for (stored_fmt, stored_med) in items.iter() {
                if stored_fmt.cfFormat == fmt.cfFormat
                    && stored_fmt.dwAspect == fmt.dwAspect
                    && stored_fmt.lindex == fmt.lindex
                    && (stored_fmt.tymed & fmt.tymed) != 0
                {
                    return clone_stgmedium(stored_fmt, stored_med);
                }
            }
        }
        Err(DV_E_FORMATETC.into())
    }

    fn GetDataHere(&self, _pformatetc: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if pformatetc.is_null() {
            return DV_E_FORMATETC;
        }
        let fmt = unsafe { &*pformatetc };
        if fmt.cfFormat == CF_HDROP_FORMAT && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0 {
            return S_OK;
        }
        if let Ok(items) = self.extra_data.lock() {
            for (stored_fmt, _) in items.iter() {
                if stored_fmt.cfFormat == fmt.cfFormat
                    && stored_fmt.dwAspect == fmt.dwAspect
                    && stored_fmt.lindex == fmt.lindex
                    && (stored_fmt.tymed & fmt.tymed) != 0
                {
                    return S_OK;
                }
            }
        }
        DV_E_FORMATETC
    }

    fn GetCanonicalFormatEtc(
        &self,
        pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetcout.is_null() && !pformatectin.is_null() {
            unsafe {
                *pformatetcout = *pformatectin;
                (*pformatetcout).ptd = std::ptr::null_mut();
            }
        }
        windows::Win32::Foundation::DATA_S_SAMEFORMATETC
    }

    fn SetData(
        &self,
        pformatetc: *const FORMATETC,
        pmedium: *const STGMEDIUM,
        frelease: BOOL,
    ) -> windows_core::Result<()> {
        if pformatetc.is_null() || pmedium.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let mut fmt = unsafe { *pformatetc };
        fmt.ptd = std::ptr::null_mut();
        let med = if frelease.as_bool() {
            unsafe { std::ptr::read(pmedium) }
        } else {
            clone_stgmedium(&fmt, unsafe { &*pmedium })?
        };
        if let Ok(mut items) = self.extra_data.lock() {
            for (sf, sm) in items.iter_mut() {
                if sf.cfFormat == fmt.cfFormat
                    && sf.dwAspect == fmt.dwAspect
                    && sf.lindex == fmt.lindex
                {
                    unsafe { ReleaseStgMedium(sm) };
                    *sf = fmt;
                    *sm = med;
                    return Ok(());
                }
            }
            items.push((fmt, med));
        }
        Ok(())
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> windows_core::Result<IEnumFORMATETC> {
        if dwdirection != 1 {
            return Err(E_NOTIMPL.into());
        }
        let mut formats = vec![FORMATETC {
            cfFormat: CF_HDROP_FORMAT,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        }];
        if let Ok(items) = self.extra_data.lock() {
            for (sf, _) in items.iter() {
                formats.push(*sf);
            }
        }
        Ok(MultiFormatEnum {
            formats,
            index: Mutex::new(0),
        }
        .into())
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: windows_core::Ref<windows::Win32::System::Com::IAdviseSink>,
    ) -> windows_core::Result<u32> {
        Err(windows::Win32::Foundation::OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _dwconnection: u32) -> windows_core::Result<()> {
        Err(windows::Win32::Foundation::OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows_core::Result<windows::Win32::System::Com::IEnumSTATDATA> {
        Err(windows::Win32::Foundation::OLE_E_ADVISENOTSUPPORTED.into())
    }
}

fn build_hdrop_hglobal(paths: &[PathBuf]) -> windows_core::Result<HGLOBAL> {
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        wide_list.extend(p.to_string_lossy().encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0); // double-null terminator

    let df_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = df_size + wide_list.len() * 2;
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes)?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            return Err(DRAGDROP_E_INVALIDHWND.into());
        }
        let df_ptr = ptr as *mut DROPFILES;
        (*df_ptr).pFiles = df_size as u32;
        (*df_ptr).fWide = BOOL(1);
        let dst = ptr.add(df_size) as *mut u16;
        std::ptr::copy_nonoverlapping(wide_list.as_ptr(), dst, wide_list.len());
        let _ = GlobalUnlock(hmem);
        Ok(hmem)
    }
}

fn create_drag_thumbnail_hbitmap(first_path: &Path) -> Option<(HBITMAP, i32, i32)> {
    const SZ: i32 = 96;
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = SZ;
    bmi.bmiHeader.biHeight = -SZ;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let hbmp = unsafe {
        CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0).ok()?
    };
    if bits_ptr.is_null() {
        unsafe { let _ = DeleteObject(hbmp.into()); }
        return None;
    }

    let pixels = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u32, (SZ * SZ) as usize) };
    let r = 14.0f32;
    for y in 0..SZ {
        for x in 0..SZ {
            let dx = if (x as f32) < r {
                r - x as f32
            } else if (x as f32) > (SZ as f32 - 1.0 - r) {
                x as f32 - (SZ as f32 - 1.0 - r)
            } else {
                0.0
            };
            let dy = if (y as f32) < r {
                r - y as f32
            } else if (y as f32) > (SZ as f32 - 1.0 - r) {
                y as f32 - (SZ as f32 - 1.0 - r)
            } else {
                0.0
            };
            let dist = (dx * dx + dy * dy).sqrt();
            let px = if dist <= r - 1.0 {
                0xFF16_1A22u32
            } else if dist <= r {
                0xFF42_4C5Eu32
            } else {
                0x0000_0000u32
            };
            pixels[(y * SZ + x) as usize] = px;
        }
    }

    let ext = first_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif");
    let mut rendered = false;

    if is_image {
        unsafe {
            if let Ok(wic) = CoCreateInstance::<_, IWICImagingFactory>(
                &CLSID_WICImagingFactory,
                None,
                CLSCTX_INPROC_SERVER,
            ) {
                let wide = HSTRING::from(first_path.as_os_str());
                if let Ok(dec) = wic.CreateDecoderFromFilename(
                    PCWSTR(wide.as_ptr()),
                    None,
                    windows::Win32::Foundation::GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                ) {
                    if let Ok(frame) = dec.GetFrame(0) {
                        let mut ow = 0u32;
                        let mut oh = 0u32;
                        if frame.GetSize(&mut ow, &mut oh).is_ok() && ow > 0 && oh > 0 {
                            let inner = 84.0f64;
                            let scale = (inner / ow as f64).min(inner / oh as f64);
                            let tw = ((ow as f64 * scale).round() as u32).clamp(16, 88);
                            let th = ((oh as f64 * scale).round() as u32).clamp(16, 88);
                            if let (Ok(scaler), Ok(conv)) = (wic.CreateBitmapScaler(), wic.CreateFormatConverter()) {
                                if scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant).is_ok()
                                    && conv.Initialize(
                                        &scaler,
                                        &GUID_WICPixelFormat32bppBGRA,
                                        WICBitmapDitherTypeNone,
                                        None,
                                        0.0,
                                        WICBitmapPaletteTypeMedianCut,
                                    ).is_ok()
                                {
                                    let stride = tw * 4;
                                    let mut img_buf = vec![0u8; (stride * th) as usize];
                                    if conv.CopyPixels(std::ptr::null(), stride, &mut img_buf).is_ok() {
                                        let ox = (SZ - tw as i32) / 2;
                                        let oy = (SZ - th as i32) / 2;
                                        for iy in 0..th as i32 {
                                            for ix in 0..tw as i32 {
                                                let sp = (iy as u32 * stride + ix as u32 * 4) as usize;
                                                let b = img_buf[sp] as u32;
                                                let g = img_buf[sp + 1] as u32;
                                                let rd = img_buf[sp + 2] as u32;
                                                let a = img_buf[sp + 3] as u32;
                                                if a > 20 {
                                                    let safe_b = b.max(1);
                                                    let safe_g = g.max(1);
                                                    let safe_r = rd.max(1);
                                                    pixels[((oy + iy) * SZ + (ox + ix)) as usize] =
                                                        (0xFF << 24) | (safe_r << 16) | (safe_g << 8) | safe_b;
                                                }
                                            }
                                        }
                                        rendered = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if !rendered {
        unsafe {
            let mut sfi = SHFILEINFOW::default();
            let wide = HSTRING::from(first_path.as_os_str());
            let rc = SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                Default::default(),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if rc != 0 && !sfi.hIcon.is_invalid() {
                let dc = CreateCompatibleDC(None);
                if !dc.is_invalid() {
                    let old = SelectObject(dc, hbmp.into());
                    let _ = DrawIconEx(dc, (SZ - 48) / 2, (SZ - 48) / 2, sfi.hIcon, 48, 48, 0, None, DI_NORMAL);
                    let _ = SelectObject(dc, old);
                    let _ = DeleteDC(dc);
                }
                let _ = DestroyIcon(sfi.hIcon);
            }
        }
    }

    Some((hbmp, SZ, SZ))
}

/// Initiates a synchronous OLE file drag-out from the Shelf using CF_HDROP (with floating thumbnail ghost).
pub fn begin_file_drag_out(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    logger::event(&format!("Starting OLE CF_HDROP drag-out for {} file(s)", paths.len()));
    let first_path = paths[0].clone();
    let data_obj: IDataObject = HdropDataObject {
        paths,
        extra_data: Mutex::new(Vec::new()),
    }
    .into();

    unsafe {
        if let Ok(helper) = CoCreateInstance::<_, IDragSourceHelper>(&CLSID_DragDropHelper, None, CLSCTX_ALL) {
            if let Some((hbmp, w, h)) = create_drag_thumbnail_hbitmap(&first_path) {
                let mut sdi = SHDRAGIMAGE {
                    sizeDragImage: SIZE { cx: w, cy: h },
                    ptOffset: POINT { x: w / 2, y: h / 2 },
                    hbmpDragImage: hbmp,
                    crColorKey: COLORREF(0),
                };
                if helper.InitializeFromBitmap(&mut sdi, &data_obj).is_err() {
                    let _ = DeleteObject(hbmp.into());
                }
            }
        }
    }

    let drop_src: IDropSource = NotchDropSource.into();
    let mut effect = DROPEFFECT::default();
    unsafe {
        let hr = DoDragDrop(
            &data_obj,
            &drop_src,
            DROPEFFECT_COPY | DROPEFFECT_LINK,
            &mut effect,
        );
        logger::event(&format!("DoDragDrop finished: hr=0x{:08X}, effect=0x{:X}", hr.0, effect.0));
    }
}

#[allow(dead_code)]
fn _unused_iface_check() {
    let _ = IDropTarget::IID;
}
