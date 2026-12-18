use super::*;

pub(crate) fn shared_winhttp_session() -> Option<*mut core::ffi::c_void> {
    let sess = SHARED_WINHTTP_SESSION.get_or_init(|| unsafe {
        let agent = to_wide("MyNotch/1.0");
        let h = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        SharedHttpSession(h)
    });
    if sess.0.is_null() {
        None
    } else {
        Some(sess.0)
    }
}

/// Returns a direct no-proxy WinHTTP session handle for 100% offline localhost AI servers (Ollama / LM Studio).
pub(crate) fn local_winhttp_session() -> Option<*mut core::ffi::c_void> {
    let sess = LOCAL_WINHTTP_SESSION.get_or_init(|| unsafe {
        let agent = to_wide("MyNotchLocal/1.0");
        let h = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        SharedHttpSession(h)
    });
    if sess.0.is_null() {
        None
    } else {
        Some(sess.0)
    }
}

pub(super) fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn winhttp_request(
    verb: &str,
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
) -> Result<(u32, String), String> {
    winhttp_request_with_stop(verb, host, path, headers, body, None)
}

pub(crate) fn winhttp_request_with_stop(
    verb: &str,
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
    stop: Option<&AtomicBool>,
) -> Result<(u32, String), String> {
    let (status, _ct, bytes) =
        winhttp_request_bytes_with_stop(verb, host, path, headers, body, 45_000, stop)?;
    String::from_utf8(bytes)
        .map(|s| (status, s))
        .map_err(|e| format!("UTF-8 decode failed: {e}"))
}

#[inline]
pub(super) fn winhttp_optional_headers(headers_w: &[u16]) -> Option<&[u16]> {
    if headers_w.is_empty() {
        None
    } else {
        Some(headers_w)
    }
}

#[inline]
pub(super) fn winhttp_optional_body(body: &[u8]) -> Option<*const core::ffi::c_void> {
    if body.is_empty() {
        None
    } else {
        Some(body.as_ptr() as *const _)
    }
}

pub(crate) fn winhttp_request_bytes_with_stop(
    verb: &str,
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
    recv_timeout_ms: i32,
    stop: Option<&AtomicBool>,
) -> Result<(u32, String, Vec<u8>), String> {
    winhttp_request_bytes_endpoint(verb, true, host, 443, path, headers, body, recv_timeout_ms, stop)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn winhttp_request_bytes_endpoint(
    verb: &str,
    is_https: bool,
    host: &str,
    port: u16,
    path: &str,
    headers: &str,
    body: &[u8],
    recv_timeout_ms: i32,
    stop: Option<&AtomicBool>,
) -> Result<(u32, String, Vec<u8>), String> {
    if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
        return Err("Cancelled".into());
    }
    unsafe {
        let h_session = if is_https {
            shared_winhttp_session()
        } else {
            local_winhttp_session()
        }
        .ok_or_else(|| "WinHttpOpen failed".to_string())?;
        let host_w = to_wide(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), port, 0);
        if h_connect.is_null() {
            return Err("WinHttpConnect failed".into());
        }
        let verb_w = to_wide(verb);
        let path_w = to_wide(path);
        let flags = if is_https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            return Err("WinHttpOpenRequest failed".into());
        }

        let _ = WinHttpSetTimeouts(h_request, 10_000, 15_000, 15_000, recv_timeout_ms);

        let headers_w: Vec<u16> = headers.encode_utf16().collect();
        let ok = WinHttpSendRequest(
            h_request,
            winhttp_optional_headers(&headers_w),
            winhttp_optional_body(body),
            body.len() as u32,
            body.len() as u32,
            0,
        );

        let result = if ok.is_ok() && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut status_sz = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut status_sz,
                std::ptr::null_mut(),
            );
            let mut ct_buf = [0u16; 128];
            let mut ct_bytes = (ct_buf.len() * std::mem::size_of::<u16>()) as u32;
            let content_type = if WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_CONTENT_TYPE,
                PCWSTR::null(),
                Some(ct_buf.as_mut_ptr() as *mut _),
                &mut ct_bytes,
                std::ptr::null_mut(),
            )
            .is_ok()
            {
                let u16_len = (ct_bytes as usize) / std::mem::size_of::<u16>();
                String::from_utf16_lossy(&ct_buf[..u16_len.min(ct_buf.len())])
                    .trim_end_matches('\0')
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            } else {
                String::new()
            };

            let mut out = Vec::new();
            let mut cancelled = false;
            loop {
                if stop.is_some_and(|s| s.load(Ordering::Relaxed)) {
                    cancelled = true;
                    break;
                }
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let mut chunk = vec![0u8; avail as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(h_request, chunk.as_mut_ptr() as *mut _, avail, &mut read).is_err()
                    || read == 0
                {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
            }
            if cancelled {
                Err("Cancelled".into())
            } else {
                Ok((status, content_type, out))
            }
        } else {
            let err = windows::Win32::Foundation::GetLastError().0;
            Err(format!("Network request failed (Win32 error {err})"))
        };

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        result
    }
}

