//! Real-time WASAPI loopback audio spectrum visualizer (5 spring-ready frequency bands).
//! Active ONLY while music is actively playing so idle/hidden CPU usage remains ~0%.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

use super::audio_power::{
    configured_loopback_device_id, current_audio_output_switch_state,
    decode_wasapi_frame_to_stereo, open_wasapi_capture_client,
};

#[derive(Default)]
struct VisualizerLogGuard {
    last_err: Option<String>,
    last_logged_at: Option<Instant>,
    last_fail_at: Option<Instant>,
}

pub struct AudioLoopbackVisualizer {
    active: bool,
    stop: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
    pub bands: Arc<Mutex<[f32; 5]>>,
    fail_streak: Arc<AtomicU32>,
    log_guard: Arc<Mutex<VisualizerLogGuard>>,
    last_switch_epoch: u64,
}

impl AudioLoopbackVisualizer {
    pub fn new() -> Self {
        let (switch_epoch, _) = current_audio_output_switch_state();
        Self {
            active: false,
            stop: None,
            handle: None,
            bands: Arc::new(Mutex::new([0.16; 5])),
            fail_streak: Arc::new(AtomicU32::new(0)),
            log_guard: Arc::new(Mutex::new(VisualizerLogGuard::default())),
            last_switch_epoch: switch_epoch,
        }
    }

    pub fn set_active(&mut self, enable: bool) {
        let (switch_epoch, _) = current_audio_output_switch_state();
        if switch_epoch != self.last_switch_epoch {
            self.last_switch_epoch = switch_epoch;
            self.fail_streak.store(0, Ordering::Release);
            if let Ok(mut g) = self.log_guard.lock() {
                g.last_err = None;
                g.last_fail_at = None;
            }
            if self.active {
                self.stop_now();
            }
        }

        if enable && self.active && self.handle.as_ref().is_some_and(|h| h.is_finished()) {
            // Worker exited (e.g. device change or transient error): reap cleanly before backoff check.
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
            self.stop = None;
            self.active = false;
        }

        if enable == self.active {
            return;
        }
        if enable {
            let streak = self.fail_streak.load(Ordering::Acquire);
            if streak > 0 {
                let backoff_secs = (2u64 << streak.saturating_sub(1).min(4)).min(30);
                let waiting = self
                    .log_guard
                    .lock()
                    .ok()
                    .and_then(|g| g.last_fail_at)
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(backoff_secs));
                if waiting {
                    return;
                }
            }
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = stop.clone();
            let bands_bg = self.bands.clone();
            let streak_bg = self.fail_streak.clone();
            let guard_bg = self.log_guard.clone();
            let handle = std::thread::spawn(move || {
                run_loopback_thread(stop_bg, bands_bg, streak_bg, guard_bg);
            });
            self.stop = Some(stop);
            self.handle = Some(handle);
            self.active = true;
            crate::logger::info("[visualizer] WASAPI loopback capture started");
        } else {
            self.stop_now();
        }
    }

    pub fn stop_now(&mut self) {
        if !self.active {
            return;
        }
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        if let Ok(mut g) = self.bands.lock() {
            *g = [0.16; 5];
        }
        self.active = false;
        crate::logger::info("[visualizer] WASAPI loopback capture stopped");
    }

    pub fn latest_bands(&self) -> Option<[f32; 5]> {
        if !self.active {
            return None;
        }
        self.bands.lock().ok().map(|g| *g)
    }
}

impl Drop for AudioLoopbackVisualizer {
    fn drop(&mut self) {
        self.stop_now();
    }
}

fn run_loopback_thread(
    stop: Arc<AtomicBool>,
    bands_out: Arc<Mutex<[f32; 5]>>,
    fail_streak: Arc<AtomicU32>,
    log_guard: Arc<Mutex<VisualizerLogGuard>>,
) {
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let res = run_loopback_inner(&stop, &bands_out, &fail_streak);
        if let Err(e) = res {
            fail_streak.fetch_add(1, Ordering::AcqRel);
            if let Ok(mut g) = log_guard.lock() {
                g.last_fail_at = Some(Instant::now());
                let should_log = g.last_err.as_deref() != Some(e.as_str())
                    || g.last_logged_at
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
                if should_log {
                    g.last_err = Some(e.clone());
                    g.last_logged_at = Some(Instant::now());
                    crate::logger::warn(&format!("[visualizer] WASAPI loopback unavailable: {e}"));
                }
            }
        }
        if co_ok {
            CoUninitialize();
        }
    }
}

