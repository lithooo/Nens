//! Real-world CC0 / Public-Domain Ambient Focus Sounds player (9 recordings
//! including 4 distinct rain variations, fireplace, thunder, warm cafe, ocean
//! waves, and forest wind) + optional local custom looping track decoded to
//! 48 kHz stereo and looped with a ~2.8 s equal-power `cos`/`sin` crossfade via
//! native WinMM `waveOutOpen` (0% CPU when stopped).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
    waveOutWrite, HWAVEOUT, MIDI_WAVE_OPEN_TYPE, WAVEFORMATEX, WAVEHDR, WAVE_MAPPER,
};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Audio, MFAudioFormat_PCM,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::config::FocusSoundKind;

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const BITS_PER_SAMPLE: u16 = 16;
const CALLBACK_EVENT_FLAG: u32 = 0x0005_0000;

struct MixerSharedState {
    active: [bool; 9],
    volumes: [f32; 9],
}

pub struct FocusSoundEngine {
    playing: bool,
    preset: FocusSoundKind,
    custom_path: String,
    use_custom: bool,
    stop: Option<Arc<AtomicBool>>,
    preset_atomic: Arc<AtomicU32>,
    vol_atomic: Arc<AtomicU32>,
    mix_state: Arc<Mutex<MixerSharedState>>,
    use_custom_atomic: Arc<AtomicBool>,
    custom_pcm: Arc<Mutex<Option<Arc<Vec<i16>>>>>,
    handle: Option<JoinHandle<()>>,
}

