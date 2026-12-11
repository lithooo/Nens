use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::Interface;
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFSample, IMFSinkWriter, IMFSourceReader, MFCreateAttributes,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFCreateSourceReaderFromURL, MFGetStrideForBitmapInfoHeader, MFMediaType_Audio,
    MFMediaType_Video, MFShutdown, MFStartup, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFVideoFormat_H264, MFVideoFormat_RGB32, MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION,
    MF_PD_DURATION, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_ANY_STREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};

pub(super) fn supports_native_input(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "m4v" | "mov" | "wmv" | "avi" | "asf" | "m4a" | "wav" | "mp3"
    )
}

pub(super) fn normalize_top_down_bgra(raw: &[u8], w: usize, h: usize, stride: i32) -> Vec<u8> {
    let row_bytes = w * 4;
    let mut out = vec![0u8; row_bytes * h];
    if w == 0 || h == 0 || raw.is_empty() {
        return out;
    }

    // If MF_MT_DEFAULT_STRIDE wasn't reported (or matched packed row_bytes) yet the decoded buffer
    // carries aligned row padding (e.g., 1080px vertical video padded to 1088px / 64-byte pitch),
    // infer the exact row pitch from buffer size.
    let effective_stride = if stride.unsigned_abs() as usize == row_bytes
        && raw.len() > row_bytes * h
        && raw.len() % h == 0
    {
        let inferred = (raw.len() / h) as i32;
        if stride < 0 { -inferred } else { inferred }
    } else {
        stride
    };

    let abs_stride = (effective_stride.unsigned_abs() as usize).max(row_bytes);
    if raw.len() == row_bytes * h && abs_stride > row_bytes {
        // Buffer was already tightly packed by ConvertToContiguousBuffer.
        out.copy_from_slice(raw);
        return out;
    }
    if raw.len() < h * abs_stride && effective_stride >= 0 {
        // Partial/padded trailing row: copy row-by-row up to available bytes.
        for row in 0..h {
            let src_off = row * abs_stride;
            if src_off >= raw.len() {
                break;
            }
            let avail = (raw.len() - src_off).min(row_bytes);
            let dst_off = row * row_bytes;
            out[dst_off..dst_off + avail].copy_from_slice(&raw[src_off..src_off + avail]);
        }
        return out;
    }
    let bottom_up = effective_stride < 0;
    for row in 0..h {
        let src_row = if bottom_up { h - 1 - row } else { row };
        let src_off = src_row * abs_stride;
        if src_off + row_bytes <= raw.len() {
            let dst_off = row * row_bytes;
            out[dst_off..dst_off + row_bytes].copy_from_slice(&raw[src_off..src_off + row_bytes]);
        }
    }
    out
}

fn rotate_bgra_if_needed(w: usize, h: usize, bgra: Vec<u8>, rot_deg: u32) -> (usize, usize, Vec<u8>) {
    match rot_deg % 360 {
        90 => {
            let (rw, rh, rbuf) = apply_rotate_bgra(w as u32, h as u32, &bgra, RotateOp::Cw90);
            (rw as usize, rh as usize, rbuf)
        }
        180 => {
            let (rw, rh, rbuf) = apply_rotate_bgra(w as u32, h as u32, &bgra, RotateOp::Rot180);
            (rw as usize, rh as usize, rbuf)
        }
        270 => {
            let (rw, rh, rbuf) = apply_rotate_bgra(w as u32, h as u32, &bgra, RotateOp::Ccw90);
            (rw as usize, rh as usize, rbuf)
        }
        _ => (w, h, bgra),
    }
}

