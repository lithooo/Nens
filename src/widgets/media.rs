//! Native Windows SMTC (`GlobalSystemMediaTransportControlsSessionManager`) Now Playing widget.
//! Runs event-driven on a dedicated WinRT worker thread and posts updates only when state changes.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, SessionsChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Storage::Streams::{Buffer, InputStreamOptions};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_core::BOOL;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_LEFT, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MENU,
    VK_N, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, PostMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

pub const WM_APP_MEDIA_CHANGED: u32 = 0x8000 + 24;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MediaSessionItem {
    pub session_id: String,
    pub app_label: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MediaSnapshot {
    pub has_session: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_id: String,
    pub thumbnail_bytes: Vec<u8>,
    pub artwork_revision: u64,
    pub start_ms: i64,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub playback_rate: f64,
    pub last_updated_filetime: i64,
    pub is_video: bool,
    pub can_change_rate: bool,
    pub smtc_unavailable: bool,
    pub sessions: Vec<MediaSessionItem>,
}

impl MediaSnapshot {
    /// Computes extrapolated live track playback position in milliseconds using Win32 FILETIME.
    pub fn live_position_ms(&self) -> i64 {
        if !self.has_session || self.duration_ms <= 0 {
            return 0;
        }
        let mut pos = self.position_ms;
        if self.is_playing && self.last_updated_filetime > 0 {
            let now_ft = unsafe { GetSystemTimeAsFileTime() };
            let now_i64 = ((now_ft.dwHighDateTime as i64) << 32) | (now_ft.dwLowDateTime as u64 as i64);
            let elapsed_ms = ((now_i64 - self.last_updated_filetime).max(0)) / 10_000;
            let rate = if self.playback_rate > 0.1 && self.playback_rate <= 4.0 {
                self.playback_rate
            } else {
                1.0
            };
            pos += (elapsed_ms as f64 * rate).round() as i64;
        }
        pos.clamp(0, self.duration_ms)
    }
}

#[derive(Debug, Clone)]
pub enum MediaCommand {
    TogglePlayPause,
    Pause,
    Next,
    Previous,
    SeekMs(i64),
    SeekDeltaMs(i64),
    SetPlaybackRate(f64),
    SelectSession(String),
    SessionControl {
        session_id: String,
        action: String,
        seek_ms: i64,
    },
}

pub struct MediaController {
    pub state: Arc<Mutex<MediaSnapshot>>,
    tx: Sender<MediaCommand>,
}

impl MediaController {
    pub fn start(hwnd: HWND) -> Self {
        let state = Arc::new(Mutex::new(MediaSnapshot::default()));
        let state_bg = state.clone();
        let (tx, rx) = mpsc::channel::<MediaCommand>();
        let hwnd_raw = hwnd.0 as usize;

        std::thread::spawn(move || unsafe {
            let init = RoInitialize(RO_INIT_MULTITHREADED).is_ok();
            run_smtc_loop(hwnd_raw, state_bg, rx);
            if init {
                RoUninitialize();
            }
        });

        Self { state, tx }
    }

    pub fn send(&self, cmd: MediaCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

struct AttachedSession {
    id: String,
    session: GlobalSystemMediaTransportControlsSession,
    playback_token: i64,
    props_token: i64,
    timeline_token: i64,
}

impl Drop for AttachedSession {
    fn drop(&mut self) {
        if self.playback_token != 0 {
            let _ = self.session.RemovePlaybackInfoChanged(self.playback_token);
        }
        if self.props_token != 0 {
            let _ = self.session.RemoveMediaPropertiesChanged(self.props_token);
        }
        if self.timeline_token != 0 {
            let _ = self.session.RemoveTimelinePropertiesChanged(self.timeline_token);
        }
    }
}

fn run_smtc_loop(
    hwnd_raw: usize,
    shared: Arc<Mutex<MediaSnapshot>>,
    rx: mpsc::Receiver<MediaCommand>,
) {
    let op = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
        Ok(v) => v,
        Err(e) => {
            crate::logger::error(&format!("[media] SMTC RequestAsync failed: {e}"));
            if let Ok(mut g) = shared.lock() {
                *g = MediaSnapshot {
                    smtc_unavailable: true,
                    ..Default::default()
                };
            }
            notify_hwnd(hwnd_raw);
            return;
        }
    };
    let manager = match op.join() {
        Ok(v) => v,
        Err(e) => {
            crate::logger::error(&format!("[media] SMTC RequestAsync join failed: {e}"));
            if let Ok(mut g) = shared.lock() {
                *g = MediaSnapshot {
                    smtc_unavailable: true,
                    ..Default::default()
                };
            }
            notify_hwnd(hwnd_raw);
            return;
        }
    };
    crate::logger::info("[media] SMTC session manager initialized");

    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    {
        let w = wake_tx.clone();
        let _ = manager.CurrentSessionChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSessionManager,
            CurrentSessionChangedEventArgs,
        >::new(move |_, _| {
            let _ = w.send(());
            Ok(())
        }));
    }
    {
        let w = wake_tx.clone();
        let _ = manager.SessionsChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSessionManager,
            SessionsChangedEventArgs,
        >::new(move |_, _| {
            let _ = w.send(());
            Ok(())
        }));
    }

    let mut attached_sessions: Vec<AttachedSession> = Vec::new();
    let mut preferred_session_id: Option<String> = None;
    let mut revision: u64 = 1;
    let mut last_art_key: String = String::new();
    let mut art_has_bytes: bool = false;
    let mut art_retries_left: u8 = 0;
    let mut last_poll = std::time::Instant::now();

    // Initial read
    read_session_into_shared(
        hwnd_raw,
        &manager,
        &shared,
        &mut attached_sessions,
        &mut preferred_session_id,
        &mut revision,
        &mut last_art_key,
        &mut art_has_bytes,
        &mut art_retries_left,
        &wake_tx,
    );

    loop {
        // Wait for either UI command or WinRT event wake-up with a lightweight 1s metadata diff fallback
        if let Ok(cmd) = rx.recv_timeout(std::time::Duration::from_millis(250)) {
            if let MediaCommand::SelectSession(ref sid) = cmd {
                preferred_session_id = Some(sid.clone());
            } else {
                dispatch_media_command(&manager, cmd, preferred_session_id.as_deref());
                std::thread::sleep(std::time::Duration::from_millis(90));
            }
            read_session_into_shared(
                hwnd_raw,
                &manager,
                &shared,
                &mut attached_sessions,
                &mut preferred_session_id,
                &mut revision,
                &mut last_art_key,
                &mut art_has_bytes,
                &mut art_retries_left,
                &wake_tx,
            );
            last_poll = std::time::Instant::now();
            continue;
        }

        let mut woke = false;
        while wake_rx.try_recv().is_ok() {
            woke = true;
        }
        if woke || last_poll.elapsed() >= std::time::Duration::from_secs(1) {
            last_poll = std::time::Instant::now();
            read_session_into_shared(
                hwnd_raw,
                &manager,
                &shared,
                &mut attached_sessions,
                &mut preferred_session_id,
                &mut revision,
                &mut last_art_key,
                &mut art_has_bytes,
                &mut art_retries_left,
                &wake_tx,
            );
        }
    }
}