impl FocusSoundEngine {
    pub fn new(preset: FocusSoundKind, volume: f32) -> Self {
        let mut init_active = [false; 9];
        init_active[preset.index()] = true;
        Self {
            playing: false,
            preset,
            custom_path: String::new(),
            use_custom: false,
            stop: None,
            preset_atomic: Arc::new(AtomicU32::new(preset_to_u32(preset))),
            vol_atomic: Arc::new(AtomicU32::new(volume.clamp(0.0, 1.0).to_bits())),
            mix_state: Arc::new(Mutex::new(MixerSharedState {
                active: init_active,
                volumes: [0.75; 9],
            })),
            use_custom_atomic: Arc::new(AtomicBool::new(false)),
            custom_pcm: Arc::new(Mutex::new(None)),
            handle: None,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    #[allow(dead_code)]
    pub fn current_preset(&self) -> FocusSoundKind {
        self.preset
    }

    #[allow(dead_code)]
    pub fn is_using_custom(&self) -> bool {
        self.use_custom
    }

    pub fn set_preset(&mut self, preset: FocusSoundKind) {
        self.preset = preset;
        self.use_custom = false;
        self.use_custom_atomic.store(false, Ordering::Relaxed);
        self.preset_atomic
            .store(preset_to_u32(preset), Ordering::Relaxed);
        if let Ok(mut g) = self.mix_state.lock() {
            g.active = [false; 9];
            g.active[preset.index()] = true;
        }
        preload_preset_async(preset);
    }

    pub fn set_mix(&mut self, active: &[bool; 9], volumes: &[f32; 9]) {
        self.use_custom = false;
        self.use_custom_atomic.store(false, Ordering::Relaxed);
        if let Ok(mut g) = self.mix_state.lock() {
            g.active = *active;
            for i in 0..9 {
                g.volumes[i] = volumes[i].clamp(0.0, 1.0);
            }
        }
        for (idx, kind) in FocusSoundKind::ALL.iter().enumerate() {
            if active[idx] {
                self.preset = *kind;
                self.preset_atomic.store(preset_to_u32(*kind), Ordering::Relaxed);
                preload_preset_async(*kind);
            }
        }
    }

    pub fn set_custom_audio(&mut self, path: &str, active: bool) {
        let trimmed = path.trim();
        let path_changed = trimmed != self.custom_path;
        self.custom_path = trimmed.to_string();
        if path_changed {
            if trimmed.is_empty() {
                if let Ok(mut g) = self.custom_pcm.lock() {
                    *g = None;
                }
                self.use_custom = false;
                self.use_custom_atomic.store(false, Ordering::Relaxed);
            } else {
                let path_owned = trimmed.to_string();
                let target_pcm = self.custom_pcm.clone();
                let use_flag = self.use_custom_atomic.clone();
                let want_active = active;
                std::thread::spawn(move || match decode_audio_file_48k_stereo(&path_owned) {
                    Ok(samples) if samples.len() >= 4096 => {
                        let crossfaded = apply_loop_crossfade(samples);
                        crate::logger::info(&format!(
                            "[focus] loaded custom audio loop ({} frames) from {}",
                            crossfaded.len() / 2,
                            path_owned
                        ));
                        if let Ok(mut g) = target_pcm.lock() {
                            *g = Some(Arc::new(crossfaded));
                        }
                        use_flag.store(want_active, Ordering::Relaxed);
                    }
                    Ok(_) => {
                        crate::logger::warn(&format!(
                            "[focus] custom audio too short: {path_owned}"
                        ));
                    }
                    Err(e) => {
                        crate::logger::warn(&format!(
                            "[focus] failed loading custom audio {path_owned}: {e}"
                        ));
                    }
                });
            }
        }
        self.use_custom = active && !trimmed.is_empty();
        if !path_changed {
            let has_buf = self
                .custom_pcm
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|v| !v.is_empty()))
                .unwrap_or(false);
            self.use_custom_atomic
                .store(self.use_custom && has_buf, Ordering::Relaxed);
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.vol_atomic
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn start(&mut self) -> Result<(), String> {
        if self.playing {
            return Ok(());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let p_bg = self.preset_atomic.clone();
        let v_bg = self.vol_atomic.clone();
        let mix_bg = self.mix_state.clone();
        let uc_bg = self.use_custom_atomic.clone();
        let pcm_bg = self.custom_pcm.clone();
        let handle = std::thread::spawn(move || {
            if let Err(e) = audio_loop(stop_bg, p_bg, v_bg, mix_bg, uc_bg, pcm_bg) {
                crate::logger::warn(&format!("[focus] waveOut error: {e}"));
            }
        });
        self.stop = Some(stop);
        self.handle = Some(handle);
        self.playing = true;
        crate::logger::event(&format!(
            "[focus] started ambient focus sound: {}",
            if self.use_custom {
                "Custom Audio"
            } else {
                self.preset.label()
            }
        ));
        Ok(())
    }

    pub fn stop(&mut self) {
        if !self.playing {
            return;
        }
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::SeqCst);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.playing = false;
        crate::logger::event("[focus] stopped ambient focus sound");
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.stop();
        } else {
            let _ = self.start();
        }
    }
}

impl Drop for FocusSoundEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn preset_to_u32(p: FocusSoundKind) -> u32 {
    match p {
        FocusSoundKind::RainLight => 0,
        FocusSoundKind::RainHeavy => 1,
        FocusSoundKind::RainIndoor => 2,
        FocusSoundKind::RainForest => 3,
        FocusSoundKind::Fireplace => 4,
        FocusSoundKind::Thunder => 5,
        FocusSoundKind::Cafe => 6,
        FocusSoundKind::Ocean => 7,
        FocusSoundKind::Wind => 8,
    }
}

fn u32_to_preset(v: u32) -> FocusSoundKind {
    match v {
        0 => FocusSoundKind::RainLight,
        1 => FocusSoundKind::RainHeavy,
        2 => FocusSoundKind::RainIndoor,
        3 => FocusSoundKind::RainForest,
        4 => FocusSoundKind::Fireplace,
        5 => FocusSoundKind::Thunder,
        6 => FocusSoundKind::Cafe,
        7 => FocusSoundKind::Ocean,
        8 => FocusSoundKind::Wind,
        _ => FocusSoundKind::RainLight,
    }
}

fn bundled_sound_asset(p: FocusSoundKind) -> (&'static str, &'static [u8]) {
    match p {
        FocusSoundKind::RainLight => (
            "rain_light.mp3",
            include_bytes!("../../assets/sounds/rain_light.mp3"),
        ),
        FocusSoundKind::RainHeavy => (
            "rain_heavy.mp3",
            include_bytes!("../../assets/sounds/rain_heavy.mp3"),
        ),
        FocusSoundKind::RainIndoor => (
            "rain_indoor.mp3",
            include_bytes!("../../assets/sounds/rain_indoor.mp3"),
        ),
        FocusSoundKind::RainForest => (
            "rain_forest.mp3",
            include_bytes!("../../assets/sounds/rain_forest.mp3"),
        ),
        FocusSoundKind::Fireplace => (
            "fireplace.mp3",
            include_bytes!("../../assets/sounds/fireplace.mp3"),
        ),
        FocusSoundKind::Thunder => (
            "thunder.mp3",
            include_bytes!("../../assets/sounds/thunder.mp3"),
        ),
        FocusSoundKind::Cafe => (
            "cafe.mp3",
            include_bytes!("../../assets/sounds/cafe.mp3"),
        ),
        FocusSoundKind::Ocean => (
            "ocean.mp3",
            include_bytes!("../../assets/sounds/ocean.mp3"),
        ),
        FocusSoundKind::Wind => (
            "wind.mp3",
            include_bytes!("../../assets/sounds/wind.mp3"),
        ),
    }
}

fn sounds_cache_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("MyNotch").join("sounds");
        if std::fs::create_dir_all(&p).is_ok() {
            let probe = p.join(".write_check");
            if std::fs::write(&probe, b"ok").is_ok() {
                let _ = std::fs::remove_file(&probe);
                return p;
            }
        }
    }
    let tmp = std::env::temp_dir().join("MyNotch").join("sounds");
    let _ = std::fs::create_dir_all(&tmp);
    tmp
}