fn bilinear_resize_bgra(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
    let mut dst = vec![0u8; dw * dh * 4];
    let rx = (sw.saturating_sub(1) as f32) / (dw.max(2) - 1) as f32;
    let ry = (sh.saturating_sub(1) as f32) / (dh.max(2) - 1) as f32;
    for dy in 0..dh {
        let sy_f = (dy as f32 * ry).min((sh - 1) as f32);
        let y0 = sy_f.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy_f - y0 as f32;
        for dx in 0..dw {
            let sx_f = (dx as f32 * rx).min((sw - 1) as f32);
            let x0 = sx_f.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx_f - x0 as f32;
            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let di = (dy * dw + dx) * 4;
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - fx) + src[i10 + c] as f32 * fx;
                let bot = src[i01 + c] as f32 * (1.0 - fx) + src[i11 + c] as f32 * fx;
                dst[di + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

struct SourceStreams {
    reader: IMFSourceReader,
    vid_idx: Option<u32>,
    aud_idx: Option<u32>,
    src_w: usize,
    src_h: usize,
    fps_num: u32,
    fps_den: u32,
    vid_stride: i32,
    vid_rotation_deg: u32,
    duration_hns: i64,
}

unsafe fn open_source_reader(src: &Path, want_vid: bool, want_aud: bool) -> Result<SourceStreams, String> {
    let mut attrs = None;
    let _ = MFCreateAttributes(&mut attrs, 1);
    if let Some(ref a) = attrs {
        let _ = a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
    }
    let url = HSTRING::from(src.to_string_lossy().as_ref());
    let reader: IMFSourceReader = MFCreateSourceReaderFromURL(&url, attrs.as_ref())
        .map_err(|e| format!("MFCreateSourceReaderFromURL: {e}"))?;

    let mut vid_idx = None;
    let mut aud_idx = None;
    let mut native_rot_deg = 0u32;
    for idx in 0..8u32 {
        let Ok(native) = reader.GetNativeMediaType(idx, 0) else {
            break;
        };
        if let Ok(major) = native.GetMajorType() {
            if major == MFMediaType_Video && vid_idx.is_none() && want_vid {
                vid_idx = Some(idx);
                native_rot_deg = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            } else if major == MFMediaType_Audio && aud_idx.is_none() && want_aud {
                aud_idx = Some(idx);
            }
        }
    }

    let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
    if let Some(vi) = vid_idx {
        let _ = reader.SetStreamSelection(vi, true);
    }
    if let Some(ai) = aud_idx {
        let _ = reader.SetStreamSelection(ai, true);
    }

    let mut duration_hns = 0i64;
    if let Ok(mut pv) = reader.GetPresentationAttribute(
        MF_SOURCE_READER_MEDIASOURCE.0 as u32,
        &MF_PD_DURATION,
    ) {
        if let Ok(hns) = i64::try_from(&pv) {
            duration_hns = hns.max(0);
        } else if let Ok(hns) = u64::try_from(&pv) {
            duration_hns = (hns.min(i64::MAX as u64)) as i64;
        }
        let _ = PropVariantClear(&mut pv);
    }

    let mut src_w = 0usize;
    let mut src_h = 0usize;
    let mut fps_num = 30u32;
    let mut fps_den = 1u32;
    let mut vid_stride = 0i32;
    let mut vid_rotation_deg = 0u32;

    if let Some(vi) = vid_idx {
        let req = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
        let _ = req.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = req.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
        reader
            .SetCurrentMediaType(vi, None, &req)
            .map_err(|e| format!("SetCurrentMediaType(RGB32): {e}"))?;
        if let Ok(cur) = reader.GetCurrentMediaType(vi) {
            if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                src_w = (sz >> 32) as usize;
                src_h = (sz & 0xFFFF_FFFF) as usize;
            }
            if let Ok(fr) = cur.GetUINT64(&MF_MT_FRAME_RATE) {
                let n = (fr >> 32) as u32;
                let d = (fr & 0xFFFF_FFFF) as u32;
                if n > 0 && d > 0 {
                    fps_num = n;
                    fps_den = d;
                }
            }
            vid_stride = cur
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|u| u as i32)
                .unwrap_or_else(|_| {
                    MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, src_w as u32)
                        .unwrap_or((src_w * 4) as i32)
                });
            let cur_rot = cur.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            vid_rotation_deg = if cur_rot % 360 != 0 {
                cur_rot % 360
            } else if (native_rot_deg == 90 || native_rot_deg == 270) && src_w > src_h {
                native_rot_deg
            } else {
                0
            };
        }
    }

    if let Some(ai) = aud_idx {
        let req = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(aud): {e}"))?;
        let _ = req.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
        let _ = req.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
        let _ = req.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
        let _ = req.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
        let _ = req.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
        let _ = req.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4);
        let _ = req.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000);
        if reader.SetCurrentMediaType(ai, None, &req).is_err() {
            aud_idx = None;
        }
    }

    Ok(SourceStreams {
        reader,
        vid_idx,
        aud_idx,
        src_w,
        src_h,
        fps_num,
        fps_den,
        vid_stride,
        vid_rotation_deg,
        duration_hns,
    })
}

pub(super) fn probe_video_duration_and_audio_mta(src: &Path) -> Option<(f64, bool)> {
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Option<(f64, bool)> {
            let s = open_source_reader(src, true, true).ok()?;
            let dur = (s.duration_hns.max(0) as f64) / 10_000_000.0;
            Some((dur, s.aud_idx.is_some()))
        })();
        if mf_ok {
            let _ = MFShutdown();
        }
        if co_ok {
            CoUninitialize();
        }
        res
    }
}