fn format_session_app_label(app_id: &str) -> String {
    let raw = app_id.trim();
    if raw.is_empty() {
        return "Player".into();
    }
    let tail = raw.rsplit(['\\', '/', '!']).next().unwrap_or(raw);
    let stem = tail
        .strip_suffix(".exe")
        .or_else(|| tail.strip_suffix(".EXE"))
        .unwrap_or(tail)
        .split('_')
        .next()
        .unwrap_or(tail)
        .trim();
    let low = stem.to_ascii_lowercase();
    if low.contains("spotify") {
        "Spotify".into()
    } else if low.contains("msedge") {
        "Edge".into()
    } else if low.contains("chrome") {
        "Chrome".into()
    } else if low.contains("firefox") {
        "Firefox".into()
    } else if low.contains("brave") {
        "Brave".into()
    } else if low.contains("vlc") {
        "VLC".into()
    } else if low.contains("zune") || low.contains("mediaplayer") {
        "Media Player".into()
    } else if low.contains("applemusic") {
        "Apple Music".into()
    } else if low.contains("telegram") {
        "Telegram".into()
    } else if low.contains("discord") {
        "Discord".into()
    } else if stem.is_empty() {
        "Player".into()
    } else {
        let mut chars = stem.chars();
        match chars.next() {
            Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
            None => "Player".into(),
        }
    }
}

