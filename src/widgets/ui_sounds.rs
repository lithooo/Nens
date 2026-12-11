//! Subtle, ultra-clean procedural Apple-style UI micro-sounds synthesized in-memory
//! (48 kHz 16-bit stereo WAV) and played asynchronously on a dedicated low-overhead thread.

use std::f32::consts::{PI, TAU};
use std::sync::{mpsc, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};

use crate::config::UiSoundProfile;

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
    tx: mpsc::SyncSender<(UiSoundKind, UiSoundProfile, f32)>,
}

static SOUND_WORKER: OnceLock<SoundSender> = OnceLock::new();

fn worker() -> &'static SoundSender {
    SOUND_WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<(UiSoundKind, UiSoundProfile, f32)>(8);
        std::thread::Builder::new()
            .name("mynotch-ui-sounds".into())
            .spawn(move || {
                while let Ok((mut kind, mut profile, mut vol)) = rx.recv() {
                    // Drain queued sounds so rapid interactions only play the freshest tap
                    while let Ok((k2, p2, v2)) = rx.try_recv() {
                        kind = k2;
                        profile = p2;
                        vol = v2;
                    }
                    if !profile.is_enabled() || vol <= 0.005 {
                        continue;
                    }
                    let wav = synthesize_wav_for_profile(kind, profile, vol);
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

/// Triggers an ultra-subtle procedural micro-sound if enabled (legacy helper using `SoftMinimal`).
/// Never blocks the UI thread.
#[allow(dead_code)]
pub fn play_ui_sound(kind: UiSoundKind, enabled: bool, volume: f32) {
    let profile = if enabled {
        UiSoundProfile::SoftMinimal
    } else {
        UiSoundProfile::Off
    };
    play_ui_sound_profile(kind, profile, volume);
}

/// Triggers a profile-specific procedural micro-sound. Never blocks the UI thread.
pub fn play_ui_sound_profile(kind: UiSoundKind, profile: UiSoundProfile, volume: f32) {
    if !profile.is_enabled() {
        return;
    }
    let vol = sanitize_volume(volume);
    if vol <= 0.005 {
        return;
    }
    let _ = worker().tx.try_send((kind, profile, vol));
}

/// Live preview trigger for Settings Studio when changing `UiSoundProfile` or `ui_sound_volume`.
pub fn preview_ui_sound(profile: UiSoundProfile, volume: f32) {
    play_ui_sound_profile(UiSoundKind::NotchExpand, profile, volume);
}

#[inline]
fn sanitize_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Deterministic pseudo-noise in [-1.0, 1.0] for crisp mechanical transient texture.
#[inline]
fn det_noise(sample_idx: usize) -> f32 {
    let mut x = (sample_idx as u32).wrapping_mul(0x9E37_79B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    ((x & 0xFFFF) as f32 / 32767.5) - 1.0
}

fn duration_ms(kind: UiSoundKind, profile: UiSoundProfile) -> u32 {
    match (profile, kind) {
        (UiSoundProfile::Off, _) => 16,
        (UiSoundProfile::SoftMinimal, UiSoundKind::NotchExpand) => 62,
        (UiSoundProfile::SoftMinimal, UiSoundKind::TabSwitch) => 24,
        (UiSoundProfile::SoftMinimal, UiSoundKind::PhoneFileReceived) => 175,
        (UiSoundProfile::SoftMinimal, UiSoundKind::ClipboardSynced) => 78,
        (UiSoundProfile::SoftMinimal, UiSoundKind::TimerComplete) => 240,
        (UiSoundProfile::GlassTap, UiSoundKind::NotchExpand) => 72,
        (UiSoundProfile::GlassTap, UiSoundKind::TabSwitch) => 30,
        (UiSoundProfile::GlassTap, UiSoundKind::PhoneFileReceived) => 195,
        (UiSoundProfile::GlassTap, UiSoundKind::ClipboardSynced) => 92,
        (UiSoundProfile::GlassTap, UiSoundKind::TimerComplete) => 265,
        (UiSoundProfile::CrispMechanical, UiSoundKind::NotchExpand) => 34,
        (UiSoundProfile::CrispMechanical, UiSoundKind::TabSwitch) => 16,
        (UiSoundProfile::CrispMechanical, UiSoundKind::PhoneFileReceived) => 115,
        (UiSoundProfile::CrispMechanical, UiSoundKind::ClipboardSynced) => 48,
        (UiSoundProfile::CrispMechanical, UiSoundKind::TimerComplete) => 190,
        (UiSoundProfile::ApplePop, UiSoundKind::NotchExpand) => 68,
        (UiSoundProfile::ApplePop, UiSoundKind::TabSwitch) => 28,
        (UiSoundProfile::ApplePop, UiSoundKind::PhoneFileReceived) => 185,
        (UiSoundProfile::ApplePop, UiSoundKind::ClipboardSynced) => 84,
        (UiSoundProfile::ApplePop, UiSoundKind::TimerComplete) => 250,
    }
}

fn sample_soft_minimal(kind: UiSoundKind, i: usize, frames: usize) -> f32 {
    let t = i as f32 / SAMPLE_RATE as f32;
    let norm = i as f32 / frames.max(1) as f32;
    match kind {
        UiSoundKind::NotchExpand => {
            let env = (norm * PI).sin().powf(0.8) * (-norm * 4.2).exp();
            let f = 230.0 + 130.0 * (1.0 - (-norm * 5.0).exp());
            let phase = TAU * f * t;
            (phase.sin() * 0.78 + (phase * 2.0).sin() * 0.16) * env * 0.65
        }
        UiSoundKind::TabSwitch => {
            let attack = (norm / 0.12).clamp(0.0, 1.0);
            let env = attack * (-norm * 10.5).exp();
            let s1 = (TAU * 980.0 * t).sin();
            let s2 = (TAU * 1960.0 * t).sin() * 0.25;
            (s1 + s2) * env * 0.48
        }
        UiSoundKind::PhoneFileReceived => {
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
            let n1 = (TAU * 659.25 * t).sin() + (TAU * 1318.5 * t).sin() * 0.14;
            let n2 = (TAU * 987.77 * t2).sin() + (TAU * 1975.5 * t2).sin() * 0.12;
            (n1 * n1_env * 0.52 + n2 * n2_env * 0.58) * 0.72
        }
        UiSoundKind::ClipboardSynced => {
            let e1 = (t / 0.004).clamp(0.0, 1.0) * (-t * 42.0).exp();
            let t2 = (t - 0.028).max(0.0);
            let e2 = if t >= 0.028 {
                (t2 / 0.004).clamp(0.0, 1.0) * (-t2 * 36.0).exp()
            } else {
                0.0
            };
            let s1 = (TAU * 783.99 * t).sin();
            let s2 = (TAU * 1046.50 * t2).sin();
            (s1 * e1 * 0.45 + s2 * e2 * 0.52) * 0.65
        }
        UiSoundKind::TimerComplete => {
            let e1 = (t / 0.008).clamp(0.0, 1.0) * (-t * 16.0).exp();
            let t2 = (t - 0.085).max(0.0);
            let e2 = if t >= 0.085 {
                (t2 / 0.008).clamp(0.0, 1.0) * (-t2 * 13.0).exp()
            } else {
                0.0
            };
            let n1 = (TAU * 1046.50 * t).sin() * 0.8 + (TAU * 2093.0 * t).sin() * 0.14;
            let n2 = (TAU * 1318.51 * t2).sin() * 0.8 + (TAU * 2637.0 * t2).sin() * 0.14;
            (n1 * e1 * 0.50 + n2 * e2 * 0.58) * 0.72
        }
    }
}

fn sample_glass_tap(kind: UiSoundKind, i: usize, frames: usize) -> f32 {
    let t = i as f32 / SAMPLE_RATE as f32;
    let norm = i as f32 / frames.max(1) as f32;
    match kind {
        UiSoundKind::NotchExpand => {
            let attack = (t / 0.0025).clamp(0.0, 1.0);
            let env = attack * (-norm * 6.0).exp();
            let f1 = 1180.0;
            let f2 = 2840.0;
            let f3 = 4120.0;
            ((TAU * f1 * t).sin() * 0.56
                + (TAU * f2 * t).sin() * 0.28 * (-norm * 8.0).exp()
                + (TAU * f3 * t).sin() * 0.14 * (-norm * 12.0).exp())
                * env
                * 0.68
        }
        UiSoundKind::TabSwitch => {
            let attack = (t / 0.0015).clamp(0.0, 1.0);
            let env = attack * (-norm * 9.5).exp();
            let s1 = (TAU * 1560.0 * t).sin() * 0.62;
            let s2 = (TAU * 3490.0 * t).sin() * 0.28 * (-norm * 14.0).exp();
            (s1 + s2) * env * 0.56
        }
        UiSoundKind::PhoneFileReceived => {
            let e1 = (t / 0.003).clamp(0.0, 1.0) * (-t * 22.0).exp();
            let t2 = (t - 0.052).max(0.0);
            let e2 = if t >= 0.052 {
                (t2 / 0.003).clamp(0.0, 1.0) * (-t2 * 16.0).exp()
            } else {
                0.0
            };
            let n1 = (TAU * 880.0 * t).sin() * 0.65 + (TAU * 2340.0 * t).sin() * 0.22;
            let n2 = (TAU * 1318.51 * t2).sin() * 0.65 + (TAU * 3160.0 * t2).sin() * 0.20;
            (n1 * e1 * 0.54 + n2 * e2 * 0.62) * 0.72
        }
        UiSoundKind::ClipboardSynced => {
            let e1 = (t / 0.002).clamp(0.0, 1.0) * (-t * 36.0).exp();
            let t2 = (t - 0.026).max(0.0);
            let e2 = if t >= 0.026 {
                (t2 / 0.002).clamp(0.0, 1.0) * (-t2 * 30.0).exp()
            } else {
                0.0
            };
            let n1 = (TAU * 1174.66 * t).sin() * 0.72 + (TAU * 2940.0 * t).sin() * 0.20;
            let n2 = (TAU * 1567.98 * t2).sin() * 0.72 + (TAU * 3720.0 * t2).sin() * 0.20;
            (n1 * e1 * 0.50 + n2 * e2 * 0.56) * 0.68
        }
        UiSoundKind::TimerComplete => {
            let e1 = (t / 0.004).clamp(0.0, 1.0) * (-t * 14.0).exp();
            let t2 = (t - 0.088).max(0.0);
            let e2 = if t >= 0.088 {
                (t2 / 0.004).clamp(0.0, 1.0) * (-t2 * 11.5).exp()
            } else {
                0.0
            };
            let n1 = (TAU * 1174.66 * t).sin() * 0.65 + (TAU * 2950.0 * t).sin() * 0.24;
            let n2 = (TAU * 1760.0 * t2).sin() * 0.65 + (TAU * 3920.0 * t2).sin() * 0.22;
            (n1 * e1 * 0.52 + n2 * e2 * 0.60) * 0.72
        }
    }
}

fn sample_crisp_mechanical(kind: UiSoundKind, i: usize, frames: usize) -> f32 {
    let t = i as f32 / SAMPLE_RATE as f32;
    let norm = i as f32 / frames.max(1) as f32;
    match kind {
        UiSoundKind::NotchExpand => {
            let thock_env = (t / 0.0012).clamp(0.0, 1.0) * (-t * 140.0).exp();
            let click_env = (-t * 360.0).exp();
            let body = (TAU * (185.0 + 120.0 * (-t * 110.0).exp()) * t).sin() * thock_env;
            let click = (TAU * 2150.0 * t).sin() * 0.35 * click_env + det_noise(i) * 0.25 * click_env;
            (body * 0.72 + click * 0.55) * 0.78
        }
        UiSoundKind::TabSwitch => {
            let env = (t / 0.0008).clamp(0.0, 1.0) * (-norm * 14.0).exp();
            let transient = det_noise(i) * 0.38 * (-t * 520.0).exp();
            let tick = (TAU * 1420.0 * t).sin() * 0.55 + (TAU * 320.0 * t).sin() * 0.45;
            (tick * env + transient) * 0.68
        }
        UiSoundKind::PhoneFileReceived => {
            let e1 = (-t * 90.0).exp();
            let t2 = (t - 0.042).max(0.0);
            let e2 = if t >= 0.042 { (-t2 * 75.0).exp() } else { 0.0 };
            let c1 = (TAU * 480.0 * t).sin() * 0.6 + det_noise(i) * 0.18 * (-t * 300.0).exp();
            let c2 = (TAU * 720.0 * t2).sin() * 0.65 + (TAU * 1440.0 * t2).sin() * 0.22;
            (c1 * e1 + c2 * e2) * 0.68
        }
        UiSoundKind::ClipboardSynced => {
            let e1 = (-t * 180.0).exp();
            let t2 = (t - 0.020).max(0.0);
            let e2 = if t >= 0.020 { (-t2 * 160.0).exp() } else { 0.0 };
            let s1 = (TAU * 820.0 * t).sin() + det_noise(i) * 0.22 * (-t * 420.0).exp();
            let s2 = (TAU * 1180.0 * t2).sin();
            (s1 * e1 * 0.55 + s2 * e2 * 0.65) * 0.68
        }
        UiSoundKind::TimerComplete => {
            let e1 = (-t * 36.0).exp();
            let t2 = (t - 0.068).max(0.0);
            let e2 = if t >= 0.068 { (-t2 * 28.0).exp() } else { 0.0 };
            let n1 = (TAU * 620.0 * t).sin() + (TAU * 1860.0 * t).sin() * 0.2;
            let n2 = (TAU * 930.0 * t2).sin() + (TAU * 2400.0 * t2).sin() * 0.2;
            (n1 * e1 * 0.58 + n2 * e2 * 0.66) * 0.72
        }
    }
}

fn sample_apple_pop(kind: UiSoundKind, i: usize, frames: usize) -> f32 {
    let t = i as f32 / SAMPLE_RATE as f32;
    let norm = i as f32 / frames.max(1) as f32;
    match kind {
        UiSoundKind::NotchExpand => {
            let env = (norm * PI).sin().powf(0.65) * (-norm * 3.8).exp();
            let f = 320.0 + 360.0 * (1.0 - (-norm * 6.5).exp());
            let phase = TAU * f * t;
            (phase.sin() * 0.80 + (phase * 1.5).sin() * 0.18) * env * 0.72
        }
        UiSoundKind::TabSwitch => {
            let env = (t / 0.002).clamp(0.0, 1.0) * (-norm * 9.0).exp();
            let f = 540.0 + 420.0 * (1.0 - (-norm * 7.0).exp());
            (TAU * f * t).sin() * env * 0.60
        }
        UiSoundKind::PhoneFileReceived => {
            let e1 = (t / 0.005).clamp(0.0, 1.0) * (-t * 20.0).exp();
            let t2 = (t - 0.056).max(0.0);
            let e2 = if t >= 0.056 {
                (t2 / 0.005).clamp(0.0, 1.0) * (-t2 * 16.0).exp()
            } else {
                0.0
            };
            let f1 = 523.25 + 110.0 * (1.0 - (-t * 25.0).exp());
            let f2 = 783.99 + 150.0 * (1.0 - (-t2 * 25.0).exp());
            ((TAU * f1 * t).sin() * e1 * 0.56 + (TAU * f2 * t2).sin() * e2 * 0.64) * 0.72
        }
        UiSoundKind::ClipboardSynced => {
            let e1 = (t / 0.003).clamp(0.0, 1.0) * (-t * 34.0).exp();
            let t2 = (t - 0.028).max(0.0);
            let e2 = if t >= 0.028 {
                (t2 / 0.003).clamp(0.0, 1.0) * (-t2 * 30.0).exp()
            } else {
                0.0
            };
            let f1 = 680.0 + 180.0 * (1.0 - (-t * 40.0).exp());
            let f2 = 960.0 + 220.0 * (1.0 - (-t2 * 40.0).exp());
            ((TAU * f1 * t).sin() * e1 * 0.52 + (TAU * f2 * t2).sin() * e2 * 0.58) * 0.70
        }
        UiSoundKind::TimerComplete => {
            let e1 = (t / 0.006).clamp(0.0, 1.0) * (-t * 14.0).exp();
            let t2 = (t - 0.080).max(0.0);
            let e2 = if t >= 0.080 {
                (t2 / 0.006).clamp(0.0, 1.0) * (-t2 * 11.5).exp()
            } else {
                0.0
            };
            let n1 = (TAU * 880.0 * t).sin() * 0.78 + (TAU * 1760.0 * t).sin() * 0.18;
            let n2 = (TAU * 1318.51 * t2).sin() * 0.78 + (TAU * 2637.0 * t2).sin() * 0.18;
            (n1 * e1 * 0.54 + n2 * e2 * 0.62) * 0.74
        }
    }
}

/// Synthesizes a 48kHz 16-bit stereo WAV cue for the given sound kind, profile, and volume (`0.0..=1.0`).
pub fn synthesize_wav_for_profile(
    kind: UiSoundKind,
    profile: UiSoundProfile,
    volume: f32,
) -> Vec<u8> {
    let clamped_vol = sanitize_volume(volume);
    // Attenuate cleanly so even 100% stays refined, organic, and never clips
    let master = if profile.is_enabled() {
        0.38 * clamped_vol
    } else {
        0.0
    };
    let dur_ms = duration_ms(kind, profile);
    let frames = ((SAMPLE_RATE * dur_ms) / 1000).max(1) as usize;
    let mut pcm = Vec::<i16>::with_capacity(frames * 2);

    for i in 0..frames {
        let sample = if master <= 0.0 {
            0.0
        } else {
            match profile {
                UiSoundProfile::Off => 0.0,
                UiSoundProfile::SoftMinimal => sample_soft_minimal(kind, i, frames),
                UiSoundProfile::GlassTap => sample_glass_tap(kind, i, frames),
                UiSoundProfile::CrispMechanical => sample_crisp_mechanical(kind, i, frames),
                UiSoundProfile::ApplePop => sample_apple_pop(kind, i, frames),
            }
        };

        let scaled = (sample * master).clamp(-1.0, 1.0);
        let val = (scaled * 32767.0).round().clamp(-32767.0, 32767.0) as i16;
        pcm.push(val);
        pcm.push(val);
    }

    encode_stereo_wav(SAMPLE_RATE, &pcm)
}

/// Returns the peak absolute PCM sample amplitude (0..=32767) for a synthesized cue.
/// Useful for verifying volume scaling and non-clipping in unit tests.
#[allow(dead_code)]
pub fn peak_amplitude_for_profile(
    kind: UiSoundKind,
    profile: UiSoundProfile,
    volume: f32,
) -> i16 {
    let wav = synthesize_wav_for_profile(kind, profile, volume);
    wav.get(44..)
        .map(|data| {
            data.chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]).saturating_abs())
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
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
        for profile in UiSoundProfile::ALL {
            for kind in [
                UiSoundKind::NotchExpand,
                UiSoundKind::TabSwitch,
                UiSoundKind::PhoneFileReceived,
                UiSoundKind::ClipboardSynced,
                UiSoundKind::TimerComplete,
            ] {
                let wav = synthesize_wav_for_profile(kind, profile, 0.75);
                assert!(wav.len() > 44);
                assert_eq!(&wav[0..4], b"RIFF");
                assert_eq!(&wav[8..12], b"WAVE");
                assert_eq!(&wav[36..40], b"data");
            }
        }
    }

    #[test]
    fn volume_scaling_is_monotonic_and_never_clips() {
        for profile in [
            UiSoundProfile::SoftMinimal,
            UiSoundProfile::GlassTap,
            UiSoundProfile::CrispMechanical,
            UiSoundProfile::ApplePop,
        ] {
            let p_zero = peak_amplitude_for_profile(UiSoundKind::NotchExpand, profile, 0.0);
            let p_low = peak_amplitude_for_profile(UiSoundKind::NotchExpand, profile, 0.25);
            let p_high = peak_amplitude_for_profile(UiSoundKind::NotchExpand, profile, 1.0);
            assert_eq!(p_zero, 0);
            assert!(p_low > 0);
            assert!(p_high > p_low);
            assert!(p_high < 32767);
        }
        assert_eq!(
            peak_amplitude_for_profile(UiSoundKind::NotchExpand, UiSoundProfile::Off, 1.0),
            0
        );
    }
}