fn preset_pcm_cache() -> &'static Mutex<[Option<Arc<Vec<i16>>>; 9]> {
    static CACHE: OnceLock<Mutex<[Option<Arc<Vec<i16>>>; 9]>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Default::default()))
}

fn load_preset_pcm(preset: FocusSoundKind) -> Result<Arc<Vec<i16>>, String> {
    let idx = preset_to_u32(preset) as usize;
    if let Ok(g) = preset_pcm_cache().lock() {
        if let Some(hit) = &g[idx] {
            return Ok(hit.clone());
        }
    }
    let (fname, bytes) = bundled_sound_asset(preset);
    let path = sounds_cache_dir().join(fname);
    let needs_write = std::fs::metadata(&path)
        .map(|m| m.len() != bytes.len() as u64)
        .unwrap_or(true);
    if needs_write {
        std::fs::write(&path, bytes).map_err(|e| format!("Write bundled audio {fname}: {e}"))?;
    }
    let path_str = path.to_string_lossy().into_owned();
    let decoded = decode_audio_file_48k_stereo(&path_str)?;
    let looped = Arc::new(apply_loop_crossfade(decoded));
    if let Ok(mut g) = preset_pcm_cache().lock() {
        g[idx] = Some(looped.clone());
    }
    Ok(looped)
}

fn preload_preset_async(preset: FocusSoundKind) {
    let idx = preset_to_u32(preset) as usize;
    let already_cached = preset_pcm_cache()
        .lock()
        .map(|g| g[idx].is_some())
        .unwrap_or(false);
    if !already_cached {
        std::thread::spawn(move || {
            if let Err(e) = load_preset_pcm(preset) {
                crate::logger::warn(&format!("[focus] preload {:?} failed: {e}", preset));
            }
        });
    }
}

