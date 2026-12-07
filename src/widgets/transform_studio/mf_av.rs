#![allow(unused_imports)]
use super::*;

use super::*;
use windows::Win32::Media::MediaFoundation::{
    IMFSample, IMFSinkWriter, IMFSourceReader, MFCreateAttributes,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video, MFShutdown,
    MFStartup, MFAudioFormat_AAC, MFAudioFormat_PCM, MFVideoFormat_H264,
    MFVideoFormat_RGB32, MFVideoInterlace_Progressive, MFSTARTUP_NOSOCKET, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ANY_STREAM,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_VERSION,
};

pub(super) fn supports_native_input(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "m4v" | "mov" | "wmv" | "avi" | "asf" | "m4a" | "wav" | "mp3"
    )
}

fn normalize_top_down_bgra(raw: &[u8], w: usize, h: usize, stride: i32) -> Vec<u8> {
    let abs_stride = (stride.unsigned_abs() as usize).max(w * 4);
    let mut out = vec![0u8; w * h * 4];
    if raw.len() < h * abs_stride && stride >= 0 {
        let copy_len = raw.len().min(out.len());
        out[..copy_len].copy_from_slice(&raw[..copy_len]);
        return out;
    }
    let bottom_up = stride < 0;
    for row in 0..h {
        let src_row = if bottom_up { h - 1 - row } else { row };
        let src_off = src_row * abs_stride;
        if src_off + w * 4 <= raw.len() {
            let dst_off = row * w * 4;
            out[dst_off..dst_off + w * 4].copy_from_slice(&raw[src_off..src_off + w * 4]);
        }
    }
    out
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
    for idx in 0..8u32 {
        let Ok(native) = reader.GetNativeMediaType(idx, 0) else {
            break;
        };
        if let Ok(major) = native.GetMajorType() {
            if major == MFMediaType_Video && vid_idx.is_none() && want_vid {
                vid_idx = Some(idx);
            } else if major == MFMediaType_Audio && aud_idx.is_none() && want_aud {
                aud_idx = Some(idx);
            }
        }
    }

    let mut src_w = 0usize;
    let mut src_h = 0usize;
    let mut fps_num = 30u32;
    let mut fps_den = 1u32;
    let mut vid_stride = 0i32;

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
            vid_stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|u| u as i32).unwrap_or((src_w * 4) as i32);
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
    })
}