pub(super) fn winhttp_stream_post<F: FnMut(&str)>(
    host: &str,
    path: &str,
    headers: &str,
    body: &[u8],
    on_chunk: F,
) -> Result<u32, String> {
    winhttp_stream_post_endpoint(true, host, 443, path, headers, body, on_chunk)
}

pub(super) fn winhttp_stream_post_endpoint<F: FnMut(&str)>(
    is_https: bool,
    host: &str,
    port: u16,
    path: &str,
    headers: &str,
    body: &[u8],
    mut on_chunk: F,
) -> Result<u32, String> {
    unsafe {
        let h_session = if is_https {
            shared_winhttp_session()
        } else {
            local_winhttp_session()
        }
        .ok_or_else(|| "WinHttpOpen failed".to_string())?;

        let host_w = to_wide(host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), port, 0);
        if h_connect.is_null() {
            return Err("WinHttpConnect failed".into());
        }

        let verb_w = to_wide("POST");
        let path_w = to_wide(path);
        let flags = if is_https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let h_request = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_request.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            return Err("WinHttpOpenRequest failed".into());
        }

        // Tight <= 6s connect & first-byte timeout for cloud fallback; longer warmup window for local LLMs.
        if is_https {
            let _ = WinHttpSetTimeouts(h_request, 3_000, 5_000, 6_000, 6_000);
        } else {
            let _ = WinHttpSetTimeouts(h_request, 3_000, 5_000, 15_000, 45_000);
        }

        let headers_w: Vec<u16> = headers.encode_utf16().collect();
        let ok = WinHttpSendRequest(
            h_request,
            winhttp_optional_headers(&headers_w),
            winhttp_optional_body(body),
            body.len() as u32,
            body.len() as u32,
            0,
        );

        let result = if ok.is_ok() && WinHttpReceiveResponse(h_request, std::ptr::null_mut()).is_ok()
        {
            let mut status: u32 = 0;
            let mut status_sz = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut _ as *mut _),
                &mut status_sz,
                std::ptr::null_mut(),
            );
            let mut pending_bytes: Vec<u8> = Vec::new();
            let mut got_first_byte = false;
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = avail.min(16384);
                let mut chunk = vec![0u8; to_read as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(h_request, chunk.as_mut_ptr() as *mut _, to_read, &mut read)
                    .is_err()
                    || read == 0
                {
                    break;
                }
                if !got_first_byte {
                    got_first_byte = true;
                    let _ = WinHttpSetTimeouts(h_request, 3_000, 5_000, 6_000, 30_000);
                }
                pending_bytes.extend_from_slice(&chunk[..read as usize]);
                let valid_len = match std::str::from_utf8(&pending_bytes) {
                    Ok(valid) => {
                        on_chunk(valid);
                        pending_bytes.len()
                    }
                    Err(e) => {
                        let up_to = e.valid_up_to();
                        if up_to > 0 {
                            if let Ok(valid) = std::str::from_utf8(&pending_bytes[..up_to]) {
                                on_chunk(valid);
                            }
                        }
                        up_to
                    }
                };
                if valid_len > 0 {
                    pending_bytes.drain(..valid_len);
                }
            }
            if !pending_bytes.is_empty() {
                let lossy = String::from_utf8_lossy(&pending_bytes);
                on_chunk(&lossy);
            }
            Ok(status)
        } else {
            let err = windows::Win32::Foundation::GetLastError().0;
            Err(format!("Network request failed (Win32 error {err})"))
        };

        let _ = WinHttpCloseHandle(h_request);
        let _ = WinHttpCloseHandle(h_connect);
        result
    }
}

#[allow(dead_code)]
fn _unused_pwstr_check(_: PWSTR) {}