fn audio_loop(
    stop: Arc<AtomicBool>,
    preset_atomic: Arc<AtomicU32>,
    vol_atomic: Arc<AtomicU32>,
    mix_state: Arc<Mutex<MixerSharedState>>,
    use_custom_atomic: Arc<AtomicBool>,
    custom_pcm: Arc<Mutex<Option<Arc<Vec<i16>>>>>,
) -> Result<(), String> {
    unsafe {
        let event = CreateEventW(None, false, false, None)
            .map_err(|e| format!("CreateEventW failed: {e}"))?;

        let wfx = WAVEFORMATEX {
            wFormatTag: 1, // PCM
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * CHANNELS as u32 * (BITS_PER_SAMPLE as u32 / 8),
            nBlockAlign: CHANNELS * (BITS_PER_SAMPLE / 8),
            wBitsPerSample: BITS_PER_SAMPLE,
            cbSize: 0,
        };

        let mut hwo = HWAVEOUT::default();
        let res = waveOutOpen(
            Some(&mut hwo),
            WAVE_MAPPER,
            &wfx,
            Some(event.0 as usize),
            Some(0),
            MIDI_WAVE_OPEN_TYPE(CALLBACK_EVENT_FLAG),
        );
        if res != 0 {
            let _ = CloseHandle(event);
            return Err(format!("waveOutOpen failed (MMSYSERR {res})"));
        }

        // 3 rolling stereo buffers x 40ms @ 48 kHz (1920 frames * 4 bytes = 7680 bytes)
        const FRAMES_PER_BUF: usize = 1920;
        const BUF_BYTES: usize = FRAMES_PER_BUF * 4;
        const NUM_BUFS: usize = 3;

        let mut backing = vec![vec![0u8; BUF_BYTES]; NUM_BUFS];
        let mut hdrs = vec![WAVEHDR::default(); NUM_BUFS];
        let mut env = PlaybackEnvelope::new();
        let mut custom_cursor: usize = 0;
        let mut channel_pcms: [Option<Arc<Vec<i16>>>; 9] = Default::default();
        let mut channel_cursors = [0usize; 9];
        let mut channel_gains_smooth = [0.0f32; 9];

        let fill_block = |buf: &mut [u8],
                          env: &mut PlaybackEnvelope,
                          custom_cursor: &mut usize,
                          channel_pcms: &mut [Option<Arc<Vec<i16>>>; 9],
                          channel_cursors: &mut [usize; 9],
                          channel_gains_smooth: &mut [f32; 9],
                          stopping: bool| {
            let vol = f32::from_bits(vol_atomic.load(Ordering::Relaxed)).clamp(0.0, 1.0);
            let want_custom = use_custom_atomic.load(Ordering::Relaxed);
            let custom_arc = if want_custom {
                custom_pcm.lock().ok().and_then(|g| g.clone())
            } else {
                None
            };
            if let Some(samples) = custom_arc.filter(|s| s.len() >= 4) {
                env.fill_pcm16_loop(buf, &samples, custom_cursor, vol, stopping);
                return;
            }

            let (mut active_arr, mut vols_arr) = match mix_state.lock() {
                Ok(g) => (g.active, g.volumes),
                Err(_) => ([false; 9], [0.75; 9]),
            };
            if !active_arr.iter().any(|&b| b) {
                let fallback = u32_to_preset(preset_atomic.load(Ordering::Relaxed)).index();
                active_arr[fallback] = true;
                vols_arr[fallback] = 1.0;
            }
            for (i, kind) in FocusSoundKind::ALL.iter().enumerate() {
                if active_arr[i] && channel_pcms[i].is_none() {
                    channel_pcms[i] = load_preset_pcm(*kind).ok();
                }
            }
            let slice_refs: [Option<&[i16]>; 9] = std::array::from_fn(|i| {
                if active_arr[i] {
                    channel_pcms[i].as_ref().map(|a| a.as_slice())
                } else {
                    None
                }
            });
            env.fill_mixed_pcm16_loop(
                buf,
                &slice_refs,
                &vols_arr,
                channel_cursors,
                channel_gains_smooth,
                vol,
                stopping,
            );
        };

        for i in 0..NUM_BUFS {
            fill_block(
                &mut backing[i],
                &mut env,
                &mut custom_cursor,
                &mut channel_pcms,
                &mut channel_cursors,
                &mut channel_gains_smooth,
                false,
            );
            hdrs[i].lpData = windows::core::PSTR(backing[i].as_mut_ptr());
            hdrs[i].dwBufferLength = BUF_BYTES as u32;
            let _ = waveOutPrepareHeader(hwo, &mut hdrs[i], std::mem::size_of::<WAVEHDR>() as u32);
            let _ = waveOutWrite(hwo, &mut hdrs[i], std::mem::size_of::<WAVEHDR>() as u32);
        }

        while !stop.load(Ordering::SeqCst) {
            let _ = WaitForSingleObject(event, 45);
            for i in 0..NUM_BUFS {
                if (hdrs[i].dwFlags & 0x1) != 0 {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    fill_block(
                        &mut backing[i],
                        &mut env,
                        &mut custom_cursor,
                        &mut channel_pcms,
                        &mut channel_cursors,
                        &mut channel_gains_smooth,
                        false,
                    );
                    let _ = waveOutWrite(hwo, &mut hdrs[i], std::mem::size_of::<WAVEHDR>() as u32);
                }
            }
        }

        // Smoothly ramp fade_pos down to zero on the next free buffer to avoid click on stop
        for _ in 0..2 {
            let _ = WaitForSingleObject(event, 45);
            let mut wrote_fade = false;
            for i in 0..NUM_BUFS {
                if (hdrs[i].dwFlags & 0x1) != 0 && !wrote_fade {
                    fill_block(
                        &mut backing[i],
                        &mut env,
                        &mut custom_cursor,
                        &mut channel_pcms,
                        &mut channel_cursors,
                        &mut channel_gains_smooth,
                        true,
                    );
                    let _ = waveOutWrite(hwo, &mut hdrs[i], std::mem::size_of::<WAVEHDR>() as u32);
                    wrote_fade = true;
                }
            }
            if env.fade_pos <= 0.001 {
                break;
            }
        }
        let _ = WaitForSingleObject(event, 45);

        let _ = waveOutReset(hwo);
        for hdr in &mut hdrs {
            let _ = waveOutUnprepareHeader(hwo, hdr, std::mem::size_of::<WAVEHDR>() as u32);
        }
        let _ = waveOutClose(hwo);
        let _ = CloseHandle(event);
        Ok(())
    }
}