pub(super) fn probe_and_decode_video_frame_mta(
    src: &Path,
    seek_secs: f64,
    max_dim: u32,
) -> Option<PreviewResult> {
    let file_size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Option<PreviewResult> {
            let s = open_source_reader(src, true, true).ok()?;
            let vi = s.vid_idx?;
            if s.src_w < 2 || s.src_h < 2 {
                return None;
            }
            let mut duration_secs = 0.0f64;
            if let Ok(mut pv) = s.reader.GetPresentationAttribute(
                MF_SOURCE_READER_MEDIASOURCE.0 as u32,
                &MF_PD_DURATION,
            ) {
                if let Ok(hns) = u64::try_from(&pv) {
                    duration_secs = hns as f64 / 10_000_000.0;
                } else if let Ok(hns) = i64::try_from(&pv) {
                    duration_secs = (hns.max(0)) as f64 / 10_000_000.0;
                }
                let _ = PropVariantClear(&mut pv);
            }

            if seek_secs > 0.05 {
                let target_hns = (seek_secs.min((duration_secs - 0.1).max(0.0)) * 10_000_000.0) as i64;
                if target_hns > 0 {
                    let pv = PROPVARIANT::from(target_hns);
                    let _ = s.reader.SetCurrentPosition(&GUID::zeroed(), &pv);
                }
            }

            for _ in 0..16 {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample: Option<IMFSample> = None;
                if s.reader
                    .ReadSample(vi, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                    .is_err()
                {
                    return None;
                }
                if (flags & 0x0000_0002) != 0 {
                    return None;
                }
                if let Some(smp) = sample {
                    if let Some(top_raw) = read_video_sample_top_down_bgra(&smp, s.src_w, s.src_h, s.vid_stride) {
                        let (rot_w, rot_h, top) =
                            rotate_bgra_if_needed(s.src_w, s.src_h, top_raw, s.vid_rotation_deg);
                        let md = max_dim.max(16) as f32;
                        let scale = (md / rot_w.max(rot_h) as f32).min(1.0);
                        let dw = ((rot_w as f32 * scale).round() as usize).max(16);
                        let dh = ((rot_h as f32 * scale).round() as usize).max(16);
                        let mut scaled = bilinear_resize_bgra(&top, rot_w, rot_h, dw, dh);
                        for px in scaled.chunks_exact_mut(4) {
                            px[3] = 255;
                        }
                        return Some(PreviewResult {
                            width: dw as u32,
                            height: dh as u32,
                            bgra: scaled,
                            probe: MediaProbeInfo {
                                width: rot_w as u32,
                                height: rot_h as u32,
                                duration_secs,
                                fps: s.fps_num as f32 / s.fps_den.max(1) as f32,
                                has_audio: s.aud_idx.is_some(),
                                page_count: 0,
                                file_size,
                            },
                        });
                    }
                }
            }
            None
        })();
        if mf_ok {
            let _ = MFShutdown();
        }
        if co_ok {
            CoUninitialize();
        }
        res
    }
}

#[allow(dead_code)]
pub(super) fn decode_first_video_frame_bgra(
    src: &Path,
    max_dim: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    probe_and_decode_video_frame_mta(src, 0.0, max_dim).map(|r| (r.width, r.height, r.bgra))
}

unsafe fn read_video_sample_top_down_bgra(
    sample: &IMFSample,
    w: usize,
    h: usize,
    default_stride: i32,
) -> Option<Vec<u8>> {
    if w == 0 || h == 0 {
        return None;
    }
    if let Ok(buf) = sample.GetBufferByIndex(0) {
        if let Ok(buf2d) = buf.cast::<IMF2DBuffer>() {
            let mut scanline0: *mut u8 = std::ptr::null_mut();
            let mut pitch: i32 = 0;
            if buf2d.Lock2D(&mut scanline0, &mut pitch).is_ok() {
                let row_bytes = w * 4;
                let mut out = vec![0u8; row_bytes * h];
                if !scanline0.is_null() && pitch.unsigned_abs() as usize >= row_bytes {
                    for row in 0..h {
                        let src_ptr = scanline0.offset(row as isize * pitch as isize);
                        let src_row = std::slice::from_raw_parts(src_ptr, row_bytes);
                        let dst_off = row * row_bytes;
                        out[dst_off..dst_off + row_bytes].copy_from_slice(src_row);
                    }
                    let _ = buf2d.Unlock2D();
                    return Some(out);
                }
                let _ = buf2d.Unlock2D();
            }
        }
    }
    read_sample_bytes(sample).map(|raw| normalize_top_down_bgra(&raw, w, h, default_stride))
}