unsafe fn run_loopback_inner(
    stop: &AtomicBool,
    bands_out: &Mutex<[f32; 5]>,
    fail_streak: &AtomicU32,
) -> Result<(), String> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|e| format!("MMDeviceEnumerator failed: {e}"))?;
    let explicit_id = configured_loopback_device_id();
    let (client, cap, spec) =
        open_wasapi_capture_client(&enumerator, true, explicit_id.as_deref(), 400_000)?;
    fail_streak.store(0, Ordering::Release);

    let sample_rate = spec.sample_rate.max(8_000) as f32;
    let bps = (spec.bits_per_sample as usize / 8).max(1);
    let frame_bytes = (spec.channels.max(1) * bps).max(1);

    let mut ring = [0.0f32; 512];
    let mut ring_pos = 0usize;
    let mut smoothed = [0.16f32; 5];

    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(16));
        let mut got_audio = false;
        loop {
            let pkt_frames = match cap.GetNextPacketSize() {
                Ok(n) => n,
                Err(_) => break,
            };
            if pkt_frames == 0 {
                break;
            }
            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames = 0u32;
            let mut flags = 0u32;
            if cap
                .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                .is_err()
            {
                break;
            }
            let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null();
            if silent {
                for _ in 0..num_frames.min(512) {
                    ring[ring_pos] = 0.0;
                    ring_pos = (ring_pos + 1) % ring.len();
                }
            } else {
                got_audio = true;
                let total_bytes = num_frames as usize * frame_bytes;
                let bytes = std::slice::from_raw_parts(data_ptr, total_bytes);
                for f in 0..num_frames as usize {
                    let (l, r) = decode_wasapi_frame_to_stereo(bytes, f, spec);
                    ring[ring_pos] = ((l + r) * 0.5).clamp(-1.0, 1.0);
                    ring_pos = (ring_pos + 1) % ring.len();
                }
            }
            let _ = cap.ReleaseBuffer(num_frames);
        }

        let target = if got_audio {
            compute_5_bands(&ring, ring_pos, sample_rate)
        } else {
            [0.14; 5]
        };
        for i in 0..5 {
            let rate = if target[i] > smoothed[i] { 0.48 } else { 0.22 };
            smoothed[i] += (target[i] - smoothed[i]) * rate;
        }
        if let Ok(mut g) = bands_out.lock() {
            *g = smoothed;
        }
    }

    let _ = client.Stop();
    Ok(())
}

/// Computes 5 perceptually-spaced Goertzel magnitude bands (bass -> brilliance) in `[0.14, 1.0]`.
pub fn compute_5_bands(ring: &[f32; 512], head: usize, sample_rate: f32) -> [f32; 5] {
    const FREQS: [f32; 5] = [95.0, 280.0, 820.0, 2200.0, 5600.0];
    const GAINS: [f32; 5] = [2.6, 3.2, 4.0, 5.2, 6.8];
    let n = ring.len();
    let mut out = [0.14f32; 5];

    // Check overall RMS first to stay quiet on silence
    let mut rms_acc = 0.0f32;
    for &s in ring {
        rms_acc += s * s;
    }
    let rms = (rms_acc / n as f32).sqrt();
    if rms < 0.0015 {
        return out;
    }

    for (bi, (&freq, &gain)) in FREQS.iter().zip(GAINS.iter()).enumerate() {
        let omega = std::f32::consts::TAU * (freq / sample_rate.max(8000.0));
        let coeff = 2.0 * omega.cos();
        let mut q1 = 0.0f32;
        let mut q2 = 0.0f32;
        for i in 0..n {
            let idx = (head + i) % n;
            // Hann window for clean spectral separation
            let w = 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / n as f32).cos());
            let q0 = coeff * q1 - q2 + ring[idx] * w;
            q2 = q1;
            q1 = q0;
        }
        let mag_sq = (q1 * q1 + q2 * q2 - q1 * q2 * coeff).max(0.0);
        let mag = (mag_sq.sqrt() / (n as f32 * 0.25)) * gain;
        out[bi] = (0.14 + mag.powf(0.65) * 0.86).clamp(0.14, 1.0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goertzel_bands_respond_to_sine_tone() {
        let mut buf = [0.0f32; 512];
        let sr = 48_000.0f32;
        for (i, s) in buf.iter_mut().enumerate() {
            *s = 0.5 * (std::f32::consts::TAU * 820.0 * i as f32 / sr).sin();
        }
        let bands = compute_5_bands(&buf, 0, sr);
        assert!(bands[2] > bands[0], "mid band should exceed low band for 820Hz tone: {bands:?}");
        assert!(bands[2] > 0.45);
    }
}
