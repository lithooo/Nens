use super::*;

// =================================================================================================
// Legacy E2E Temporary QR Server + Windows Share / Bluetooth (Preserved as secondary fallback)
// =================================================================================================

pub struct PhoneDropServer {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    pub url: String,
    pub qr_matrix: Vec<Vec<bool>>,
    #[allow(dead_code)]
    pub file_path: PathBuf,
    pub file_name: String,
}

impl PhoneDropServer {
    #[cfg(test)]
    pub fn start(
        hwnd: HWND,
        file_path: PathBuf,
        mailbox: PhoneDropMailbox,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind("0.0.0.0:0")
            .map_err(|e| format!("Failed binding LAN server: {e}"))?;
        let _ = listener.set_nonblocking(true);
        let port = listener
            .local_addr()
            .map_err(|e| format!("local_addr failed: {e}"))?
            .port();
        let ip = detect_lan_ip().unwrap_or_else(|| "127.0.0.1".to_string());
        let token = generate_short_token();
        let url = format!("http://{ip}:{port}/d/{token}");
        let qr_matrix = encode_qr(&url).ok_or_else(|| "URL too long for QR".to_string())?;
        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let fp_bg = file_path.clone();
        let fn_bg = file_name.clone();
        let tok_bg = token.clone();
        let hwnd_raw = hwnd.0 as usize;

        logger::event(&format!(
            "[phone-drop] started LAN HTTP server at {} for '{}'",
            url, fn_bg
        ));

        let handle = std::thread::Builder::new()
            .name("MyNotchPhoneDrop".to_string())
            .spawn(move || {
                let started = Instant::now();
                let timeout = Duration::from_secs(300);
                while !stop_bg.load(Ordering::Relaxed) && started.elapsed() < timeout {
                    match listener.accept() {
                        Ok((stream, _addr)) => {
                            let fp = fp_bg.clone();
                            let fnm = fn_bg.clone();
                            let tok = tok_bg.clone();
                            let mb = mailbox.clone();
                            std::thread::spawn(move || {
                                handle_http_client(stream, hwnd_raw, &tok, &fp, &fnm, &mb);
                            });
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(45));
                        }
                        Err(_) => break,
                    }
                }
                logger::info("[phone-drop] LAN HTTP server stopped");
            })
            .ok();

