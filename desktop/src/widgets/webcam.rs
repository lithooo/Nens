//! Instant Rounded Webcam Mirror via Windows Media Foundation (`MFEnumDeviceSources` + `IMFSourceReader`).
//! Starts only when the Webcam Mirror is opened and immediately releases the camera hardware on close.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFMediaSource, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFShutdown, MFStartup,
    MFMediaType_Video, MFSTARTUP_NOSOCKET, MFVideoFormat_RGB32,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_WEBCAM_FRAME: u32 = 0x8000 + 45;

#[derive(Default, Clone)]
pub struct WebcamFrameState {
    pub active: bool,
    pub ready: bool,
    pub error: Option<String>,
    pub device_name: String,
    pub width: u32,
    pub height: u32,
    pub revision: u64,
    pub bgra: Vec<u8>,
}

pub struct WebcamMirror {
    active: bool,
    stop: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
    pub state: Arc<Mutex<WebcamFrameState>>,
}

impl WebcamMirror {
    pub fn new() -> Self {
        Self {
            active: false,
            stop: None,
            handle: None,
            state: Arc::new(Mutex::new(WebcamFrameState::default())),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn start(&mut self, hwnd: HWND) {
        if self.active {
            return;
        }
        if let Ok(mut g) = self.state.lock() {
            *g = WebcamFrameState {
                active: true,
                ready: false,
                error: None,
                device_name: "Starting camera...".into(),
                ..Default::default()
            };
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let st_bg = self.state.clone();
        let hwnd_raw = hwnd.0 as usize;
        let handle = std::thread::spawn(move || {
            webcam_thread(hwnd_raw, stop_bg, st_bg);
        });
        self.stop = Some(stop);
        self.handle = Some(handle);
        self.active = true;
        crate::logger::event("[webcam] Instant Webcam Mirror started");
    }

    pub fn stop(&mut self) {
        if !self.active {
            return;
        }
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if let Ok(mut g) = self.state.lock() {
            g.active = false;
            g.ready = false;
            g.bgra.clear();
            g.bgra.shrink_to_fit();
        }
        self.active = false;
        crate::logger::event("[webcam] Instant Webcam Mirror closed & camera hardware released");
    }
}

impl Drop for WebcamMirror {
    fn drop(&mut self) {
        self.stop();
    }
}

fn webcam_thread(hwnd_raw: usize, stop: Arc<AtomicBool>, state: Arc<Mutex<WebcamFrameState>>) {
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        if let Err(e) = run_capture_loop(hwnd_raw, &stop, &state) {
            crate::logger::warn(&format!("[webcam] {e}"));
            if let Ok(mut g) = state.lock() {
                g.active = false;
                g.ready = false;
                g.error = Some(e);
            }
            let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_WEBCAM_FRAME, WPARAM(0), LPARAM(0));
        }
        if mf_ok {
            let _ = MFShutdown();
        }
        if co_ok {
            CoUninitialize();
        }
    }
}

unsafe fn run_capture_loop(
    hwnd_raw: usize,
    stop: &AtomicBool,
    state: &Mutex<WebcamFrameState>,
) -> Result<(), String> {
    let mut enum_attrs = None;
    MFCreateAttributes(&mut enum_attrs, 1).map_err(|e| format!("MFCreateAttributes: {e}"))?;
    let enum_attrs = enum_attrs.ok_or("MFCreateAttributes null")?;
    enum_attrs
        .SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
        .map_err(|e| format!("SetGUID(VIDCAP): {e}"))?;

    let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    MFEnumDeviceSources(&enum_attrs, &mut devices_ptr, &mut count)
        .map_err(|e| format!("MFEnumDeviceSources: {e}"))?;

    if count == 0 || devices_ptr.is_null() {
        if !devices_ptr.is_null() {
            CoTaskMemFree(Some(devices_ptr as *const _));
        }
        return Err("No webcam detected on this PC".into());
    }

    let activates = std::slice::from_raw_parts_mut(devices_ptr, count as usize);
    let first_act = activates[0].take();
    for item in activates.iter_mut() {
        let _ = item.take();
    }
    CoTaskMemFree(Some(devices_ptr as *const _));

    let act = first_act.ok_or("Camera activation handle missing")?;
    let mut pw_name = windows::core::PWSTR::null();
    let mut pw_len = 0u32;
    let dev_name = if act
        .GetAllocatedString(
            &windows::Win32::Media::MediaFoundation::MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
            &mut pw_name,
            &mut pw_len,
        )
        .is_ok()
        && !pw_name.is_null()
    {
        let s = pw_name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(pw_name.0 as *const _));
        if s.is_empty() {
            "Webcam".to_string()
        } else {
            s
        }
    } else {
        "Webcam".to_string()
    };