unsafe fn read_sample_bytes(sample: &IMFSample) -> Option<Vec<u8>> {
    let buf = sample.ConvertToContiguousBuffer().ok()?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut cur_len = 0u32;
    buf.Lock(&mut ptr, None, Some(&mut cur_len)).ok()?;
    let out = if !ptr.is_null() && cur_len > 0 {
        std::slice::from_raw_parts(ptr, cur_len as usize).to_vec()
    } else {
        Vec::new()
    };
    let _ = buf.Unlock();
    Some(out)
}

unsafe fn write_sample_bytes(
    sink: &IMFSinkWriter,
    stream_idx: u32,
    bytes: &[u8],
    pts_100ns: i64,
    dur_100ns: i64,
) -> Result<(), String> {
    if bytes.is_empty() {
        return Ok(());
    }
    let len = bytes.len() as u32;
    let buf = MFCreateMemoryBuffer(len).map_err(|e| format!("MFCreateMemoryBuffer: {e}"))?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    buf.Lock(&mut ptr, None, None).map_err(|e| format!("buf.Lock: {e}"))?;
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    let _ = buf.Unlock();
    let _ = buf.SetCurrentLength(len);
    let sample = MFCreateSample().map_err(|e| format!("MFCreateSample: {e}"))?;
    let _ = sample.AddBuffer(&buf);
    let _ = sample.SetSampleTime(pts_100ns);
    if dur_100ns > 0 {
        let _ = sample.SetSampleDuration(dur_100ns);
    }
    sink.WriteSample(stream_idx, &sample)
        .map_err(|e| format!("SinkWriter WriteSample: {e}"))
}

unsafe fn open_mp4_sink(
    dst: &Path,
    w: usize,
    h: usize,
    fps_num: u32,
    fps_den: u32,
    v_bitrate: u32,
    with_audio: bool,
    a_bitrate_kbps: u32,
    enable_hw: bool,
) -> Result<(IMFSinkWriter, u32, Option<u32>), String> {
    let mut attrs = None;
    let _ = MFCreateAttributes(&mut attrs, 1);
    if let Some(ref a) = attrs {
        let _ = a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, if enable_hw { 1 } else { 0 });
    }
    let url = HSTRING::from(dst.to_string_lossy().as_ref());
    let sink = MFCreateSinkWriterFromURL(&url, None, attrs.as_ref())
        .map_err(|e| format!("MFCreateSinkWriterFromURL: {e}"))?;

    let v_out = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
    let _ = v_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    let _ = v_out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264);
    let _ = v_out.SetUINT32(&MF_MT_AVG_BITRATE, v_bitrate.clamp(450_000, 14_000_000));
    let _ = v_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
    let _ = v_out.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64));
    let _ = v_out.SetUINT64(&MF_MT_FRAME_RATE, ((fps_num as u64) << 32) | (fps_den as u64));
    let v_idx = sink.AddStream(&v_out).map_err(|e| format!("AddStream(H264): {e}"))?;

    let v_in = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
    let _ = v_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    let _ = v_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
    let _ = v_in.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32);
    let _ = v_in.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64));
    let _ = v_in.SetUINT64(&MF_MT_FRAME_RATE, ((fps_num as u64) << 32) | (fps_den as u64));
    let _ = v_in.SetUINT32(&MF_MT_DEFAULT_STRIDE, (w * 4) as u32);
    sink.SetInputMediaType(v_idx, &v_in, None)
        .map_err(|e| format!("SetInputMediaType(RGB32): {e}"))?;

    let mut a_idx = None;
    if with_audio {
        if let Ok(idx) = add_aac_audio_stream(&sink, a_bitrate_kbps) {
            a_idx = Some(idx);
        }
    }
    sink.BeginWriting().map_err(|e| format!("BeginWriting: {e}"))?;
    Ok((sink, v_idx, a_idx))
}

unsafe fn add_aac_audio_stream(sink: &IMFSinkWriter, a_bitrate_kbps: u32) -> Result<u32, String> {
    let avg_bps = match a_bitrate_kbps {
        0..=112 => 12_000,
        113..=144 => 16_000,
        145..=176 => 20_000,
        _ => 24_000,
    };
    let a_out = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(a_out): {e}"))?;
    let _ = a_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
    let _ = a_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC);
    let _ = a_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
    let _ = a_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
    let _ = a_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
    let _ = a_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, avg_bps);

    let a_in = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(a_in): {e}"))?;
    let _ = a_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
    let _ = a_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
    let _ = a_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
    let _ = a_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
    let _ = a_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
    let _ = a_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4);
    let _ = a_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000);

    let idx = sink.AddStream(&a_out).map_err(|e| format!("AddStream(AAC): {e}"))?;
    sink.SetInputMediaType(idx, &a_in, None)
        .map_err(|e| format!("SetInputMediaType(PCM): {e}"))?;
    Ok(idx)
}