        Ok(Self {
            stop,
            handle,
            url,
            qr_matrix,
            file_path,
            file_name,
        })
    }

    pub fn stop_now(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PhoneDropServer {
    fn drop(&mut self) {
        self.stop_now();
    }
}


pub(in crate::widgets::phone_drop) fn handle_http_client(
    mut stream: TcpStream,
    hwnd_raw: usize,
    token: &str,
    file_path: &Path,
    file_name: &str,
    mailbox: &PhoneDropMailbox,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let mut hdr_buf = Vec::with_capacity(2048);
    let mut byte = [0u8; 1];
    let mut found_end = false;
    while hdr_buf.len() < 16_384 {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                hdr_buf.push(byte[0]);
                if hdr_buf.ends_with(b"\r\n\r\n") {
                    found_end = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if !found_end {
        return;
    }


    let hdr_str = String::from_utf8_lossy(&hdr_buf);
    let mut lines = hdr_str.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    let mut content_len = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }

    let (path_only, query) = target.split_once('?').unwrap_or((target, ""));

    if method == "GET" && path_only == format!("/d/{token}") {
        let size_str = fs::metadata(file_path)
            .map(|m| format_human_bytes(m.len()))
            .unwrap_or_else(|_| "Ready".into());
        let escaped_name = html_escape(file_name);
        let html = format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Nens Drop</title>
<style>
body{{margin:0;min-height:100vh;background:#0c0c0e;color:#f5f5f7;font-family:-apple-system,BlinkMacSystemFont,"SF Pro Display",sans-serif;display:flex;align-items:center;justify-content:center;padding:24px}}
.card{{width:100%;max-width:420px;background:rgba(255,255,255,0.06);border:1px solid rgba(255,255,255,0.12);border-radius:26px;padding:28px;backdrop-filter:blur(24px);box-shadow:0 24px 60px rgba(0,0,0,0.6)}}
h1{{margin:0 0 6px;font-size:20px;font-weight:600}}
.meta{{color:rgba(255,255,255,0.6);font-size:14px;margin-bottom:22px;word-break:break-all}}
.btn{{display:block;text-align:center;background:#fff;color:#0c0c0e;text-decoration:none;font-weight:600;padding:14px 18px;border-radius:16px;font-size:15px}}
.sep{{height:1px;background:rgba(255,255,255,0.1);margin:24px 0}}
.upbtn{{display:block;width:100%;background:rgba(255,255,255,0.12);color:#fff;border:1px solid rgba(255,255,255,0.16);border-radius:16px;padding:14px;font-size:15px;font-weight:500;cursor:pointer}}
#st{{margin-top:12px;font-size:13px;color:rgba(167,243,208,0.9);min-height:18px}}
</style></head><body><div class="card">
<h1>{escaped_name}</h1>
<div class="meta">{size_str} · Nens LAN Drop</div>
<a class="btn" href="/file/{token}" download>Download to Phone</a>
<div class="sep"></div>
<h1 style="font-size:17px">Send File to PC Shelf</h1>
<div class="meta">Upload photos, PDFs, or videos directly into Nens</div>
<input id="fi" type="file" multiple style="display:none">
<button class="upbtn" onclick="document.getElementById('fi').click()">Choose Files from Phone</button>
<div id="st"></div>
</div><script>
pub(in crate::widgets::phone_drop) const fi=document.getElementById('fi'),st=document.getElementById('st');
fi.onchange=async()=>{{
  for(const f of fi.files){{
    st.textContent='Sending '+f.name+'...';
    const r=await fetch('/raw/{token}?name='+encodeURIComponent(f.name),{{method:'POST',body:f}});
    st.textContent=r.ok?('Sent '+f.name+' to Shelf ✓'):'Upload failed';
  }}
}};
</script></body></html>"#
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(resp.as_bytes());
    } else if method == "GET" && path_only == format!("/file/{token}") {
        if let (Ok(mut f), Ok(meta)) = (File::open(file_path), fs::metadata(file_path)) {
            let safe_fn = file_name.replace(['"', '\\', '\r', '\n'], "_");
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{safe_fn}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                meta.len()
            );
            if stream.write_all(hdr.as_bytes()).is_ok() {
                let mut buf = [0u8; 65_536];
                while let Ok(n) = f.read(&mut buf) {
                    if n == 0 || stream.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
            logger::event(&format!("[phone-drop] served '{}' to phone over LAN", file_name));
        } else {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    } else if method == "POST" && path_only == format!("/raw/{token}") && content_len <= 256 * 1024 * 1024 {
        let raw_name = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .unwrap_or("phone_upload.bin");
        let clean_name = sanitize_upload_name(&percent_decode(raw_name));
        let dst_path = unique_receive_path(&drops_dir(), &clean_name);
        if let Ok(mut out) = File::create(&dst_path) {
            let mut rem = content_len;
            let mut buf = [0u8; 32_768];
            let mut ok = true;
            while rem > 0 {
                let to_read = rem.min(buf.len());
                match stream.read(&mut buf[..to_read]) {
                    Ok(0) => {
                        ok = false;
                        break;
                    }
                    Ok(n) => {
                        if out.write_all(&buf[..n]).is_err() {
                            ok = false;
                            break;
                        }
                        rem -= n;
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let _ = out.flush();
                if let Ok(mut g) = mailbox.lock() {
                    g.push(ReceivedPhoneFile {
                        path: dst_path.clone(),
                        file_name: clean_name,
                        phone_name: "Phone".into(),
                        size_bytes: content_len as u64,
                        via_route: "Local Wi-Fi".into(),
                    });
                }
                post_window_msg(hwnd_raw, WM_APP_PHONE_DROP_FILE);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
                return;
            }
        }
        let _ = stream.write_all(b"HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    } else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
}