    let source: IMFMediaSource = act
        .ActivateObject()
        .map_err(|e| format!("Failed opening camera ({e})"))?;

    let mut reader_attrs = None;
    MFCreateAttributes(&mut reader_attrs, 1).map_err(|e| format!("MFCreateAttributes reader: {e}"))?;
    let reader_attrs = reader_attrs.ok_or("reader_attrs null")?;
    let _ = reader_attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

    let reader: IMFSourceReader = MFCreateSourceReaderFromMediaSource(&source, &reader_attrs)
        .map_err(|e| {
            let _ = source.Shutdown();
            format!("MFCreateSourceReaderFromMediaSource: {e}")
        })?;

    let desired = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
    let _ = desired.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    let _ = desired.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
    if let Err(e) = reader.SetCurrentMediaType(
        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
        None,
        &desired,
    ) {
        let _ = source.Shutdown();
        return Err(format!("Camera RGB32 format unsupported ({e})"));
    }

    let cur_type = reader
        .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
        .map_err(|e| {
            let _ = source.Shutdown();
            format!("GetCurrentMediaType: {e}")
        })?;
    let frame_sz = cur_type.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or((640 << 32) | 480);
    let w = ((frame_sz >> 32) as u32).clamp(64, 1920);
    let h = ((frame_sz & 0xFFFF_FFFF) as u32).clamp(64, 1080);
    let raw_stride = cur_type
        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
        .map(|v| v as i32)
        .unwrap_or((w * 4) as i32);

    if let Ok(mut g) = state.lock() {
        g.device_name = dev_name.clone();
        g.width = w;
        g.height = h;
        g.bgra = vec![0u8; (w * h * 4) as usize];
    }
    crate::logger::info(&format!("[webcam] streaming '{dev_name}' at {w}x{h} (stride={raw_stride})"));

    let mut rev = 1u64;
    let mut mirror_buf = vec![0u8; (w * h * 4) as usize];

    while !stop.load(Ordering::SeqCst) {
        let mut flags = 0u32;
        let mut sample_opt = None;
        let hr = reader.ReadSample(
            MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
            0,
            None,
            Some(&mut flags),
            None,
            Some(&mut sample_opt),
        );
        if hr.is_err() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        }
        let Some(sample) = sample_opt else {
            std::thread::sleep(std::time::Duration::from_millis(12));
            continue;
        };
        if let Ok(buf) = sample.ConvertToContiguousBuffer() {
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut cur_len = 0u32;
            if buf.Lock(&mut ptr, None, Some(&mut cur_len)).is_ok() && !ptr.is_null() {
                let row_bytes = (w * 4) as usize;
                let abs_stride = raw_stride.unsigned_abs().max(w * 4) as usize;
                let bottom_up = raw_stride < 0;
                if (cur_len as usize) >= abs_stride * (h as usize - 1) + row_bytes {
                    let src_all = std::slice::from_raw_parts(ptr, cur_len as usize);
                    for dy in 0..h as usize {
                        let sy = if bottom_up { h as usize - 1 - dy } else { dy };
                        let s_row = &src_all[sy * abs_stride..sy * abs_stride + row_bytes];
                        let d_row = &mut mirror_buf[dy * row_bytes..(dy + 1) * row_bytes];
                        for dx in 0..w as usize {
                            let sx = w as usize - 1 - dx;
                            let si = sx * 4;
                            let di = dx * 4;
                            d_row[di] = s_row[si];
                            d_row[di + 1] = s_row[si + 1];
                            d_row[di + 2] = s_row[si + 2];
                            d_row[di + 3] = 0xFF;
                        }
                    }
                    if let Ok(mut g) = state.lock() {
                        g.bgra.copy_from_slice(&mirror_buf);
                        g.ready = true;
                        g.revision = rev;
                        rev += 1;
                    }
                    let _ = PostMessageW(
                        Some(HWND(hwnd_raw as _)),
                        WM_APP_WEBCAM_FRAME,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                let _ = buf.Unlock();
            }
        }
        // ~30fps cap so CPU stays tiny
        std::thread::sleep(std::time::Duration::from_millis(28));
    }

    drop(reader);
    let _ = source.Shutdown();
    Ok(())
}