pub(super) fn transcode_video(
    src: &Path,
    dst: &Path,
    opts: &TransformOptions,
    keep_audio: bool,
    target_height: Option<usize>,
    trim_window: Option<(u32, u32)>,
    v_bitrate: u32,
    cancel: &AtomicBool,
    on_progress: &impl Fn(f32, &str),
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled by user".into());
    }
    unsafe {
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Result<(), String> {
            let s = open_source_reader(src, true, keep_audio)?;
            if s.vid_idx.is_none() || s.src_w < 2 || s.src_h < 2 {
                return Err("No decodable video stream found".into());
            }
            let (eff_w, eff_h) = if s.vid_rotation_deg == 90 || s.vid_rotation_deg == 270 {
                (s.src_h, s.src_w)
            } else {
                (s.src_w, s.src_h)
            };
            let (out_w, out_h) = if let Some(th) = target_height {
                let th_even = ((th.max(120) / 2) * 2).max(16);
                let w_scaled = (((eff_w as f64) * (th_even as f64 / eff_h as f64)).round() as usize).max(16);
                (((w_scaled / 2) * 2).max(16), th_even)
            } else {
                (((eff_w / 2) * 2).max(16), ((eff_h / 2) * 2).max(16))
            };

            let (sink, v_out_idx, a_out_idx) = match open_mp4_sink(
                dst,
                out_w,
                out_h,
                s.fps_num,
                s.fps_den,
                v_bitrate,
                keep_audio && s.aud_idx.is_some(),
                opts.audio_bitrate_kbps,
                true,
            ) {
                Ok(ok) => ok,
                Err(_) => open_mp4_sink(
                    dst,
                    out_w,
                    out_h,
                    s.fps_num,
                    s.fps_den,
                    v_bitrate,
                    keep_audio && s.aud_idx.is_some(),
                    opts.audio_bitrate_kbps,
                    false,
                )?,
            };

            let start_hns = trim_window.map(|(st, _)| st as i64 * 10_000_000).unwrap_or(0);
            let end_hns = trim_window
                .map(|(st, en)| en.max(st + 1) as i64 * 10_000_000)
                .unwrap_or(i64::MAX);
            if start_hns > 0 {
                let pv = PROPVARIANT::from(start_hns);
                let _ = s.reader.SetCurrentPosition(&GUID::zeroed(), &pv);
            }
            let est_span_hns = if trim_window.is_some() {
                (end_hns - start_hns).max(10_000_000)
            } else {
                s.duration_hns.max(10_000_000)
            };

            let frame_dur = ((10_000_000u64 * s.fps_den as u64) / s.fps_num.max(1) as u64) as i64;
            let mut vid_done = s.vid_idx.is_none();
            let mut aud_done = s.aud_idx.is_none() || a_out_idx.is_none();
            let mut base_ts: Option<i64> = None;
            let mut last_v_ts: i64 = -1;
            let mut last_a_ts: i64 = -1;
            let mut frame_cnt = 0usize;

            while !(vid_done && aud_done) {
                if cancel.load(Ordering::Relaxed) {
                    drop(sink);
                    let _ = fs::remove_file(dst);
                    return Err("Cancelled by user".into());
                }
                let mut stream_idx = 0u32;
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample: Option<IMFSample> = None;
                if s.reader
                    .ReadSample(
                        MF_SOURCE_READER_ANY_STREAM.0 as u32,
                        0,
                        Some(&mut stream_idx),
                        Some(&mut flags),
                        Some(&mut ts),
                        Some(&mut sample),
                    )
                    .is_err()
                {
                    break;
                }
                let eof = (flags & 0x0000_0002) != 0;
                if Some(stream_idx) == s.vid_idx && eof {
                    vid_done = true;
                    continue;
                }
                if Some(stream_idx) == s.aud_idx && eof {
                    aud_done = true;
                    continue;
                }
                let Some(smp) = sample else {
                    continue;
                };
                if ts < start_hns {
                    continue;
                }
                if ts > end_hns {
                    if Some(stream_idx) == s.vid_idx {
                        vid_done = true;
                    } else if Some(stream_idx) == s.aud_idx {
                        aud_done = true;
                    }
                    continue;
                }
                let origin = *base_ts.get_or_insert(ts);
                let adj_ts = (ts - origin).max(0);
                let dur = smp.GetSampleDuration().unwrap_or(0);

                if Some(stream_idx) == s.vid_idx {
                    if let Some(top_raw) = read_video_sample_top_down_bgra(&smp, s.src_w, s.src_h, s.vid_stride) {
                        let mono_ts = if adj_ts <= last_v_ts { last_v_ts + frame_dur.max(1) } else { adj_ts };
                        last_v_ts = mono_ts;
                        let (rw, rh, top) =
                            rotate_bgra_if_needed(s.src_w, s.src_h, top_raw, s.vid_rotation_deg);
                        let scaled = bilinear_resize_bgra(&top, rw, rh, out_w, out_h);
                        write_sample_bytes(
                            &sink,
                            v_out_idx,
                            &scaled,
                            mono_ts,
                            if dur > 0 { dur } else { frame_dur },
                        )?;
                        frame_cnt += 1;
                        if frame_cnt % 6 == 0 {
                            let frac = (mono_ts as f32 / est_span_hns as f32).clamp(0.05, 0.96);
                            on_progress(0.15 + frac * 0.78, "Encoding MP4 natively...");
                        }
                    }
                } else if Some(stream_idx) == s.aud_idx {
                    if let (Some(a_idx), Some(raw)) = (a_out_idx, read_sample_bytes(&smp)) {
                        let mono_ts = if adj_ts <= last_a_ts { last_a_ts + 1 } else { adj_ts };
                        last_a_ts = mono_ts;
                        write_sample_bytes(&sink, a_idx, &raw, mono_ts, dur)?;
                    }
                }
            }
            if frame_cnt == 0 {
                drop(sink);
                let _ = fs::remove_file(dst);
                return Err("No video frames in selected trim range".into());
            }
            sink.Finalize().map_err(|e| format!("MP4 Finalize: {e}"))?;
            Ok(())
        })();
        if mf_ok {
            let _ = MFShutdown();
        }
        res
    }
}