struct PlaybackEnvelope {
    gain_smooth: f32,
    pub fade_pos: f32,
}

impl PlaybackEnvelope {
    fn new() -> Self {
        Self {
            gain_smooth: 0.0,
            fade_pos: 0.0,
        }
    }

    pub fn fill_pcm16_loop(
        &mut self,
        buf: &mut [u8],
        samples: &[i16],
        cursor: &mut usize,
        volume: f32,
        stopping: bool,
    ) {
        let len = samples.len();
        if len < 2 {
            buf.fill(0);
            return;
        }
        let target_gain = volume.clamp(0.0, 1.0);
        for frame in buf.chunks_exact_mut(4) {
            if stopping {
                self.fade_pos = (self.fade_pos - 0.0008).max(0.0);
            } else {
                self.fade_pos = (self.fade_pos + 0.0005).min(1.0);
            }
            let fade_curve = self.fade_pos * self.fade_pos * (3.0 - 2.0 * self.fade_pos);
            self.gain_smooth += (target_gain - self.gain_smooth) * 0.0018;
            let env = self.gain_smooth * fade_curve;

            let idx = *cursor % (len & !1);
            let l = (samples[idx] as f32 * env).clamp(-32000.0, 32000.0) as i16;
            let r = (samples[idx + 1] as f32 * env).clamp(-32000.0, 32000.0) as i16;
            *cursor = (idx + 2) % (len & !1);
            frame[0..2].copy_from_slice(&l.to_le_bytes());
            frame[2..4].copy_from_slice(&r.to_le_bytes());
        }
    }

