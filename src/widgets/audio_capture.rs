//! Native Windows WinMM microphone recorder (`waveInOpen`) producing 16kHz 16-bit mono WAV
//! with live RMS amplitude levels for notch waveform visualization.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset, waveInStart,
    waveInStop, waveInUnprepareHeader, HWAVEIN, MIDI_WAVE_OPEN_TYPE, WAVEFORMATEX, WAVEHDR,
    WAVE_MAPPER,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::widgets::gemini::AudioAttachment;

pub const WM_APP_VOICE_TICK: u32 = 0x8000 + 22;
const WAVE_FORMAT_PCM_TAG: u16 = 1;
const CALLBACK_EVENT_FLAG: u32 = 0x0005_0000;
const SAMPLE_RATE: u32 = 16_000;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;

#[derive(Debug, Default, Clone)]
pub struct RecordingVisualState {
    pub active: bool,
    pub duration_secs: f32,
    pub levels: Vec<f32>,
    pub last_error: Option<String>,
}

pub struct VoiceRecorder {
    stop_flag: Option<Arc<AtomicBool>>,
    join_handle: Option<std::thread::JoinHandle<Result<AudioAttachment, String>>>,
    pub visual: Arc<Mutex<RecordingVisualState>>,
}

impl VoiceRecorder {
    pub fn new() -> Self {
        Self {
            stop_flag: None,
            join_handle: None,
            visual: Arc::new(Mutex::new(RecordingVisualState::default())),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.join_handle.is_some()
    }

    pub fn start(&mut self, hwnd: HWND) -> Result<(), String> {
        if self.is_recording() {
            return Ok(());
        }
        crate::logger::event("[audio] starting microphone recording");

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        let vis = self.visual.clone();
        let hwnd_raw = hwnd.0 as usize;

        if let Ok(mut guard) = vis.lock() {
            guard.active = true;
            guard.duration_secs = 0.0;
            guard.levels.clear();
            guard.last_error = None;
        }

        let handle = std::thread::spawn(move || capture_thread(hwnd_raw, stop_clone, vis));
        self.stop_flag = Some(stop_flag);
        self.join_handle = Some(handle);
        Ok(())
    }

    pub fn stop(&mut self) -> Result<Option<AudioAttachment>, String> {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::SeqCst);
        }
        if let Ok(mut guard) = self.visual.lock() {
            guard.active = false;
        }
        if let Some(handle) = self.join_handle.take() {
            match handle.join() {
                Ok(Ok(att)) => {
                    crate::logger::event(&format!(
                        "[audio] stopped microphone recording ({:.1}s, {} WAV bytes)",
                        att.duration_secs,
                        att.wav_bytes.len()
                    ));
                    Ok(Some(att))
                }
                Ok(Err(e)) => {
                    crate::logger::error(&format!("[audio] microphone recording error: {e}"));
                    Err(e)
                }
                Err(_) => {
                    crate::logger::error("[audio] microphone capture thread panicked");
                    Err("Microphone thread panicked".into())
                }
            }
        } else {
            Ok(None)
        }
    }
}