fn find_session_by_id(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    session_id: &str,
    preferred_id: Option<&str>,
) -> Option<GlobalSystemMediaTransportControlsSession> {
    let target = session_id.trim();
    if target.is_empty() {
        return select_best_session(manager, preferred_id);
    }
    if let Ok(list) = manager.GetSessions() {
        if let Ok(count) = list.Size() {
            for i in 0..count {
                if let Ok(s) = list.GetAt(i) {
                    let aid = s
                        .SourceAppUserModelId()
                        .map(|x| x.to_string_lossy())
                        .unwrap_or_default();
                    if aid.eq_ignore_ascii_case(target) {
                        return Some(s);
                    }
                }
            }
        }
    }
    select_best_session(manager, preferred_id)
}

fn dispatch_media_command(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    cmd: MediaCommand,
    preferred_id: Option<&str>,
) {
    let (target_sid, action, seek_ms) = match cmd {
        MediaCommand::TogglePlayPause => (String::new(), "play_pause".to_string(), 0),
        MediaCommand::Pause => (String::new(), "pause".to_string(), 0),
        MediaCommand::Next => (String::new(), "next".to_string(), 0),
        MediaCommand::Previous => (String::new(), "prev".to_string(), 0),
        MediaCommand::SeekMs(ms) => (String::new(), "seek".to_string(), ms),
        MediaCommand::SeekDeltaMs(delta_ms) => (String::new(), "seek_delta".to_string(), delta_ms),
        MediaCommand::SetPlaybackRate(rate) => (
            String::new(),
            "set_rate".to_string(),
            (rate * 1000.0).round() as i64,
        ),
        MediaCommand::SelectSession(_) => return,
        MediaCommand::SessionControl {
            session_id,
            action,
            seek_ms,
        } => (session_id, action.to_ascii_lowercase(), seek_ms),
    };

    if let Some(sess) = find_session_by_id(manager, &target_sid, preferred_id) {
        let app_id = sess
            .SourceAppUserModelId()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let is_browser = is_browser_app_id(&app_id);
        match action.as_str() {
            "play" => {
                let ok = sess
                    .TryPlayAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .unwrap_or(false);
                if !ok {
                    let _ = sess.TryTogglePlayPauseAsync().ok().and_then(|op| op.join().ok());
                }
            }
            "pause" => {
                let ok = sess
                    .TryPauseAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .unwrap_or(false);
                if !ok {
                    let _ = sess.TryTogglePlayPauseAsync().ok().and_then(|op| op.join().ok());
                }
            }
            "play_pause" => {
                let ok = sess
                    .TryTogglePlayPauseAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .unwrap_or(false);
                if !ok {
                    send_media_vk_tap(VK_MEDIA_PLAY_PAUSE);
                }
            }
            "next" => {
                let smtc_ok = sess
                    .TrySkipNextAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .unwrap_or(false);
                if !smtc_ok || (is_browser && target_sid.is_empty()) {
                    if is_youtube_foreground() && !smtc_ok {
                        send_key_chord(VK_SHIFT, VK_N);
                    } else if !smtc_ok {
                        send_media_vk_tap(VK_MEDIA_NEXT_TRACK);
                    }
                }
            }
            "prev" => {
                let smtc_ok = sess
                    .TrySkipPreviousAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .unwrap_or(false);
                if !smtc_ok || (is_browser && target_sid.is_empty()) {
                    if is_youtube_foreground() && !smtc_ok {
                        send_key_chord(VK_MENU, VK_LEFT);
                    } else if !smtc_ok {
                        send_media_vk_tap(VK_MEDIA_PREV_TRACK);
                    }
                }
            }
            "seek" => {
                let start_100ns = sess
                    .GetTimelineProperties()
                    .and_then(|tl| tl.StartTime())
                    .map(|t| t.Duration)
                    .unwrap_or(0);
                let pos_100ns = start_100ns + seek_ms.max(0) * 10_000;
                let _ = sess.TryChangePlaybackPositionAsync(pos_100ns);
            }
            "seek_delta" => {
                if let Ok(tl) = sess.GetTimelineProperties() {
                    let st = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
                    let en = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
                    let cur = tl.Position().map(|t| t.Duration).unwrap_or(st);
                    let next = (cur + seek_ms * 10_000).clamp(st, en.max(st));
                    let _ = sess.TryChangePlaybackPositionAsync(next);
                }
            }
            "set_rate" => {
                let rate = (seek_ms as f64 / 1000.0).clamp(0.5, 4.0);
                let _ = sess
                    .TryChangePlaybackRateAsync(rate)
                    .ok()
                    .and_then(|op| op.join().ok());
            }
            _ => {}
        }
    } else {
        match action.as_str() {
            "play" | "pause" | "play_pause" => send_media_vk_tap(VK_MEDIA_PLAY_PAUSE),
            "next" => send_media_vk_tap(VK_MEDIA_NEXT_TRACK),
            "prev" => send_media_vk_tap(VK_MEDIA_PREV_TRACK),
            _ => {}
        }
    }
}