    pub fn fill_mixed_pcm16_loop(
        &mut self,
        buf: &mut [u8],
        channels: &[Option<&[i16]>; 9],
        channel_vols: &[f32; 9],
        cursors: &mut [usize; 9],
        gains_smooth: &mut [f32; 9],
        master_vol: f32,
        stopping: bool,
    ) {
        let mut active_weight_sq = 0.0f32;
        for i in 0..9 {
            if channels[i].is_some_and(|s| s.len() >= 4) {
                let gv = channel_vols[i].clamp(0.0, 1.0);
                active_weight_sq += gv * gv;
            }
        }
        let norm = if active_weight_sq > 1.0 {
            1.0 / active_weight_sq.sqrt()
        } else {
            1.0
        };
        let target_master = master_vol.clamp(0.0, 1.0);

        for frame in buf.chunks_exact_mut(4) {
            if stopping {
                self.fade_pos = (self.fade_pos - 0.0008).max(0.0);
            } else {
                self.fade_pos = (self.fade_pos + 0.0005).min(1.0);
            }
            let fade_curve = self.fade_pos * self.fade_pos * (3.0 - 2.0 * self.fade_pos);
            self.gain_smooth += (target_master - self.gain_smooth) * 0.0018;
            let master_env = self.gain_smooth * fade_curve * norm;

            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            for i in 0..9 {
                let target_ch = if channels[i].is_some_and(|s| s.len() >= 4) {
                    channel_vols[i].clamp(0.0, 1.0)
                } else {
                    0.0
                };
                gains_smooth[i] += (target_ch - gains_smooth[i]) * 0.0020;
                if let Some(samples) = channels[i].filter(|s| s.len() >= 4) {
                    let even_len = samples.len() & !1;
                    let idx = cursors[i] % even_len;
                    if gains_smooth[i] > 0.0005 {
                        sum_l += samples[idx] as f32 * gains_smooth[i];
                        sum_r += samples[idx + 1] as f32 * gains_smooth[i];
                    }
                    cursors[i] = (idx + 2) % even_len;
                }
            }
            let soft_l = (sum_l * master_env / 32767.0).tanh() * 32000.0;
            let soft_r = (sum_r * master_env / 32767.0).tanh() * 32000.0;
            let l = soft_l.clamp(-32767.0, 32767.0) as i16;
            let r = soft_r.clamp(-32767.0, 32767.0) as i16;
            frame[0..2].copy_from_slice(&l.to_le_bytes());
            frame[2..4].copy_from_slice(&r.to_le_bytes());
        }
    }
}

/// Applies an equal-power (`sin` / `cos`) loop crossfade (~2.8 s at 48 kHz)
/// overlapping the tail into the head and trimming the consumed tail so loop
/// wraparound is acoustically continuous with zero cut, click, or -3 dB dip.
fn apply_loop_crossfade(mut samples: Vec<i16>) -> Vec<i16> {
    let total_frames = samples.len() / 2;
    let target_frames = (SAMPLE_RATE as usize * 28) / 10; // 2.8 seconds = 134,400 frames
    let fade_frames = target_frames.min(total_frames / 3);
    if fade_frames < 64 || total_frames <= fade_frames * 2 {
        return samples;
    }
    let start_tail = total_frames - fade_frames;
    for f in 0..fade_frames {
        let t = f as f32 / fade_frames as f32;
        let theta = t * std::f32::consts::FRAC_PI_2;
        let fade_in = theta.sin();
        let fade_out = theta.cos();
        for ch in 0..2 {
            let head = samples[f * 2 + ch] as f32;
            let tail = samples[(start_tail + f) * 2 + ch] as f32;
            samples[f * 2 + ch] = (head * fade_in + tail * fade_out)
                .round()
                .clamp(-32767.0, 32767.0) as i16;
        }
    }
    samples.truncate(start_tail * 2);
    samples
}

