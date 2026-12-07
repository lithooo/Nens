//! Subtle, ultra-clean procedural Apple-style UI micro-sounds synthesized in-memory
//! (48 kHz 16-bit stereo WAV) and played asynchronously on a dedicated low-overhead thread.

use std::sync::{mpsc, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiSoundKind {
    NotchExpand,
    TabSwitch,
    PhoneFileReceived,
    ClipboardSynced,
    TimerComplete,
}

const SAMPLE_RATE: u32 = 48_000;

struct SoundSender {
    tx: mpsc::SyncSender<(UiSoundKind, f32)>,
}

static SOUND_WORKER: OnceLock<SoundSender> = OnceLock::new();

fn worker() -> &'static SoundSender {
    SOUND_WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<(UiSoundKind, f32)>(8);
        std::thread::Builder::new()
            .name("mynotch-ui-sounds".into())
            .spawn(move || {
                while let Ok((mut kind, mut vol)) = rx.recv() {
                    // Drain queued sounds so rapid interactions only play the freshest tap
                    while let Ok((k2, v2)) = rx.try_recv() {
                        kind = k2;
                        vol = v2;
                    }
                    let wav = synthesize_wav(kind, vol);
                    unsafe {
                        let _ = PlaySoundW(
                            PCWSTR(wav.as_ptr() as *const u16),
                            None,
                            SND_MEMORY | SND_SYNC | SND_NODEFAULT,
                        );
                    }
                }
            })
            .ok();
        SoundSender { tx }
    })
}

/// Triggers an ultra-subtle procedural micro-sound if enabled. Never blocks the UI thread.
pub fn play_ui_sound(kind: UiSoundKind, enabled: bool, volume: f32) {
    if !enabled {
        return;
    }
    let vol = volume.clamp(0.0, 1.0);
    if vol <= 0.01 {
        return;
    }
    let _ = worker().tx.try_send((kind, vol));
}

fn synthesize_wav(kind: UiSoundKind, volume: f32) -> Vec<u8> {
    // Attenuate cleanly so even 100% stays refined, organic, and never harsh
    let master = 0.36 * volume.clamp(0.0, 1.0);
    let dur_ms: u32 = match kind {
        UiSoundKind::NotchExpand => 58,
        UiSoundKind::TabSwitch => 22,
        UiSoundKind::PhoneFileReceived => 175,
        UiSoundKind::ClipboardSynced => 78,
        UiSoundKind::TimerComplete => 240,
    };
    let frames = ((SAMPLE_RATE * dur_ms) / 1000) as usize;
    let mut pcm = Vec::<i16>::with_capacity(frames * 2);

    for i in 0..frames {
        let t = i as f32 / SAMPLE_RATE as f32;
        let norm = i as f32 / frames.max(1) as f32;

        let sample = match kind {
            UiSoundKind::NotchExpand => {
                // Soft damped organic bloom (230Hz -> 360Hz glide + warm octave harmonic)
                let env = (norm * std::f32::consts::PI).sin().powf(0.8) * (-norm * 4.2).exp();
                let f = 230.0 + 130.0 * (1.0 - (-norm * 5.0).exp());
                let phase = std::f32::consts::TAU * f * t;
                (phase.sin() * 0.78 + (phase * 2.0).sin() * 0.16) * env * 0.65
            }
            UiSoundKind::TabSwitch => {
                // Whisper-quiet tactile glass tap (~22ms)
                let attack = (norm / 0.12).clamp(0.0, 1.0);
                let env = attack * (-norm * 10.5).exp();
                let s1 = (std::f32::consts::TAU * 980.0 * t).sin();
                let s2 = (std::f32::consts::TAU * 1960.0 * t).sin() * 0.25;
                (s1 + s2) * env * 0.48
            }
            UiSoundKind::PhoneFileReceived => {
                // Warm Apple-style dual-note glass chime: E5 (659.25Hz) -> B5 (987.77Hz)
                let n1_env = if t < 0.12 {
                    (t / 0.008).clamp(0.0, 1.0) * (-t * 24.0).exp()
                } else {
                    0.0
                };
                let t2 = (t - 0.055).max(0.0);
                let n2_env = if t >= 0.055 {
                    (t2 / 0.008).clamp(0.0, 1.0) * (-t2 * 18.0).exp()
                } else {
                    0.0
                };
                let n1 = (std::f32::consts::TAU * 659.25 * t).sin()
                    + (std::f32::consts::TAU * 1318.5 * t).sin() * 0.14;
                let n2 = (std::f32::consts::TAU * 987.77 * t2).sin()
                    + (std::f32::consts::TAU * 1975.5 * t2).sin() * 0.12;
                (n1 * n1_env * 0.52 + n2 * n2_env * 0.58) * 0.72
            }
            UiSoundKind::ClipboardSynced => {
                // Airy crystalline double tap: G5 (783.99Hz) -> C6 (1046.5Hz)
                let e1 = (t / 0.004).clamp(0.0, 1.0) * (-t * 42.0).exp();
                let t2 = (t - 0.028).max(0.0);
                let e2 = if t >= 0.028 {
                    (t2 / 0.004).clamp(0.0, 1.0) * (-t2 * 36.0).exp()
                } else {
                    0.0
                };
                let s1 = (std::f32::consts::TAU * 783.99 * t).sin();
                let s2 = (std::f32::consts::TAU * 1046.50 * t2).sin();
                (s1 * e1 * 0.45 + s2 * e2 * 0.52) * 0.65
            }
            UiSoundKind::TimerComplete => {
                // Soft ascending dual-bell completion chime: C6 (1046.5Hz) -> E6 (1318.5Hz)
                let e1 = (t / 0.008).clamp(0.0, 1.0) * (-t * 16.0).exp();
                let t2 = (t - 0.085).max(0.0);
                let e2 = if t >= 0.085 {
                    (t2 / 0.008).clamp(0.0, 1.0) * (-t2 * 13.0).exp()
                } else {
                    0.0
                };
                let n1 = (std::f32::consts::TAU * 1046.50 * t).sin() * 0.8 + (std::f32::consts::TAU * 2093.0 * t).sin() * 0.14;
                let n2 = (std::f32::consts::TAU * 1318.51 * t2).sin() * 0.8 + (std::f32::consts::TAU * 2637.0 * t2).sin() * 0.14;
                (n1 * e1 * 0.50 + n2 * e2 * 0.58) * 0.72
            }
        };

        let val = (sample * master * 32767.0).round().clamp(-32767.0, 32767.0) as i16;
        pcm.push(val);
        pcm.push(val);
    }

    encode_stereo_wav(SAMPLE_RATE, &pcm)
}

fn encode_stereo_wav(sample_rate: u32, pcm_interleaved: &[i16]) -> Vec<u8> {
    let data_bytes = (pcm_interleaved.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate * 4;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in pcm_interleaved {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesized_wav_headers_are_valid_and_bounded() {
        for kind in [
            UiSoundKind::NotchExpand,
            UiSoundKind::TabSwitch,
            UiSoundKind::PhoneFileReceived,
            UiSoundKind::ClipboardSynced,
            UiSoundKind::TimerComplete,
        ] {
            let wav = synthesize_wav(kind, 0.5);
            assert!(wav.len() > 44);
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
            assert_eq!(&wav[36..40], b"data");
        }
    }
}