fn attach_session_handlers(
    id: String,
    sess: GlobalSystemMediaTransportControlsSession,
    wake_tx: &Sender<()>,
) -> AttachedSession {
    let w1 = wake_tx.clone();
    let playback_token = sess
        .PlaybackInfoChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            PlaybackInfoChangedEventArgs,
        >::new(move |_, _| {
            let _ = w1.send(());
            Ok(())
        }))
        .unwrap_or(0);

    let w2 = wake_tx.clone();
    let props_token = sess
        .MediaPropertiesChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            MediaPropertiesChangedEventArgs,
        >::new(move |_, _| {
            let _ = w2.send(());
            Ok(())
        }))
        .unwrap_or(0);

    let w3 = wake_tx.clone();
    let timeline_token = sess
        .TimelinePropertiesChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            TimelinePropertiesChangedEventArgs,
        >::new(move |_, _| {
            let _ = w3.send(());
            Ok(())
        }))
        .unwrap_or(0);

    AttachedSession {
        id,
        session: sess,
        playback_token,
        props_token,
        timeline_token,
    }
}

fn select_best_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    preferred_id: Option<&str>,
) -> Option<GlobalSystemMediaTransportControlsSession> {
    if let Some(pref) = preferred_id.filter(|p| !p.trim().is_empty()) {
        if let Ok(list) = manager.GetSessions() {
            if let Ok(count) = list.Size() {
                for i in 0..count {
                    if let Ok(s) = list.GetAt(i) {
                        let aid = s
                            .SourceAppUserModelId()
                            .map(|x| x.to_string_lossy())
                            .unwrap_or_default();
                        if aid.eq_ignore_ascii_case(pref) {
                            return Some(s);
                        }
                    }
                }
            }
        }
    }

    let cur = manager.GetCurrentSession().ok();
    let is_playing = |s: &GlobalSystemMediaTransportControlsSession| -> bool {
        s.GetPlaybackInfo()
            .ok()
            .and_then(|p| p.PlaybackStatus().ok())
            .is_some_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
    };
    if let Some(ref c) = cur {
        if is_playing(c) {
            return Some(c.clone());
        }
    }
    if let Ok(list) = manager.GetSessions() {
        let mut fallback = cur.clone();
        if let Ok(count) = list.Size() {
            for i in 0..count {
                if let Ok(s) = list.GetAt(i) {
                    if is_playing(&s) {
                        return Some(s);
                    }
                    if fallback.is_none() {
                        fallback = Some(s);
                    }
                }
            }
        }
        return fallback;
    }
    cur
}