fn capture_thread(
    hwnd_raw: usize,
    stop: Arc<AtomicBool>,
    visual: Arc<Mutex<RecordingVisualState>>,
) -> Result<AudioAttachment, String> {
    unsafe {
        let event = CreateEventW(None, false, false, None)
            .map_err(|e| format!("CreateEventW failed: {e}"))?;

        let wfx = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM_TAG,
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * (CHANNELS as u32) * (BITS_PER_SAMPLE as u32 / 8),
            nBlockAlign: CHANNELS * (BITS_PER_SAMPLE / 8),
            wBitsPerSample: BITS_PER_SAMPLE,
            cbSize: 0,
        };

        let mut hwi = HWAVEIN::default();
        let res = waveInOpen(
            Some(&mut hwi),
            WAVE_MAPPER,
            &wfx,
            Some(event.0 as usize),
            Some(0),
            MIDI_WAVE_OPEN_TYPE(CALLBACK_EVENT_FLAG),
        );
        if res != 0 {
            let _ = CloseHandle(event);
            let msg = format!("Could not open microphone (MMSYSERR {res})");
            crate::logger::error(&format!("[audio] {msg}"));
            if let Ok(mut g) = visual.lock() {
                g.active = false;
                g.last_error = Some(msg.clone());
            }
            let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_VOICE_TICK, WPARAM(0), LPARAM(0));
            return Err(msg);
        }

        // 4 rolling buffers x 40ms (640 samples = 1280 bytes each)
        const BUF_BYTES: usize = (SAMPLE_RATE as usize / 25) * 2;
        const NUM_BUFS: usize = 4;
        let mut backing = vec![vec![0u8; BUF_BYTES]; NUM_BUFS];
        let mut hdrs = vec![WAVEHDR::default(); NUM_BUFS];

        for i in 0..NUM_BUFS {
            hdrs[i].lpData = windows::core::PSTR(backing[i].as_mut_ptr());
            hdrs[i].dwBufferLength = BUF_BYTES as u32;
            let p_res = waveInPrepareHeader(hwi, &mut hdrs[i], std::mem::size_of::<WAVEHDR>() as u32);
            if p_res == 0 {
                let _ = waveInAddBuffer(hwi, &mut hdrs[i], std::mem::size_of::<WAVEHDR>() as u32);
            }
        }

        let _ = waveInStart(hwi);
        let mut pcm_bytes: Vec<u8> = Vec::with_capacity(SAMPLE_RATE as usize * 2 * 10);
        let max_bytes = SAMPLE_RATE as usize * 2 * 60; // Cap recording cleanly at 60 seconds

        while !stop.load(Ordering::SeqCst) && pcm_bytes.len() < max_bytes {
            let _ = WaitForSingleObject(event, 45);
            for hdr in &mut hdrs {
                // WHDR_DONE == 0x00000001
                if (hdr.dwFlags & 0x1) != 0 {
                    let recorded = hdr.dwBytesRecorded as usize;
                    if recorded > 0 && recorded <= hdr.dwBufferLength as usize {
                        let slice = std::slice::from_raw_parts(hdr.lpData.0, recorded);
                        pcm_bytes.extend_from_slice(slice);

                        let level = compute_rms_level(slice);
                        if let Ok(mut g) = visual.lock() {
                            g.duration_secs = (pcm_bytes.len() as f32) / (SAMPLE_RATE as f32 * 2.0);
                            g.levels.push(level);
                            if g.levels.len() > 36 {
                                g.levels.remove(0);
                            }
                        }
                        let _ = PostMessageW(
                            Some(HWND(hwnd_raw as _)),
                            WM_APP_VOICE_TICK,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    hdr.dwFlags &= !0x1;
                    if !stop.load(Ordering::SeqCst) {
                        let _ = waveInAddBuffer(hwi, hdr, std::mem::size_of::<WAVEHDR>() as u32);
                    }
                }
            }
        }

        let _ = waveInStop(hwi);
        let _ = waveInReset(hwi);
        for hdr in &mut hdrs {
            let _ = waveInUnprepareHeader(hwi, hdr, std::mem::size_of::<WAVEHDR>() as u32);
        }
        let _ = waveInClose(hwi);
        let _ = CloseHandle(event);

        if let Ok(mut g) = visual.lock() {
            g.active = false;
        }
        let _ = PostMessageW(Some(HWND(hwnd_raw as _)), WM_APP_VOICE_TICK, WPARAM(0), LPARAM(0));

        if pcm_bytes.len() < SAMPLE_RATE as usize / 5 {
            return Err("Recording was too short.".into());
        }

        let duration_secs = (pcm_bytes.len() as f32) / (SAMPLE_RATE as f32 * 2.0);
        let wav_bytes = encode_pcm16_wav(&pcm_bytes, SAMPLE_RATE, CHANNELS);
        Ok(AudioAttachment {
            wav_bytes,
            duration_secs,
        })
    }
}

fn compute_rms_level(pcm16: &[u8]) -> f32 {
    let mut sum_sq = 0.0_f64;
    let mut count = 0usize;
    for chunk in pcm16.chunks_exact(2) {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]) as f64 / 32768.0;
        sum_sq += s * s;
        count += 1;
    }
    if count == 0 {
        return 0.0;
    }
    ((sum_sq / count as f64).sqrt() as f32 * 4.2).clamp(0.04, 1.0)
}

pub fn encode_pcm16_wav(pcm: &[u8], sample_rate: u32, channels: u16) -> Vec<u8> {
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * channels as u32 * (bits_per_sample as u32 / 8);
    let block_align = channels * (bits_per_sample / 8);
    let data_len = pcm.len() as u32;
    let riff_len = 36 + data_len;

    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_44_byte_wav_header() {
        let pcm = vec![0u8; 320];
        let wav = encode_pcm16_wav(&pcm, 16_000, 1);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 320);
        assert_eq!(wav.len(), 44 + 320);
    }
}