pub(super) fn decode_first_video_frame_bgra(
    src: &Path,
    max_dim: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let co_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Option<(u32, u32, Vec<u8>)> {
            let s = open_source_reader(src, true, false).ok()?;
            let vi = s.vid_idx?;
            if s.src_w < 2 || s.src_h < 2 {
                return None;
            }
            for _ in 0..8 {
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
                    if let Some(raw) = read_sample_bytes(&smp) {
                        let top = normalize_top_down_bgra(&raw, s.src_w, s.src_h, s.vid_stride);
                        let md = max_dim.max(16) as f32;
                        let scale = (md / s.src_w.max(s.src_h) as f32).min(1.0);
                        let dw = ((s.src_w as f32 * scale).round() as usize).max(16);
                        let dh = ((s.src_h as f32 * scale).round() as usize).max(16);
                        let mut scaled = bilinear_resize_bgra(&top, s.src_w, s.src_h, dw, dh);
                        for px in scaled.chunks_exact_mut(4) {
                            px[3] = 255;
                        }
                        return Some((dw as u32, dh as u32, scaled));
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
    on_progress: &impl Fn(f32, &str),
) -> Result<(), String> {
    unsafe {
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Result<(), String> {
            let s = open_source_reader(src, true, keep_audio)?;
            if s.vid_idx.is_none() || s.src_w < 2 || s.src_h < 2 {
                return Err("No decodable video stream found".into());
            }
            let (out_w, out_h) = if let Some(th) = target_height {
                let th_even = ((th.max(120) / 2) * 2).max(16);
                let w_scaled = (((s.src_w as f64) * (th_even as f64 / s.src_h as f64)).round() as usize).max(16);
                (((w_scaled / 2) * 2).max(16), th_even)
            } else {
                (((s.src_w / 2) * 2).max(16), ((s.src_h / 2) * 2).max(16))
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

            let frame_dur = ((10_000_000u64 * s.fps_den as u64) / s.fps_num.max(1) as u64) as i64;
            let mut vid_done = s.vid_idx.is_none();
            let mut aud_done = s.aud_idx.is_none() || a_out_idx.is_none();
            let mut base_ts: Option<i64> = None;
            let mut frame_cnt = 0usize;

            while !(vid_done && aud_done) {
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
                    if let Some(raw) = read_sample_bytes(&smp) {
                        let top = normalize_top_down_bgra(&raw, s.src_w, s.src_h, s.vid_stride);
                        let scaled = bilinear_resize_bgra(&top, s.src_w, s.src_h, out_w, out_h);
                        write_sample_bytes(
                            &sink,
                            v_out_idx,
                            &scaled,
                            adj_ts,
                            if dur > 0 { dur } else { frame_dur },
                        )?;
                        frame_cnt += 1;
                        if frame_cnt % 6 == 0 {
                            on_progress(0.35 + ((frame_cnt as f32 / 180.0).min(0.55)), "Encoding MP4 natively...");
                        }
                    }
                } else if Some(stream_idx) == s.aud_idx {
                    if let (Some(a_idx), Some(raw)) = (a_out_idx, read_sample_bytes(&smp)) {
                        write_sample_bytes(&sink, a_idx, &raw, adj_ts, dur)?;
                    }
                }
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
    on_progress: &impl Fn(f32, &str),
) -> Result<(), String> {
    unsafe {
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Result<(), String> {
            let s = open_source_reader(src, true, false)?;
            let vi = s.vid_idx.ok_or_else(|| "No decodable video stream".to_string())?;
            if s.src_w < 2 || s.src_h < 2 {
                return Err("Invalid video dimensions".into());
            }
            let max_w = 560usize;
            let dst_w = s.src_w.min(max_w).max(16);
            let dst_h = (((s.src_h as f64) * (dst_w as f64 / s.src_w as f64)).round() as usize).max(16);
            let pal = crate::widgets::screen_recorder::build_232_palette();
            let mut f = File::create(dst).map_err(|e| format!("Create GIF failed: {e}"))?;
            crate::widgets::screen_recorder::write_gif_header(&mut f, dst_w as u16, dst_h as u16, &pal)
                .map_err(|e| format!("GIF header failed: {e}"))?;

            let target_step_hns: i64 = 1_000_000 / 15 * 10; // ~15 fps (66.7ms)
            let mut next_ts: i64 = 0;
            let mut idx_buf = vec![0u8; dst_w * dst_h];
            let mut frames = 0usize;
            loop {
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
                if let Some(raw) = read_sample_bytes(&smp) {
                    let top = normalize_top_down_bgra(&raw, s.src_w, s.src_h, s.vid_stride);
                    let scaled = bilinear_resize_bgra(&top, s.src_w, s.src_h, dst_w, dst_h);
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
    on_progress: &impl Fn(f32, &str),
) -> Result<(), String> {
    unsafe {
        let mf_ok = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_ok();
        let res = (|| -> Result<(), String> {
            let s = open_source_reader(src, false, true)?;
            let ai = s.aud_idx.ok_or_else(|| "No decodable audio stream found".to_string())?;
            let start_hns = trim_window.map(|(st, _)| st as i64 * 10_000_000).unwrap_or(0);
            let end_hns = trim_window
                .map(|(st, en)| en.max(st + 1) as i64 * 10_000_000)
                .unwrap_or(i64::MAX);

            if want_m4a {
                let url = HSTRING::from(dst.to_string_lossy().as_ref());
                let sink = MFCreateSinkWriterFromURL(&url, None, None)
                    .map_err(|e| format!("M4A SinkWriter: {e}"))?;
                let a_out = add_aac_audio_stream(&sink, a_bitrate_kbps)?;
                sink.BeginWriting().map_err(|e| format!("M4A BeginWriting: {e}"))?;
                let mut base_ts: Option<i64> = None;
                let mut cnt = 0usize;
                loop {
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
                    let dur = smp.GetSampleDuration().unwrap_or(0);
                    if let Some(raw) = read_sample_bytes(&smp) {
                        write_sample_bytes(&sink, a_out, &raw, adj_ts, dur)?;
                        cnt += 1;
                        if cnt % 20 == 0 {
                            on_progress(0.45, "Encoding AAC audio natively...");
                        }
                    }
                }
                sink.Finalize().map_err(|e| format!("M4A Finalize: {e}"))?;
                Ok(())
            } else {
                let mut pcm_bytes = Vec::with_capacity(256 * 1024);
                loop {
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
            transcode_video(p, &out, opts, true, None, None, br, on_progress)?;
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
                on_progress,
            )?;
            Ok(Some(out))
        }
        TransformTool::VideoMute => {
            let out = unique_out_path(dir, stem, "_muted", "mp4");
            transcode_video(p, &out, opts, false, None, None, 3_600_000, on_progress)?;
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
                on_progress,
            )?;
            Ok(Some(out))
        }
        TransformTool::VideoConvert => match opts.video_format {
            VideoTargetFormat::Mp4 => {
                let out = unique_out_path(dir, stem, "_converted", "mp4");
                transcode_video(p, &out, opts, true, None, None, 3_600_000, on_progress)?;
                Ok(Some(out))
            }
            VideoTargetFormat::Gif => {
                let out = unique_out_path(dir, stem, "_converted", "gif");
                video_to_gif(p, &out, on_progress)?;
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
            extract_or_transcode_audio(p, &out, want_m4a, opts.audio_bitrate_kbps, None, on_progress)?;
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
                on_progress,
            )?;
            Ok(Some(out))
        }
    _ => Ok(None),
    }
}