#[allow(clippy::too_many_arguments)]
fn read_session_into_shared(
    hwnd_raw: usize,
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    shared: &Arc<Mutex<MediaSnapshot>>,
    attached_sessions: &mut Vec<AttachedSession>,
    preferred_id: &mut Option<String>,
    revision: &mut u64,
    last_art_key: &mut String,
    art_has_bytes: &mut bool,
    art_retries_left: &mut u8,
    wake_tx: &Sender<()>,
) {
    let mut all_sessions: Vec<MediaSessionItem> = Vec::new();
    let mut seen_sessions: Vec<(String, GlobalSystemMediaTransportControlsSession)> = Vec::new();

    let Ok(list) = manager.GetSessions() else {
        let changed = shared
            .lock()
            .map(|mut g| {
                let was = g.has_session || !g.smtc_unavailable || !g.sessions.is_empty();
                *g = MediaSnapshot {
                    smtc_unavailable: true,
                    ..Default::default()
                };
                was
            })
            .unwrap_or(false);
        attached_sessions.clear();
        *preferred_id = None;
        last_art_key.clear();
        *art_has_bytes = false;
        *art_retries_left = 0;
        if changed {
            notify_hwnd(hwnd_raw);
        }
        return;
    };

    if let Ok(count) = list.Size() {
        for i in 0..count {
            if let Ok(s) = list.GetAt(i) {
                let sid = s
                    .SourceAppUserModelId()
                    .map(|x| x.to_string_lossy())
                    .unwrap_or_default();
                if !sid.is_empty() {
                    seen_sessions.push((sid.clone(), s.clone()));
                }
                let playing = s
                    .GetPlaybackInfo()
                    .ok()
                    .and_then(|p| p.PlaybackStatus().ok())
                    .is_some_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
                let (mut stitle, mut sartist, mut salbum) = (String::new(), String::new(), String::new());
                if let Ok(op) = s.TryGetMediaPropertiesAsync() {
                    if let Ok(p) = op.join() {
                        stitle = p.Title().map(|x| x.to_string_lossy()).unwrap_or_default();
                        sartist = p.Artist().map(|x| x.to_string_lossy()).unwrap_or_default();
                        salbum = p.AlbumTitle().map(|x| x.to_string_lossy()).unwrap_or_default();
                    }
                }
                if !sid.is_empty() || !stitle.trim().is_empty() {
                    all_sessions.push(MediaSessionItem {
                        is_active: false,
                        app_label: format_session_app_label(&sid),
                        session_id: sid,
                        title: stitle,
                        artist: sartist,
                        album: salbum,
                        is_playing: playing,
                    });
                }
            }
        }
    }

    // Drop stale attached sessions and attach strong WinRT COM handlers to any new session instances
    attached_sessions.retain(|a| {
        seen_sessions
            .iter()
            .any(|(sid, s)| sid.eq_ignore_ascii_case(&a.id) && *s == a.session)
    });
    for (sid, s) in &seen_sessions {
        let already = attached_sessions
            .iter()
            .any(|a| a.id.eq_ignore_ascii_case(sid) && a.session == *s);
        if !already {
            attached_sessions.push(attach_session_handlers(sid.clone(), s.clone(), wake_tx));
        }
    }

    // Clear preferred session override if that app session has closed
    if let Some(pref) = preferred_id.as_deref() {
        if !seen_sessions
            .iter()
            .any(|(sid, _)| sid.eq_ignore_ascii_case(pref))
        {
            *preferred_id = None;
        }
    }

    let best_sess = select_best_session(manager, preferred_id.as_deref());
    let best_app_id = best_sess
        .as_ref()
        .and_then(|s| s.SourceAppUserModelId().ok())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    for item in &mut all_sessions {
        item.is_active = !best_app_id.is_empty() && item.session_id.eq_ignore_ascii_case(&best_app_id);
    }

    let Some(sess) = best_sess else {
        let changed = shared
            .lock()
            .map(|mut g| {
                let was = g.has_session || g.smtc_unavailable || !g.sessions.is_empty();
                if was {
                    *g = MediaSnapshot::default();
                }
                was
            })
            .unwrap_or(false);
        attached_sessions.clear();
        *preferred_id = None;
        last_art_key.clear();
        *art_has_bytes = false;
        *art_retries_left = 0;
        if changed {
            notify_hwnd(hwnd_raw);
        }
        return;
    };

    let app_id = sess
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    if !app_id.is_empty()
        && !attached_sessions
            .iter()
            .any(|a| a.id.eq_ignore_ascii_case(&app_id) && a.session == sess)
    {
        attached_sessions.push(attach_session_handlers(app_id.clone(), sess.clone(), wake_tx));
    }

    let playback_info = sess.GetPlaybackInfo().ok();
    let is_playing = playback_info
        .as_ref()
        .and_then(|p| p.PlaybackStatus().ok())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);
    let playback_rate = playback_info
        .as_ref()
        .and_then(|p| p.PlaybackRate().ok())
        .and_then(|r| r.Value().ok())
        .unwrap_or(1.0);
    let can_change_rate = playback_info
        .as_ref()
        .and_then(|p| p.Controls().ok())
        .and_then(|c| c.IsPlaybackRateEnabled().ok())
        .unwrap_or(false);

    let (start_ms, duration_ms, position_ms, last_updated_filetime) =
        if let Ok(tl) = sess.GetTimelineProperties() {
            let st = tl.StartTime().map(|t| t.Duration / 10_000).unwrap_or(0);
            let en = tl.EndTime().map(|t| t.Duration / 10_000).unwrap_or(0);
            let po = tl.Position().map(|t| t.Duration / 10_000).unwrap_or(0);
            let upd = tl.LastUpdatedTime().map(|d| d.UniversalTime).unwrap_or(0);
            let dur = (en - st).max(0);
            let pos = (po - st).clamp(0, dur.max(0));
            (st, dur, pos, upd)
        } else {
            (0, 0, 0, 0)
        };
    let is_video = duration_ms > 0 && (is_browser_app_id(&app_id) || is_video_app_id(&app_id));

    let (mut title, mut artist, mut album) = (String::new(), String::new(), String::new());
    let mut thumb_bytes_opt: Option<Vec<u8>> = None;

    if let Ok(props_op) = sess.TryGetMediaPropertiesAsync() {
        if let Ok(props) = props_op.join() {
            title = props.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
            artist = props.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();
            album = props.AlbumTitle().map(|s| s.to_string_lossy()).unwrap_or_default();

            let art_key = format!("{app_id}|{title}|{artist}|{album}");
            if art_key != *last_art_key {
                *last_art_key = art_key;
                if let Ok(thumb_ref) = props.Thumbnail() {
                    thumb_bytes_opt = read_thumbnail_bytes(&thumb_ref);
                }
                if let Some(ref b) = thumb_bytes_opt {
                    *art_has_bytes = !b.is_empty();
                    *art_retries_left = if *art_has_bytes { 0 } else { 4 };
                } else {
                    thumb_bytes_opt = Some(Vec::new());
                    *art_has_bytes = false;
                    *art_retries_left = 4;
                }
            } else if !*art_has_bytes && *art_retries_left > 0 {
                *art_retries_left -= 1;
                if let Ok(thumb_ref) = props.Thumbnail() {
                    if let Some(bytes) = read_thumbnail_bytes(&thumb_ref) {
                        if !bytes.is_empty() {
                            thumb_bytes_opt = Some(bytes);
                            *art_has_bytes = true;
                            *art_retries_left = 0;
                        }
                    }
                }
            }
        }
    }

    let mut changed = false;
    if let Ok(mut g) = shared.lock() {
        if !g.has_session
            || g.is_playing != is_playing
            || g.title != title
            || g.artist != artist
            || g.album != album
            || g.app_id != app_id
            || g.duration_ms != duration_ms
            || g.position_ms != position_ms
            || g.last_updated_filetime != last_updated_filetime
            || (g.playback_rate - playback_rate).abs() > 0.01
            || g.is_video != is_video
            || g.can_change_rate != can_change_rate
            || g.sessions != all_sessions
            || thumb_bytes_opt.is_some()
        {
            g.has_session = true;
            g.smtc_unavailable = false;
            g.is_playing = is_playing;
            g.title = title;
            g.artist = artist;
            g.album = album;
            g.app_id = app_id;
            g.start_ms = start_ms;
            g.duration_ms = duration_ms;
            g.position_ms = position_ms;
            g.playback_rate = playback_rate;
            g.last_updated_filetime = last_updated_filetime;
            g.is_video = is_video;
            g.can_change_rate = can_change_rate;
            g.sessions = all_sessions;
            if let Some(bytes) = thumb_bytes_opt {
                g.thumbnail_bytes = bytes;
                *revision += 1;
                g.artwork_revision = *revision;
            }
            changed = true;
        }
    }

    if changed {
        notify_hwnd(hwnd_raw);
    }
}