fn decode_audio_file_48k_stereo(path_str: &str) -> Result<Vec<i16>, String> {
    let path = Path::new(path_str);
    if !path.exists() {
        return Err("File not found".into());
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
    {
        if let Ok(pcm) = decode_wav_48k_stereo(path) {
            return Ok(pcm);
        }
    }
    decode_with_media_foundation(path_str)
}

fn decode_wav_48k_stereo(path: &Path) -> Result<Vec<i16>, String> {
    let mut bytes = Vec::new();
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    // Cap raw WAV buffer at 64 MB so huge files don't bloat idle memory
    let meta_len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if meta_len > 64 * 1024 * 1024 {
        return Err("WAV file > 64 MB".into());
    }
    f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a RIFF/WAVE header".into());
    }

    let mut pos = 12usize;
    let mut audio_fmt = 1u16;
    let mut channels = 2u16;
    let mut sr = 44100u32;
    let mut bps = 16u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        let end = (pos + sz).min(bytes.len());
        if id == b"fmt " && end - pos >= 16 {
            audio_fmt = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
            channels = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]);
            sr = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap());
            bps = u16::from_le_bytes([bytes[pos + 14], bytes[pos + 15]]);
        } else if id == b"data" {
            data_slice = Some(&bytes[pos..end]);
        }
        pos = end + (sz & 1);
    }

    let data = data_slice.ok_or("Missing WAV data chunk")?;
    if channels == 0 || sr == 0 {
        return Err("Invalid WAV channel/rate".into());
    }

    let mut src_stereo: Vec<f32> = Vec::new();
    let ch = channels as usize;
    if audio_fmt == 1 && bps == 16 {
        let frame_bytes = ch * 2;
        for fr in data.chunks_exact(frame_bytes) {
            let l = i16::from_le_bytes([fr[0], fr[1]]) as f32 / 32768.0;
            let r = if ch >= 2 {
                i16::from_le_bytes([fr[2], fr[3]]) as f32 / 32768.0
            } else {
                l
            };
            src_stereo.push(l);
            src_stereo.push(r);
        }
    } else if audio_fmt == 3 && bps == 32 {
        let frame_bytes = ch * 4;
        for fr in data.chunks_exact(frame_bytes) {
            let l = f32::from_le_bytes(fr[0..4].try_into().unwrap());
            let r = if ch >= 2 {
                f32::from_le_bytes(fr[4..8].try_into().unwrap())
            } else {
                l
            };
            src_stereo.push(l);
            src_stereo.push(r);
        }
    } else {
        return Err("Unsupported WAV encoding for fast parser".into());
    }

    let src_frames = src_stereo.len() / 2;
    if src_frames == 0 {
        return Err("Empty WAV audio".into());
    }
    if sr == SAMPLE_RATE {
        return Ok(src_stereo
            .into_iter()
            .map(|s| (s * 32000.0).clamp(-32000.0, 32000.0) as i16)
            .collect());
    }

    let ratio = sr as f64 / SAMPLE_RATE as f64;
    let out_frames = ((src_frames as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_frames * 2);
    for i in 0..out_frames {
        let pos_f = i as f64 * ratio;
        let idx0 = (pos_f as usize).min(src_frames - 1);
        let idx1 = (idx0 + 1).min(src_frames - 1);
        let frac = (pos_f - idx0 as f64) as f32;
        for c in 0..2 {
            let a = src_stereo[idx0 * 2 + c];
            let b = src_stereo[idx1 * 2 + c];
            let v = a + (b - a) * frac;
            out.push((v * 32000.0).clamp(-32000.0, 32000.0) as i16);
        }
    }
    Ok(out)
}

fn decode_with_media_foundation(path_str: &str) -> Result<Vec<i16>, String> {
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mf_res = crate::widgets::screen_stream::ensure_mf_started();
        if let Err(e) = mf_res {
            if com_ok {
                CoUninitialize();
            }
            return Err(format!("MFStartup failed: {e}"));
        }

        let res = decode_mf_inner(path_str);
        if com_ok {
            CoUninitialize();
        }
        res
    }
}