pub(super) fn video_to_gif(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    on_progress: &impl Fn(f32, &str),
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled by user".into());
    }
    unsafe {
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Result<(), String> {
            let s = open_source_reader(src, true, false)?;
            let vi = s.vid_idx.ok_or_else(|| "No decodable video stream".to_string())?;
            if s.src_w < 2 || s.src_h < 2 {
                return Err("Invalid video dimensions".into());
            }
            let (eff_w, eff_h) = if s.vid_rotation_deg == 90 || s.vid_rotation_deg == 270 {
                (s.src_h, s.src_w)
            } else {
                (s.src_w, s.src_h)
            };
            let max_w = 560usize;
            let dst_w = eff_w.min(max_w).max(16);
            let dst_h = (((eff_h as f64) * (dst_w as f64 / eff_w as f64)).round() as usize).max(16);
            let pal = crate::widgets::screen_recorder::build_232_palette();
            let mut f = File::create(dst).map_err(|e| format!("Create GIF failed: {e}"))?;
            crate::widgets::screen_recorder::write_gif_header(&mut f, dst_w as u16, dst_h as u16, &pal)
                .map_err(|e| format!("GIF header failed: {e}"))?;

            let target_step_hns: i64 = 1_000_000 / 15 * 10; // ~15 fps (66.7ms)
            let mut next_ts: i64 = 0;
            let mut idx_buf = vec![0u8; dst_w * dst_h];
            let mut frames = 0usize;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    drop(f);
                    let _ = fs::remove_file(dst);
                    return Err("Cancelled by user".into());
                }
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample: Option<IMFSample> = None;
                if s.reader
                    .ReadSample(vi, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                    .is_err()
                {
                    break;
                }
                if (flags & 0x0000_0002) != 0 {
                    break;
                }
                let Some(smp) = sample else {
                    continue;
                };
                if ts < next_ts {
                    continue;
                }
                next_ts = ts + target_step_hns;
                if let Some(top_raw) = read_video_sample_top_down_bgra(&smp, s.src_w, s.src_h, s.vid_stride) {
                    let (rw, rh, top) =
                        rotate_bgra_if_needed(s.src_w, s.src_h, top_raw, s.vid_rotation_deg);
                    let scaled = bilinear_resize_bgra(&top, rw, rh, dst_w, dst_h);
                    crate::widgets::screen_recorder::quantize_bgra_to_232(
                        &scaled, dst_w, dst_h, 1, dst_w, dst_h, &mut idx_buf,
                    );
                    crate::widgets::screen_recorder::write_gif_frame(
                        &mut f, dst_w as u16, dst_h as u16, 7, &idx_buf,
                    )
                    .map_err(|e| format!("GIF frame write failed: {e}"))?;
                    frames += 1;
                    if frames % 8 == 0 {
                        on_progress(0.45 + (frames as f32 / 240.0).min(0.48), "Encoding GIF natively...");
                    }
                    if frames >= 450 {
                        break;
                    }
                }
            }
            f.write_all(&[0x3B]).map_err(|e| format!("GIF trailer failed: {e}"))?;
            Ok(())
        })();
        if mf_ok {
            let _ = MFShutdown();
        }
        res
    }
}