fn read_thumbnail_bytes(
    thumb_ref: &windows::Storage::Streams::IRandomAccessStreamReference,
) -> Option<Vec<u8>> {
    let stream = thumb_ref.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?.min(4 * 1024 * 1024) as u32;
    if size == 0 {
        return None;
    }
    let buf = Buffer::Create(size).ok()?;
    let read_op = stream
        .ReadAsync(&buf, size, InputStreamOptions::None)
        .ok()?;
    let out_buf = read_op.join().ok()?;
    let len = out_buf.Length().ok()? as usize;
    if len == 0 {
        return None;
    }
    let reader = windows::Storage::Streams::DataReader::FromBuffer(&out_buf).ok()?;
    let mut vec = vec![0u8; len];
    reader.ReadBytes(&mut vec).ok()?;
    Some(vec)
}

fn notify_hwnd(hwnd_raw: usize) {
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd_raw as _)),
            WM_APP_MEDIA_CHANGED,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

fn is_browser_app_id(app_id: &str) -> bool {
    let low = app_id.to_ascii_lowercase();
    low.contains("chrome")
        || low.contains("msedge")
        || low.contains("firefox")
        || low.contains("brave")
        || low.contains("opera")
        || low.contains("vivaldi")
        || low.contains("arc")
}

fn is_video_app_id(app_id: &str) -> bool {
    let low = app_id.to_ascii_lowercase();
    low.contains("vlc")
        || low.contains("mpv")
        || low.contains("potplayer")
        || low.contains("mpc")
        || low.contains("mediaplayer")
        || low.contains("video")
        || low.contains("films")
        || low.contains("netflix")
        || low.contains("plex")
        || low.contains("kodi")
        || low.contains("twitch")
}