unsafe fn decode_mf_inner(path_str: &str) -> Result<Vec<i16>, String> {
    let mut attrs = None;
    let _ = MFCreateAttributes(&mut attrs, 1);
    let url = HSTRING::from(path_str);
    let reader: IMFSourceReader =
        MFCreateSourceReaderFromURL(PCWSTR(url.as_ptr()), attrs.as_ref())
            .map_err(|e| format!("MFCreateSourceReaderFromURL failed: {e}"))?;

    let out_type: IMFMediaType =
        MFCreateMediaType().map_err(|e| format!("MFCreateMediaType failed: {e}"))?;
    out_type
        .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
        .map_err(|e| e.to_string())?;
    out_type
        .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
        .map_err(|e| e.to_string())?;
    out_type
        .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS as u32)
        .map_err(|e| e.to_string())?;
    out_type
        .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)
        .map_err(|e| e.to_string())?;
    out_type
        .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, BITS_PER_SAMPLE as u32)
        .map_err(|e| e.to_string())?;

    reader
        .SetCurrentMediaType(
            MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
            None,
            &out_type,
        )
        .map_err(|e| format!("SetCurrentMediaType PCM 48kHz failed: {e}"))?;

    // Cap decoded ambient loop at ~90 seconds (~17 MB) so RAM stays ultra-lightweight
    const MAX_SAMPLES: usize = (SAMPLE_RATE as usize) * 2 * 90;
    let mut pcm: Vec<i16> = Vec::with_capacity(SAMPLE_RATE as usize * 2 * 10);

    loop {
        let mut flags = 0u32;
        let mut sample: Option<IMFSample> = None;
        reader
            .ReadSample(
                MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
            .map_err(|e| format!("ReadSample failed: {e}"))?;

        if (flags & 0x0000_0002) != 0 {
            break; // MF_SOURCE_READERF_ENDOFSTREAM
        }
        if let Some(smp) = sample {
            if let Ok(buf) = smp.ConvertToContiguousBuffer() {
                let mut ptr = std::ptr::null_mut();
                let mut cur_len = 0u32;
                if buf.Lock(&mut ptr, None, Some(&mut cur_len)).is_ok() {
                    let slice = std::slice::from_raw_parts(ptr, cur_len as usize);
                    for pair in slice.chunks_exact(2) {
                        pcm.push(i16::from_le_bytes([pair[0], pair[1]]));
                        if pcm.len() >= MAX_SAMPLES {
                            break;
                        }
                    }
                    let _ = buf.Unlock();
                }
            }
        }
        if pcm.len() >= MAX_SAMPLES {
            break;
        }
    }

    if pcm.is_empty() {
        Err("Decoded 0 PCM samples from audio file".into())
    } else {
        Ok(pcm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_real_ambient_recordings_decode_and_crossfade_cleanly() {
        let _mf_lock = crate::widgets::screen_stream::MF_TEST_OR_CODEC_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert_eq!(FocusSoundKind::ALL.len(), 9);
        for preset in FocusSoundKind::ALL {
            let pcm = load_preset_pcm(preset)
                .unwrap_or_else(|e| panic!("failed decoding preset {:?}: {e}", preset));
            assert!(
                pcm.len() >= (SAMPLE_RATE as usize) * 2,
                "preset {:?} too short: {} samples",
                preset,
                pcm.len()
            );
            let peak = pcm.iter().map(|s| s.saturating_abs()).max().unwrap_or(0);
            assert!(
                peak > 150,
                "preset {:?} silent after decode: peak={peak}",
                preset
            );
        }

        // Verify equal-power crossfade continuity across loop wraparound on a steady ramp signal
        let mut ramp = Vec::with_capacity(48_000 * 10 * 2);
        for i in 0..(48_000 * 10) {
            let v = ((i as f32 * 0.013).sin() * 12_000.0) as i16;
            ramp.push(v);
            ramp.push(v);
        }
        let looped = apply_loop_crossfade(ramp);
        assert!(looped.len() > 48_000 * 6 * 2);
        let seam_diff = (looped[looped.len() - 2] as i32 - looped[0] as i32).abs();
        assert!(
            seam_diff < 500,
            "equal-power loop wraparound seam jump too large: {seam_diff}"
        );
    }

    #[test]
    fn multi_sound_mixer_blends_channels_without_clipping() {
        let mut ch0 = vec![0i16; 2048];
        let mut ch1 = vec![0i16; 2048];
        for i in 0..1024 {
            let v0 = ((i as f32 * 0.1).sin() * 28_000.0) as i16;
            let v1 = ((i as f32 * 0.23).cos() * 26_000.0) as i16;
            ch0[i * 2] = v0;
            ch0[i * 2 + 1] = v0;
            ch1[i * 2] = v1;
            ch1[i * 2 + 1] = v1;
        }
        let mut channels: [Option<&[i16]>; 9] = [None; 9];
        channels[0] = Some(&ch0);
        channels[4] = Some(&ch1);
        let vols = [0.85, 0.0, 0.0, 0.0, 0.75, 0.0, 0.0, 0.0, 0.0];
        let mut cursors = [0usize; 9];
        let mut smooth = [0.85, 0.0, 0.0, 0.0, 0.75, 0.0, 0.0, 0.0, 0.0];
        let mut env = PlaybackEnvelope::new();
        env.fade_pos = 1.0;
        env.gain_smooth = 1.0;

        let mut out = vec![0u8; 4096];
        env.fill_mixed_pcm16_loop(&mut out, &channels, &vols, &mut cursors, &mut smooth, 1.0, false);

        let samples: Vec<i16> = out
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let max_amp = samples.iter().map(|s| s.saturating_abs()).max().unwrap_or(0);
        assert!(max_amp > 5000, "mixed output unexpectedly silent: {max_amp}");
        assert!(max_amp <= 32000, "mixed output clipped above safe headroom: {max_amp}");
    }
}