pub(super) fn extract_or_transcode_audio(
    src: &Path,
    dst: &Path,
    want_m4a: bool,
    a_bitrate_kbps: u32,
    trim_window: Option<(u32, u32)>,
    cancel: &AtomicBool,
    on_progress: &impl Fn(f32, &str),
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled by user".into());
    }
    unsafe {
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Result<(), String> {
            let s = open_source_reader(src, false, true)?;
            let ai = s.aud_idx.ok_or_else(|| "No decodable audio stream found".to_string())?;
            let start_hns = trim_window.map(|(st, _)| st as i64 * 10_000_000).unwrap_or(0);
            let end_hns = trim_window
                .map(|(st, en)| en.max(st + 1) as i64 * 10_000_000)
                .unwrap_or(i64::MAX);
            if start_hns > 0 {
                let pv = PROPVARIANT::from(start_hns);
                let _ = s.reader.SetCurrentPosition(&GUID::zeroed(), &pv);
            }

            if want_m4a {
                let url = HSTRING::from(dst.to_string_lossy().as_ref());
                let sink = MFCreateSinkWriterFromURL(&url, None, None)
                    .map_err(|e| format!("M4A SinkWriter: {e}"))?;
                let a_out = add_aac_audio_stream(&sink, a_bitrate_kbps)?;
                sink.BeginWriting().map_err(|e| format!("M4A BeginWriting: {e}"))?;
                let mut base_ts: Option<i64> = None;
                let mut last_a_ts: i64 = -1;
                let mut cnt = 0usize;
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        drop(sink);
                        let _ = fs::remove_file(dst);
                        return Err("Cancelled by user".into());
                    }
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample: Option<IMFSample> = None;
                    if s.reader
                        .ReadSample(ai, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .is_err()
                    {
                        break;
                    }
                    if (flags & 0x0000_0002) != 0 || ts > end_hns {
                        break;
                    }
                    let Some(smp) = sample else {
                        continue;
                    };
                    if ts < start_hns {
                        continue;
                    }
                    let origin = *base_ts.get_or_insert(ts);
                    let adj_ts = (ts - origin).max(0);
                    let mono_ts = if adj_ts <= last_a_ts { last_a_ts + 1 } else { adj_ts };
                    last_a_ts = mono_ts;
                    let dur = smp.GetSampleDuration().unwrap_or(0);
                    if let Some(raw) = read_sample_bytes(&smp) {
                        write_sample_bytes(&sink, a_out, &raw, mono_ts, dur)?;
                        cnt += 1;
                        if cnt % 20 == 0 {
                            on_progress(0.45, "Encoding AAC audio natively...");
                        }
                    }
                }
                if cnt == 0 {
                    drop(sink);
                    let _ = fs::remove_file(dst);
                    return Err("No audio samples in selected range".into());
                }
                sink.Finalize().map_err(|e| format!("M4A Finalize: {e}"))?;
                Ok(())
            } else {
                let mut pcm_bytes = Vec::with_capacity(256 * 1024);
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled by user".into());
                    }
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample: Option<IMFSample> = None;
                    if s.reader
                        .ReadSample(ai, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                        .is_err()
                    {
                        break;
                    }
                    if (flags & 0x0000_0002) != 0 || ts > end_hns {
                        break;
                    }
                    let Some(smp) = sample else {
                        continue;
                    };
                    if ts < start_hns {
                        continue;
                    }
                    if let Some(raw) = read_sample_bytes(&smp) {
                        pcm_bytes.extend_from_slice(&raw);
                    }
                }
                let mut f = File::create(dst).map_err(|e| format!("Create WAV failed: {e}"))?;
                let riff_sz = 36u32.saturating_add(pcm_bytes.len() as u32);
                f.write_all(b"RIFF").map_err(|e| e.to_string())?;
                f.write_all(&riff_sz.to_le_bytes()).map_err(|e| e.to_string())?;
                f.write_all(b"WAVEfmt ").map_err(|e| e.to_string())?;
                f.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?;
                f.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?; // PCM
                f.write_all(&2u16.to_le_bytes()).map_err(|e| e.to_string())?; // Stereo
                f.write_all(&48_000u32.to_le_bytes()).map_err(|e| e.to_string())?;
                f.write_all(&192_000u32.to_le_bytes()).map_err(|e| e.to_string())?;
                f.write_all(&4u16.to_le_bytes()).map_err(|e| e.to_string())?;
                f.write_all(&16u16.to_le_bytes()).map_err(|e| e.to_string())?;
                f.write_all(b"data").map_err(|e| e.to_string())?;
                f.write_all(&(pcm_bytes.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
                f.write_all(&pcm_bytes).map_err(|e| e.to_string())?;
                Ok(())
            }
        })();
        if mf_ok {
            let _ = MFShutdown();
        }
        res
    }
}