fn is_youtube_foreground() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return false;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(fg, &mut buf);
        if len <= 0 {
            return false;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
        title.contains("youtube")
    }
}

fn send_media_vk_tap(vk: VIRTUAL_KEY) {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYBD_EVENT_FLAGS(0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn send_key_chord(mod_vk: VIRTUAL_KEY, key_vk: VIRTUAL_KEY) {
    let make = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        make(mod_vk, false),
        make(key_vk, false),
        make(key_vk, true),
        make(mod_vk, true),
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn focus_media_source_app(app_id: &str) -> bool {
    let raw = app_id.trim();
    if raw.is_empty() {
        return false;
    }
    let clean = raw
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(raw)
        .split('!')
        .next()
        .unwrap_or(raw)
        .to_ascii_lowercase();
    let stem = clean
        .strip_suffix(".exe")
        .unwrap_or(&clean)
        .split('_')
        .next()
        .unwrap_or(&clean)
        .to_string();
    let needle = if stem.contains("applemusic") {
        "apple music".to_string()
    } else if stem.contains("zunemusic") {
        "media player".to_string()
    } else {
        stem.clone()
    };

    struct SearchState {
        needle: String,
        stem: String,
        found: Option<HWND>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let st = &mut *(lparam.0 as *mut SearchState);
        if st.found.is_some() {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, &mut title_buf);
        if tlen <= 0 {
            return BOOL(1);
        }
        let title_low = String::from_utf16_lossy(&title_buf[..tlen as usize]).to_ascii_lowercase();

        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }
        if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut path_buf = [0u16; 512];
            let mut plen = path_buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(path_buf.as_mut_ptr()),
                &mut plen,
            )
            .is_ok();
            let _ = windows::Win32::Foundation::CloseHandle(proc_h);
            if ok && plen > 0 {
                let exe_full = String::from_utf16_lossy(&path_buf[..plen as usize]);
                let exe_stem = exe_full
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or("")
                    .strip_suffix(".exe")
                    .or_else(|| exe_full.rsplit(['\\', '/']).next())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if (!st.stem.is_empty() && (exe_stem == st.stem || st.stem.contains(&exe_stem)))
                    || (exe_stem == "applicationframehost" && title_low.contains(&st.needle))
                {
                    st.found = Some(hwnd);
                    return BOOL(0);
                }
            }
        }
        BOOL(1)
    }

    let mut state = SearchState {
        needle,
        stem,
        found: None,
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM(&mut state as *mut SearchState as isize),
        );
        if let Some(target) = state.found {
            if IsIconic(target).as_bool() {
                let _ = ShowWindow(target, SW_RESTORE);
            }
            let _ = SetForegroundWindow(target);
            return true;
        }
    }
    false
}