pub(super) fn try_run_av_mf_native(
    p: &Path,
    dir: &Path,
    stem: &str,
    in_ext: &str,
    opts: &TransformOptions,
    cancel: &AtomicBool,
    on_progress: &impl Fn(f32, &str),
) -> Result<Option<PathBuf>, String> {
    if !supports_native_input(in_ext) {
        return Ok(None);
    }
    match opts.tool {
        TransformTool::VideoCompress => {
            let q = opts.quality.clamp(10, 100) as u32;
            let br = (500_000 + q * 75_000).clamp(500_000, 8_000_000);
            let out = unique_out_path(dir, stem, "_compressed", "mp4");
            transcode_video(p, &out, opts, true, None, None, br, cancel, on_progress)?;
            Ok(Some(out))
        }
        TransformTool::VideoResize => {
            let out = unique_out_path(dir, stem, &format!("_{}", opts.video_res.label()), "mp4");
            transcode_video(
                p,
                &out,
                opts,
                true,
                Some(opts.video_res.height() as usize),
                None,
                3_200_000,
                cancel,
                on_progress,
            )?;
            Ok(Some(out))
        }
        TransformTool::VideoMute => {
            let out = unique_out_path(dir, stem, "_muted", "mp4");
            transcode_video(p, &out, opts, false, None, None, 3_600_000, cancel, on_progress)?;
            Ok(Some(out))
        }
        TransformTool::VideoTrim => {
            let out = unique_out_path(dir, stem, "_trim", "mp4");
            transcode_video(
                p,
                &out,
                opts,
                true,
                None,
                Some((opts.trim_start_sec, opts.trim_end_sec)),
                3_600_000,
                cancel,
                on_progress,
            )?;
            Ok(Some(out))
        }
        TransformTool::VideoConvert => match opts.video_format {
            VideoTargetFormat::Mp4 => {
                let out = unique_out_path(dir, stem, "_converted", "mp4");
                transcode_video(p, &out, opts, true, None, None, 3_600_000, cancel, on_progress)?;
                Ok(Some(out))
            }
            VideoTargetFormat::Gif => {
                let out = unique_out_path(dir, stem, "_converted", "gif");
                video_to_gif(p, &out, cancel, on_progress)?;
                Ok(Some(out))
            }
        },
        TransformTool::VideoExtractAudio | TransformTool::AudioConvert | TransformTool::AudioCompress => {
            if opts.tool != TransformTool::AudioCompress && opts.audio_format == AudioTargetFormat::Mp3 {
                return Ok(None); // MP3 encoding needs LAME via portable FFmpeg
            }
            let want_m4a = opts.tool == TransformTool::AudioCompress
                || opts.audio_format == AudioTargetFormat::M4a;
            let ext = if want_m4a { "m4a" } else { "wav" };
            let suf = if opts.tool == TransformTool::AudioCompress { "_compressed" } else { "_audio" };
            let out = unique_out_path(dir, stem, suf, ext);
            extract_or_transcode_audio(p, &out, want_m4a, opts.audio_bitrate_kbps, None, cancel, on_progress)?;
            Ok(Some(out))
        }
        TransformTool::AudioTrim => {
            let out = unique_out_path(dir, stem, "_trim", "m4a");
            extract_or_transcode_audio(
                p,
                &out,
                true,
                opts.audio_bitrate_kbps,
                Some((opts.trim_start_sec, opts.trim_end_sec)),
                cancel,
                on_progress,
            )?;
            Ok(Some(out))
        }
        _ => Ok(None),
    }
}

