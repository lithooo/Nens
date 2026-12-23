//! Local Calendar Storage, Pure-Rust RFC 5545 `.ics` Parser & Background Sync.
//!
//! - Native local events persisted to `calendar.json` (`%APPDATA%\MyNotch\calendar.json`
//!   or `%TEMP%\MyNotch_UnitTests\calendar.json` under `#[cfg(test)]`).
//! - External `.ics` subscription sync (Google, Samsung, Outlook, iCloud, Proton,
//!   Nextcloud, or local `.ics` files) via WinHTTP off-thread.
//! - Zero external date/time dependencies; pure civil calendar + UTC/TZID math.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::{
    calendar_cache_file_path, calendar_file_path, AppConfig, CalendarSubscription, PageId,
};

pub const WM_APP_CALENDAR_SYNC_DONE: u32 = 0x8000 + 87;
pub const CALENDAR_SYNC_HORIZON_DAYS: u32 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CalendarColorTag {
    #[default]
    Blue,
    Emerald,
    Amber,
    Rose,
    Purple,
}

impl CalendarColorTag {
    pub const ALL: [CalendarColorTag; 5] = [
        CalendarColorTag::Blue,
        CalendarColorTag::Emerald,
        CalendarColorTag::Amber,
        CalendarColorTag::Rose,
        CalendarColorTag::Purple,
    ];

    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            CalendarColorTag::Blue => (76, 154, 255),
            CalendarColorTag::Emerald => (64, 212, 138),
            CalendarColorTag::Amber => (255, 184, 64),
            CalendarColorTag::Rose => (255, 96, 132),
            CalendarColorTag::Purple => (168, 128, 255),
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            CalendarColorTag::Blue => "Blue",
            CalendarColorTag::Emerald => "Green",
            CalendarColorTag::Amber => "Amber",
            CalendarColorTag::Rose => "Rose",
            CalendarColorTag::Purple => "Purple",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&c| c == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn from_source_index(idx: usize) -> Self {
        Self::ALL[idx % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CalendarEventSource {
    Local,
    Subscribed(String),
}

impl Default for CalendarEventSource {
    fn default() -> Self {
        CalendarEventSource::Local
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CalendarRecurrence {
    #[default]
    None,
    Daily,
    Weekly,
    Monthly,
}

impl CalendarRecurrence {
    #[allow(dead_code)]
    pub const ALL: [Self; 4] = [Self::None, Self::Daily, Self::Weekly, Self::Monthly];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "No Repeat",
            Self::Daily => "Daily",
            Self::Weekly => "Weekly",
            Self::Monthly => "Monthly",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::None => "Once",
            Self::Daily => "Daily",
            Self::Weekly => "Weekly",
            Self::Monthly => "Monthly",
        }
    }

    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::None => Self::Daily,
            Self::Daily => Self::Weekly,
            Self::Weekly => Self::Monthly,
            Self::Monthly => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CalendarCategory {
    #[default]
    Personal,
    Work,
    Study,
    Other,
}

impl CalendarCategory {
    pub const ALL: [Self; 4] = [Self::Personal, Self::Work, Self::Study, Self::Other];

    pub fn label(self) -> &'static str {
        match self {
            Self::Personal => "Personal",
            Self::Work => "Work",
            Self::Study => "Study",
            Self::Other => "Other",
        }
    }

    /// Subtle OLED dot accents (Cyan, Amber, Emerald, Violet).
    pub fn dot_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Personal => (56, 189, 248), // Cyan
            Self::Work => (251, 191, 36),     // Amber
            Self::Study => (52, 211, 153),    // Emerald
            Self::Other => (167, 139, 250),   // Violet
        }
    }

    pub fn to_color_tag(self) -> CalendarColorTag {
        match self {
            Self::Personal => CalendarColorTag::Blue,
            Self::Work => CalendarColorTag::Amber,
            Self::Study => CalendarColorTag::Emerald,
            Self::Other => CalendarColorTag::Purple,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub uid: String,
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_ymd")]
    pub date_ymd: (i32, u8, u8),
    /// Minutes since local midnight (`0..1440`), or `None` for all-day events.
    #[serde(default)]
    pub start_min: Option<u16>,
    /// Minutes since local midnight (`0..1440`), or `None` if unspecified.
    #[serde(default)]
    pub end_min: Option<u16>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub color: CalendarColorTag,
    #[serde(default)]
    pub reminder_mins: Option<u32>,
    #[serde(default)]
    pub source: CalendarEventSource,
    #[serde(default)]
    pub recurrence: CalendarRecurrence,
    #[serde(default)]
    pub category: CalendarCategory,
}

fn default_ymd() -> (i32, u8, u8) {
    (2026, 1, 1)
}

impl CalendarEvent {
    pub fn is_local(&self) -> bool {
        matches!(self.source, CalendarEventSource::Local)
    }

    pub fn source_label(&self) -> &str {
        match &self.source {
            CalendarEventSource::Local => "Local",
            CalendarEventSource::Subscribed(name) => name.as_str(),
        }
    }

    #[must_use]
    pub fn display_rgb(&self) -> (u8, u8, u8) {
        if self.is_local() {
            self.category.dot_rgb()
        } else {
            self.color.rgb()
        }
    }
}

/// Returns `true` if `ev` occurs on `target_ymd`, expanding `Daily`, `Weekly`, and `Monthly` recurrences.
#[must_use]
pub fn event_occurs_on_ymd(ev: &CalendarEvent, target_ymd: (i32, u8, u8)) -> bool {
    match ev.recurrence {
        CalendarRecurrence::None => ev.date_ymd == target_ymd,
        CalendarRecurrence::Daily => {
            ymd_to_days(target_ymd.0, target_ymd.1, target_ymd.2)
                >= ymd_to_days(ev.date_ymd.0, ev.date_ymd.1, ev.date_ymd.2)
        }
        CalendarRecurrence::Weekly => {
            let diff = ymd_to_days(target_ymd.0, target_ymd.1, target_ymd.2)
                - ymd_to_days(ev.date_ymd.0, ev.date_ymd.1, ev.date_ymd.2);
            diff >= 0 && diff % 7 == 0
        }
        CalendarRecurrence::Monthly => {
            if target_ymd < ev.date_ymd {
                return false;
            }
            let dim = days_in_month(target_ymd.0, target_ymd.1);
            target_ymd.2 == ev.date_ymd.2.min(dim)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CalendarStore {
    #[serde(default)]
    pub events: Vec<CalendarEvent>,
}

impl CalendarStore {
    pub fn load() -> Self {
        Self::load_from(&calendar_file_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = self.save_to(&calendar_file_path());
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Calendar dir failed: {e}"))?;
        }
        let json =
            serde_json::to_string_pretty(self).map_err(|e| format!("Calendar serialize: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("Calendar write failed: {e}"))
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub fn add_local_event(
        &mut self,
        title: String,
        date_ymd: (i32, u8, u8),
        start_min: Option<u16>,
        end_min: Option<u16>,
        notes: String,
        color: CalendarColorTag,
        reminder_mins: Option<u32>,
    ) -> CalendarEvent {
        self.add_local_event_with_meta(
            title,
            date_ymd,
            start_min,
            end_min,
            notes,
            color,
            reminder_mins,
            CalendarRecurrence::None,
            CalendarCategory::Personal,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_local_event_with_meta(
        &mut self,
        title: String,
        date_ymd: (i32, u8, u8),
        start_min: Option<u16>,
        end_min: Option<u16>,
        notes: String,
        color: CalendarColorTag,
        reminder_mins: Option<u32>,
        recurrence: CalendarRecurrence,
        category: CalendarCategory,
    ) -> CalendarEvent {
        let id = next_event_id();
        let ev = CalendarEvent {
            id: id.clone(),
            uid: format!("{id}@mynotch.local"),
            title: title.trim().to_string(),
            date_ymd,
            start_min,
            end_min: normalize_end_min(start_min, end_min),
            notes: notes.trim().to_string(),
            location: String::new(),
            color,
            reminder_mins,
            source: CalendarEventSource::Local,
            recurrence,
            category,
        };
        self.events.push(ev.clone());
        ev
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub fn update_local_event(
        &mut self,
        id: &str,
        title: String,
        date_ymd: (i32, u8, u8),
        start_min: Option<u16>,
        end_min: Option<u16>,
        notes: String,
        color: CalendarColorTag,
        reminder_mins: Option<u32>,
    ) -> bool {
        self.update_local_event_with_meta(
            id,
            title,
            date_ymd,
            start_min,
            end_min,
            notes,
            color,
            reminder_mins,
            CalendarRecurrence::None,
            CalendarCategory::Personal,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_local_event_with_meta(
        &mut self,
        id: &str,
        title: String,
        date_ymd: (i32, u8, u8),
        start_min: Option<u16>,
        end_min: Option<u16>,
        notes: String,
        color: CalendarColorTag,
        reminder_mins: Option<u32>,
        recurrence: CalendarRecurrence,
        category: CalendarCategory,
    ) -> bool {
        if let Some(ev) = self.events.iter_mut().find(|e| e.id == id && e.is_local()) {
            ev.title = title.trim().to_string();
            ev.date_ymd = date_ymd;
            ev.start_min = start_min;
            ev.end_min = normalize_end_min(start_min, end_min);
            ev.notes = notes.trim().to_string();
            ev.color = color;
            ev.reminder_mins = reminder_mins;
            ev.recurrence = recurrence;
            ev.category = category;
            true
        } else {
            false
        }
    }

    pub fn delete_local_event(&mut self, id: &str) -> bool {
        let before = self.events.len();
        self.events.retain(|e| !(e.id == id && e.is_local()));
        self.events.len() != before
    }
}

fn normalize_end_min(start_min: Option<u16>, end_min: Option<u16>) -> Option<u16> {
    let s = start_min?;
    let e = end_min?;
    if e <= s {
        Some((s + 30).min(1439))
    } else {
        Some(e.min(1439))
    }
}

fn next_event_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("loc_{now:x}_{seq}")
}

pub fn load_synced_cache() -> (Vec<CalendarEvent>, u64) {
    let path = calendar_cache_file_path();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return (Vec::new(), 0);
    };
    #[derive(Deserialize, Default)]
    struct CachePayload {
        #[serde(default)]
        events: Vec<CalendarEvent>,
        #[serde(default)]
        synced_at_epoch_secs: u64,
    }
    let parsed: CachePayload = serde_json::from_str(&raw).unwrap_or_default();
    (parsed.events, parsed.synced_at_epoch_secs)
}

pub fn save_synced_cache(events: &[CalendarEvent], synced_at_epoch_secs: u64) {
    #[derive(Serialize)]
    struct CachePayload<'a> {
        events: &'a [CalendarEvent],
        synced_at_epoch_secs: u64,
    }
    let path = calendar_cache_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(&CachePayload {
        events,
        synced_at_epoch_secs,
    }) {
        let _ = std::fs::write(path, json);
    }
}

pub fn is_calendar_feature_active(cfg: &AppConfig) -> bool {
    let tab_enabled = cfg
        .pages
        .iter()
        .any(|p| p.id == PageId::Calendar && p.enabled);
    tab_enabled || cfg.calendar_live_pill_enabled
}

pub fn merge_events_for_day(
    local_events: &[CalendarEvent],
    synced_events: &[CalendarEvent],
    ymd: (i32, u8, u8),
) -> Vec<CalendarEvent> {
    let mut out: Vec<CalendarEvent> = local_events
        .iter()
        .chain(synced_events.iter())
        .filter(|e| event_occurs_on_ymd(e, ymd))
        .cloned()
        .map(|mut ev| {
            ev.date_ymd = ymd;
            ev
        })
        .collect();
    out.sort_by(|a, b| {
        let ka = (a.start_min.unwrap_or(0), a.start_min.is_some());
        let kb = (b.start_min.unwrap_or(0), b.start_min.is_some());
        ka.cmp(&kb).then_with(|| a.title.cmp(&b.title))
    });
    out
}

#[allow(dead_code)]
pub fn day_event_colors(
    local_events: &[CalendarEvent],
    synced_events: &[CalendarEvent],
    ymd: (i32, u8, u8),
) -> Vec<CalendarColorTag> {
    let mut colors = Vec::new();
    for ev in local_events.iter().chain(synced_events.iter()) {
        if event_occurs_on_ymd(ev, ymd) && !colors.contains(&ev.color) {
            colors.push(ev.color);
            if colors.len() >= 3 {
                break;
            }
        }
    }
    colors
}

pub fn day_event_dot_rgbs(
    local_events: &[CalendarEvent],
    synced_events: &[CalendarEvent],
    ymd: (i32, u8, u8),
) -> Vec<(u8, u8, u8)> {
    let mut dots = Vec::new();
    for ev in local_events.iter().chain(synced_events.iter()) {
        if event_occurs_on_ymd(ev, ymd) {
            let rgb = ev.display_rgb();
            if !dots.contains(&rgb) {
                dots.push(rgb);
                if dots.len() >= 3 {
                    break;
                }
            }
        }
    }
    dots
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpcomingCalendarEvent {
    pub event: CalendarEvent,
    pub is_in_progress: bool,
    pub mins_until_start: i32,
    pub mins_remaining: i32,
}

impl UpcomingCalendarEvent {
    pub fn badge_text(&self) -> String {
        if self.is_in_progress {
            if self.mins_remaining > 0 {
                format!("Now · {}m left", self.mins_remaining)
            } else {
                "Now".to_string()
            }
        } else if self.mins_until_start <= 0 {
            "Starting".to_string()
        } else {
            format!("in {}m", self.mins_until_start)
        }
    }
}

/// Finds the highest-priority currently running or upcoming event within `lead_mins`.
/// In-progress events take priority over upcoming ones; ties break by soonest start time.
pub fn find_active_or_upcoming_event(
    local_events: &[CalendarEvent],
    synced_events: &[CalendarEvent],
    now_ymd: (i32, u8, u8),
    now_min: u16,
    lead_mins: u32,
) -> Option<UpcomingCalendarEvent> {
    let now_m = now_min as i32;
    let lead = lead_mins.clamp(5, 240) as i32;

    let mut best_in_progress: Option<(i32, UpcomingCalendarEvent)> = None;
    let mut best_upcoming: Option<(i32, UpcomingCalendarEvent)> = None;

    for ev in local_events.iter().chain(synced_events.iter()) {
        if !event_occurs_on_ymd(ev, now_ymd) {
            continue;
        }
        let mut occ_ev = ev.clone();
        occ_ev.date_ymd = now_ymd;
        let Some(start) = occ_ev.start_min else {
            continue;
        };
        let start_m = start as i32;
        let end_m = occ_ev.end_min.map(|e| e as i32).unwrap_or(start_m + 30);

        if now_m >= start_m && now_m < end_m {
            let candidate = UpcomingCalendarEvent {
                event: occ_ev,
                is_in_progress: true,
                mins_until_start: start_m - now_m,
                mins_remaining: (end_m - now_m).max(1),
            };
            let take = best_in_progress
                .as_ref()
                .is_none_or(|(prev_start, _)| start_m > *prev_start);
            if take {
                best_in_progress = Some((start_m, candidate));
            }
        } else if start_m > now_m && (start_m - now_m) <= lead {
            let candidate = UpcomingCalendarEvent {
                event: occ_ev,
                is_in_progress: false,
                mins_until_start: start_m - now_m,
                mins_remaining: (end_m - start_m).max(0),
            };
            let take = best_upcoming
                .as_ref()
                .is_none_or(|(prev_start, _)| start_m < *prev_start);
            if take {
                best_upcoming = Some((start_m, candidate));
            }
        }
    }

    best_in_progress.or(best_upcoming).map(|(_, u)| u)
}

// ---------------------------------------------------------------------------
// Pure-Rust Civil Calendar Date/Time Math
// ---------------------------------------------------------------------------

pub fn local_today_and_tz() -> ((i32, u8, u8), u16, i32) {
    let (y, m, d, hh, mm, _ss, tz_hours) = crate::widgets::prayer::local_clock_and_tz_hours();
    let offset_min = (tz_hours * 60.0).round() as i32;
    let now_min = (hh.min(23) * 60 + mm.min(59)) as u16;
    ((y, m as u8, d as u8), now_min, offset_min)
}

pub fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

pub fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Returns `0 = Sunday .. 6 = Saturday` (Tomohiko Sakamoto's algorithm).
pub fn weekday_of_ymd(y: i32, m: u8, d: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = y;
    if m < 3 {
        y -= 1;
    }
    let idx = (m.saturating_sub(1) as usize).min(11);
    ((y + y / 4 - y / 100 + y / 400 + T[idx] + d as i32).rem_euclid(7)) as u8
}

/// Converts `(year, month, day)` to serial days since 1970-01-01 (Howard Hinnant).
pub fn ymd_to_days(y: i32, m: u8, d: u8) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts serial days since 1970-01-01 back to `(year, month, day)`.
pub fn days_to_ymd(z: i64) -> (i32, u8, u8) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u8, d as u8)
}

pub fn add_days_ymd(ymd: (i32, u8, u8), delta_days: i64) -> (i32, u8, u8) {
    days_to_ymd(ymd_to_days(ymd.0, ymd.1, ymd.2) + delta_days)
}

pub fn step_month_ym(year: i32, month: u8, delta: i32) -> (i32, u8) {
    let total = year * 12 + (month as i32 - 1) + delta;
    let ny = total.div_euclid(12);
    let nm = total.rem_euclid(12) + 1;
    (ny, nm as u8)
}

pub fn add_minutes_to_ymd_hm(
    y: i32,
    m: u8,
    d: u8,
    min_of_day: i32,
    delta_min: i32,
) -> ((i32, u8, u8), u16) {
    let total = min_of_day + delta_min;
    let day_shift = total.div_euclid(1440) as i64;
    let rem_min = total.rem_euclid(1440) as u16;
    (add_days_ymd((y, m, d), day_shift), rem_min)
}

pub fn parse_ymd(s: &str) -> Option<(i32, u8, u8)> {
    let s = s.trim();
    let mut parts = s.split('-');
    let y: i32 = parts.next()?.trim().parse().ok()?;
    let m: u8 = parts.next()?.trim().parse().ok()?;
    let d: u8 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || !(1900..=2200).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    let dim = days_in_month(y, m);
    if !(1..=dim).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

pub fn parse_hhmm(s: &str) -> Option<u16> {
    let raw = s.trim().to_ascii_uppercase();
    if raw.is_empty() {
        return None;
    }
    let is_pm = raw.ends_with("PM");
    let is_am = raw.ends_with("AM");
    let core = raw
        .trim_end_matches("AM")
        .trim_end_matches("PM")
        .trim();
    let (h_str, m_str) = core.split_once(':')?;
    let mut h: u16 = h_str.trim().parse().ok()?;
    let m: u16 = m_str.trim().parse().ok()?;
    if m > 59 {
        return None;
    }
    if is_am || is_pm {
        if h == 0 || h > 12 {
            return None;
        }
        if is_am {
            if h == 12 {
                h = 0;
            }
        } else if h != 12 {
            h += 12;
        }
    } else if h > 23 {
        return None;
    }
    Some(h * 60 + m)
}

pub fn format_ymd(ymd: (i32, u8, u8)) -> String {
    format!("{:04}-{:02}-{:02}", ymd.0, ymd.1, ymd.2)
}

pub fn format_ymd_pretty(ymd: (i32, u8, u8)) -> String {
    let month_short = match ymd.1 {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "---",
    };
    let wd = match weekday_of_ymd(ymd.0, ymd.1, ymd.2) {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    };
    format!("{wd}, {month_short} {}", ymd.2)
}

pub fn format_month_year(year: i32, month: u8) -> String {
    let name = match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Month",
    };
    format!("{name} {year}")
}

pub fn format_time_min(min: u16, is_12h: bool) -> String {
    let h = (min / 60).min(23);
    let m = (min % 60).min(59);
    if is_12h {
        let suffix = if h < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12}:{m:02} {suffix}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

pub fn format_time_input_24h(min: u16) -> String {
    format!("{:02}:{:02}", (min / 60).min(23), (min % 60).min(59))
}

pub fn format_event_time_range(
    start_min: Option<u16>,
    end_min: Option<u16>,
    is_12h: bool,
) -> String {
    let Some(s) = start_min else {
        return "All day".to_string();
    };
    let s_txt = format_time_min(s, is_12h);
    if let Some(e) = end_min {
        if e > s {
            return format!("{s_txt} – {}", format_time_min(e, is_12h));
        }
    }
    s_txt
}

// ---------------------------------------------------------------------------
// Pure-Rust RFC 5545 `.ics` Parser & RRULE Expander
// ---------------------------------------------------------------------------

pub fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    for line in normalized.split('\n') {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        out.push(line.to_string());
    }
    out
}

pub fn unescape_ics_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_ics_offset_hhmm(s: &str) -> Option<i32> {
    let s = s.trim();
    if s.len() < 5 {
        return None;
    }
    let sign = match s.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits: String = s[1..].chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 4 {
        return None;
    }
    let hh: i32 = digits[0..2].parse().ok()?;
    let mm: i32 = digits[2..4].parse().ok()?;
    Some(sign * (hh * 60 + mm))
}

fn lookup_common_tzid_offset_min(tzid: &str) -> Option<i32> {
    let key = tzid.trim().trim_matches('"').to_ascii_lowercase();
    match key.as_str() {
        "utc" | "etc/utc" | "gmt" | "etc/gmt" | "z" | "greenwich standard time" => Some(0),
        "africa/cairo" | "egypt standard time" | "europe/athens" | "europe/bucharest"
        | "asia/beirut" | "e. europe standard time" => Some(120),
        "asia/riyadh" | "arab standard time" | "asia/baghdad" | "europe/istanbul"
        | "europe/moscow" | "turkey standard time" | "russian standard time" => Some(180),
        "asia/dubai" | "arabian standard time" => Some(240),
        "asia/karachi" | "pakistan standard time" => Some(300),
        "asia/kolkata" | "asia/calcutta" | "india standard time" => Some(330),
        "asia/shanghai" | "asia/hong_kong" | "asia/singapore" | "china standard time" => Some(480),
        "asia/tokyo" | "asia/seoul" | "tokyo standard time" | "korea standard time" => Some(540),
        "australia/sydney" | "aus eastern standard time" => Some(600),
        "europe/london" | "gmt standard time" => Some(0),
        "europe/paris" | "europe/berlin" | "europe/rome" | "europe/madrid"
        | "w. europe standard time" | "romance standard time" | "central european standard time" => {
            Some(60)
        }
        "america/new_york" | "america/toronto" | "eastern standard time" => Some(-300),
        "america/chicago" | "central standard time" => Some(-360),
        "america/denver" | "mountain standard time" => Some(-420),
        "america/los_angeles" | "pacific standard time" => Some(-480),
        _ => None,
    }
}

fn split_ics_prop(line: &str) -> Option<(&str, &str, &str)> {
    let (left, value) = line.split_once(':')?;
    if let Some((name, params)) = left.split_once(';') {
        Some((name.trim(), params.trim(), value.trim()))
    } else {
        Some((left.trim(), "", value.trim()))
    }
}

fn extract_param<'a>(params: &'a str, key: &str) -> Option<&'a str> {
    let key_upper = key.to_ascii_uppercase();
    for part in params.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            if k.trim().eq_ignore_ascii_case(&key_upper) {
                return Some(v.trim().trim_matches('"'));
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
struct ParsedIcsDt {
    ymd: (i32, u8, u8),
    min_of_day: Option<u16>,
    /// Epoch-ish total minutes (`ymd_to_days * 1440 + min`) in local wall clock.
    abs_local_min: i64,
}

fn parse_ics_datetime(
    val: &str,
    params: &str,
    vtz_offsets: &HashMap<String, i32>,
    local_offset_min: i32,
) -> Option<ParsedIcsDt> {
    let v = val.trim();
    let is_date_only = extract_param(params, "VALUE")
        .is_some_and(|p| p.eq_ignore_ascii_case("DATE"))
        || (v.len() == 8 && v.chars().all(|c| c.is_ascii_digit()));
    if v.len() < 8 {
        return None;
    }
    let y: i32 = v.get(0..4)?.parse().ok()?;
    let m: u8 = v.get(4..6)?.parse().ok()?;
    let d: u8 = v.get(6..8)?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=days_in_month(y, m)).contains(&d) {
        return None;
    }
    if is_date_only || !v.as_bytes().get(8).is_some_and(|&b| b == b'T') {
        let days = ymd_to_days(y, m, d);
        return Some(ParsedIcsDt {
            ymd: (y, m, d),
            min_of_day: None,
            abs_local_min: days * 1440,
        });
    }
    if v.len() < 15 {
        return None;
    }
    let hh: i32 = v.get(9..11)?.parse().ok()?;
    let mm: i32 = v.get(11..13)?.parse().ok()?;
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
        return None;
    }
    let raw_min = hh * 60 + mm;
    let is_utc = v.ends_with('Z') || v.ends_with('z');
    let src_offset_opt = if is_utc {
        Some(0)
    } else if let Some(tzid) = extract_param(params, "TZID") {
        vtz_offsets
            .get(&tzid.to_ascii_lowercase())
            .copied()
            .or_else(|| lookup_common_tzid_offset_min(tzid))
    } else {
        None
    };

    let (local_ymd, local_min) = if let Some(src_off) = src_offset_opt {
        add_minutes_to_ymd_hm(y, m, d, raw_min, local_offset_min - src_off)
    } else {
        ((y, m, d), raw_min as u16)
    };
    let abs_local_min = ymd_to_days(local_ymd.0, local_ymd.1, local_ymd.2) * 1440
        + local_min as i64;
    Some(ParsedIcsDt {
        ymd: local_ymd,
        min_of_day: Some(local_min),
        abs_local_min,
    })
}

fn parse_ics_duration_mins(dur: &str) -> Option<i32> {
    let mut s = dur.trim();
    if s.is_empty() {
        return None;
    }
    let mut sign = 1i32;
    if let Some(rest) = s.strip_prefix('-') {
        sign = -1;
        s = rest;
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest;
    }
    let s = s.strip_prefix('P')?;
    let mut total_mins: i32 = 0;
    let mut in_time = false;
    let mut num_buf = String::new();
    for ch in s.chars() {
        if ch == 'T' {
            in_time = true;
            num_buf.clear();
            continue;
        }
        if ch.is_ascii_digit() {
            num_buf.push(ch);
            continue;
        }
        let n: i32 = num_buf.parse().ok()?;
        num_buf.clear();
        match ch {
            'W' if !in_time => total_mins += n * 7 * 1440,
            'D' if !in_time => total_mins += n * 1440,
            'H' if in_time => total_mins += n * 60,
            'M' if in_time => total_mins += n,
            'S' if in_time => total_mins += n / 60,
            _ => {}
        }
    }
    Some(sign * total_mins)
}

fn weekday_token_to_u8(tok: &str) -> Option<u8> {
    let clean = tok.trim();
    let suffix = if clean.len() >= 2 {
        &clean[clean.len() - 2..]
    } else {
        return None;
    };
    match suffix {
        "SU" => Some(0),
        "MO" => Some(1),
        "TU" => Some(2),
        "WE" => Some(3),
        "TH" => Some(4),
        "FR" => Some(5),
        "SA" => Some(6),
        _ => None,
    }
}

#[derive(Default)]
struct RawVEvent {
    uid: String,
    summary: String,
    location: String,
    description: String,
    dtstart: Option<(String, String)>,
    dtend: Option<(String, String)>,
    duration: Option<String>,
    rrule: Option<String>,
    exdates: Vec<(i32, u8, u8)>,
}

/// Parses RFC 5545 `.ics` text into local-time `CalendarEvent` instances across
/// `[window_start - 1 day, window_start + days_ahead]` (expands `DAILY` / `WEEKLY` `RRULE`s).
pub fn parse_ics_events(
    raw: &str,
    source_label: &str,
    color: CalendarColorTag,
    window_start: (i32, u8, u8),
    days_ahead: u32,
    local_offset_min: i32,
) -> Vec<CalendarEvent> {
    let lines = unfold_ics_lines(raw);

    // Pass 1: Extract VTIMEZONE TZID -> latest TZOFFSETTO mapping
    let mut vtz_offsets: HashMap<String, i32> = HashMap::new();
    let mut in_vtz = false;
    let mut cur_tzid: Option<String> = None;
    let mut cur_tzoffset: Option<i32> = None;
    for line in &lines {
        let t = line.trim();
        if t.eq_ignore_ascii_case("BEGIN:VTIMEZONE") {
            in_vtz = true;
            cur_tzid = None;
            cur_tzoffset = None;
        } else if t.eq_ignore_ascii_case("END:VTIMEZONE") {
            if let (Some(id), Some(off)) = (cur_tzid.take(), cur_tzoffset.take()) {
                vtz_offsets.insert(id.to_ascii_lowercase(), off);
            }
            in_vtz = false;
        } else if in_vtz {
            if let Some((name, _params, val)) = split_ics_prop(line) {
                if name.eq_ignore_ascii_case("TZID") {
                    cur_tzid = Some(val.trim_matches('"').to_string());
                } else if name.eq_ignore_ascii_case("TZOFFSETTO") && cur_tzoffset.is_none() {
                    cur_tzoffset = parse_ics_offset_hhmm(val);
                }
            }
        }
    }

    // Pass 2: Extract VEVENT blocks
    let mut vevents: Vec<RawVEvent> = Vec::new();
    let mut cur: Option<RawVEvent> = None;
    for line in &lines {
        let t = line.trim();
        if t.eq_ignore_ascii_case("BEGIN:VEVENT") {
            cur = Some(RawVEvent::default());
            continue;
        }
        if t.eq_ignore_ascii_case("END:VEVENT") {
            if let Some(ev) = cur.take() {
                vevents.push(ev);
            }
            continue;
        }
        let Some(ref mut ev) = cur else {
            continue;
        };
        let Some((name, params, val)) = split_ics_prop(line) else {
            continue;
        };
        if name.eq_ignore_ascii_case("UID") {
            ev.uid = unescape_ics_text(val);
        } else if name.eq_ignore_ascii_case("SUMMARY") {
            ev.summary = unescape_ics_text(val);
        } else if name.eq_ignore_ascii_case("LOCATION") {
            ev.location = unescape_ics_text(val);
        } else if name.eq_ignore_ascii_case("DESCRIPTION") {
            ev.description = unescape_ics_text(val);
        } else if name.eq_ignore_ascii_case("DTSTART") {
            ev.dtstart = Some((params.to_string(), val.to_string()));
        } else if name.eq_ignore_ascii_case("DTEND") {
            ev.dtend = Some((params.to_string(), val.to_string()));
        } else if name.eq_ignore_ascii_case("DURATION") {
            ev.duration = Some(val.to_string());
        } else if name.eq_ignore_ascii_case("RRULE") {
            ev.rrule = Some(val.to_string());
        } else if name.eq_ignore_ascii_case("EXDATE") {
            for item in val.split(',') {
                if let Some(dt) =
                    parse_ics_datetime(item.trim(), params, &vtz_offsets, local_offset_min)
                {
                    ev.exdates.push(dt.ymd);
                }
            }
        }
    }

    let win_start_day = ymd_to_days(window_start.0, window_start.1, window_start.2) - 1;
    let win_end_day = ymd_to_days(window_start.0, window_start.1, window_start.2) + days_ahead as i64;

    let mut out = Vec::new();
    for (idx, ev) in vevents.into_iter().enumerate() {
        let Some((ds_params, ds_val)) = ev.dtstart else {
            continue;
        };
        let Some(dt_start) =
            parse_ics_datetime(&ds_val, &ds_params, &vtz_offsets, local_offset_min)
        else {
            continue;
        };

        let duration_mins: Option<i32> = if let Some((de_params, de_val)) = ev.dtend {
            parse_ics_datetime(&de_val, &de_params, &vtz_offsets, local_offset_min)
                .map(|de| (de.abs_local_min - dt_start.abs_local_min).max(0) as i32)
        } else if let Some(ref dur) = ev.duration {
            parse_ics_duration_mins(dur).map(|d| d.max(0))
        } else {
            None
        };

        let end_min_same_day: Option<u16> = match (dt_start.min_of_day, duration_mins) {
            (Some(sm), Some(dur)) if dur > 0 => Some(((sm as i32 + dur).min(1439)) as u16),
            (Some(sm), _) => Some((sm + 30).min(1439)),
            (None, _) => None,
        };

        let title = if ev.summary.trim().is_empty() {
            "Untitled Event".to_string()
        } else {
            ev.summary.trim().to_string()
        };
        let uid = if ev.uid.trim().is_empty() {
            format!("ics_{source_label}_{idx}")
        } else {
            ev.uid.clone()
        };

        let occurrence_ymds = expand_occurrence_dates(
            dt_start.ymd,
            ev.rrule.as_deref(),
            &ev.exdates,
            &vtz_offsets,
            local_offset_min,
            win_start_day,
            win_end_day,
        );

        for ymd in occurrence_ymds {
            out.push(CalendarEvent {
                id: format!("sub_{uid}_{:04}{:02}{:02}", ymd.0, ymd.1, ymd.2),
                uid: uid.clone(),
                title: title.clone(),
                date_ymd: ymd,
                start_min: dt_start.min_of_day,
                end_min: end_min_same_day,
                notes: ev.description.trim().to_string(),
                location: ev.location.trim().to_string(),
                color,
                reminder_mins: None,
                source: CalendarEventSource::Subscribed(source_label.to_string()),
                recurrence: CalendarRecurrence::None,
                category: CalendarCategory::Personal,
            });
        }
    }
    out
}

fn expand_occurrence_dates(
    start_ymd: (i32, u8, u8),
    rrule: Option<&str>,
    exdates: &[(i32, u8, u8)],
    vtz_offsets: &HashMap<String, i32>,
    local_offset_min: i32,
    win_start_day: i64,
    win_end_day: i64,
) -> Vec<(i32, u8, u8)> {
    let start_day = ymd_to_days(start_ymd.0, start_ymd.1, start_ymd.2);
    let Some(rule) = rrule else {
        if start_day >= win_start_day
            && start_day <= win_end_day
            && !exdates.contains(&start_ymd)
        {
            return vec![start_ymd];
        }
        return Vec::new();
    };

    let mut freq = "";
    let mut interval: i64 = 1;
    let mut count: Option<usize> = None;
    let mut until_day: Option<i64> = None;
    let mut bydays: Vec<u8> = Vec::new();

    for part in rule.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => freq = v.trim(),
                "INTERVAL" => {
                    interval = v.trim().parse::<i64>().unwrap_or(1).max(1);
                }
                "COUNT" => {
                    count = v.trim().parse::<usize>().ok();
                }
                "UNTIL" => {
                    if let Some(dt) =
                        parse_ics_datetime(v.trim(), "", vtz_offsets, local_offset_min)
                    {
                        until_day = Some(ymd_to_days(dt.ymd.0, dt.ymd.1, dt.ymd.2));
                    }
                }
                "BYDAY" => {
                    for wd in v.split(',') {
                        if let Some(d) = weekday_token_to_u8(wd) {
                            if !bydays.contains(&d) {
                                bydays.push(d);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let max_cap_day = until_day.map_or(win_end_day, |u| u.min(win_end_day));
    if start_day > max_cap_day {
        return Vec::new();
    }

    let mut results = Vec::new();
    let mut total_emitted = 0usize;
    let max_total = count.unwrap_or(usize::MAX);

    if freq.eq_ignore_ascii_case("DAILY") {
        let mut day = start_day;
        // Fast-forward close to win_start_day ONLY when count is None
        if count.is_none() && day < win_start_day {
            let steps = (win_start_day - day) / interval;
            day += steps * interval;
        }
        let mut guard = 0usize;
        while day <= max_cap_day && total_emitted < max_total && guard < 4096 {
            guard += 1;
            let ymd = days_to_ymd(day);
            if !exdates.contains(&ymd) {
                total_emitted += 1;
                if day >= win_start_day && day <= win_end_day {
                    results.push(ymd);
                }
            }
            day += interval;
        }
    } else if freq.eq_ignore_ascii_case("WEEKLY") {
        let target_wds = if bydays.is_empty() {
            vec![weekday_of_ymd(start_ymd.0, start_ymd.1, start_ymd.2)]
        } else {
            bydays
        };
        let start_wd = weekday_of_ymd(start_ymd.0, start_ymd.1, start_ymd.2) as i64;
        let week0_sun = start_day - start_wd;
        let mut week_idx: i64 = 0;
        if count.is_none() && week0_sun + 6 < win_start_day {
            let week_span = 7 * interval;
            week_idx = ((win_start_day - week0_sun) / week_span).max(0);
        }
        let mut guard = 0usize;
        while guard < 1024 && total_emitted < max_total {
            guard += 1;
            let base_sun = week0_sun + week_idx * 7 * interval;
            if base_sun > max_cap_day {
                break;
            }
            for offset in 0..7i64 {
                let day = base_sun + offset;
                if day < start_day || day > max_cap_day {
                    continue;
                }
                if !target_wds.contains(&(offset as u8)) {
                    continue;
                }
                let ymd = days_to_ymd(day);
                if exdates.contains(&ymd) {
                    continue;
                }
                total_emitted += 1;
                if day >= win_start_day && day <= win_end_day {
                    results.push(ymd);
                }
                if total_emitted >= max_total {
                    break;
                }
            }
            week_idx += 1;
        }
    } else if start_day >= win_start_day
        && start_day <= win_end_day
        && !exdates.contains(&start_ymd)
    {
        results.push(start_ymd);
    }

    results
}

// ---------------------------------------------------------------------------
// Background Subscription Sync (`.ics` HTTPS / `webcal://` / Local File)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CalendarSyncResult {
    pub events: Vec<CalendarEvent>,
    pub synced_at_epoch_secs: u64,
    pub error: Option<String>,
    pub source_count: usize,
}

static PENDING_SYNC_RESULT: OnceLock<Mutex<Option<CalendarSyncResult>>> = OnceLock::new();

pub fn take_pending_sync_result() -> Option<CalendarSyncResult> {
    PENDING_SYNC_RESULT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|mut g| g.take())
}

fn store_pending_sync_result(res: CalendarSyncResult) {
    if let Ok(mut g) = PENDING_SYNC_RESULT
        .get_or_init(|| Mutex::new(None))
        .lock()
    {
        *g = Some(res);
    }
}

pub fn normalize_ics_source_label(sub: &CalendarSubscription) -> String {
    let trimmed = sub.label.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    let raw = sub.url_or_path.trim();
    if let Some(after_scheme) = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .or_else(|| raw.strip_prefix("webcal://"))
    {
        return after_scheme
            .split('/')
            .next()
            .unwrap_or("Calendar")
            .to_string();
    }
    Path::new(raw)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Local ICS")
        .to_string()
}

fn parse_http_url(raw: &str) -> Option<(bool, String, u16, String)> {
    let trimmed = raw.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("webcal://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host_port.is_empty() {
        return None;
    }
    let (host, port) = if let Some((h, p_str)) = host_port.rsplit_once(':') {
        if let Ok(p) = p_str.parse::<u16>() {
            (h.to_string(), p)
        } else {
            (host_port.to_string(), if is_https { 443 } else { 80 })
        }
    } else {
        (host_port.to_string(), if is_https { 443 } else { 80 })
    };
    Some((is_https, host, port, path.to_string()))
}

pub fn fetch_ics_source(url_or_path: &str) -> Result<String, String> {
    let trimmed = url_or_path.trim();
    if trimmed.is_empty() {
        return Err("Empty calendar source".into());
    }
    if let Some((is_https, host, port, path)) = parse_http_url(trimmed) {
        let headers = "User-Agent: Nens-Calendar/1.3\r\nAccept: text/calendar, */*\r\n";
        let (status, _ct, body) = crate::widgets::gemini::winhttp_request_bytes_endpoint(
            "GET",
            is_https,
            &host,
            port,
            &path,
            headers,
            &[],
            15_000,
            None,
        )?;
        if status >= 400 {
            return Err(format!("HTTP {status} from {host}"));
        }
        return String::from_utf8(body)
            .map_err(|_| "Calendar feed is not valid UTF-8".to_string());
    }
    std::fs::read_to_string(trimmed).map_err(|e| format!("Failed reading .ics file: {e}"))
}

pub fn spawn_sync_calendar_subscriptions(hwnd_raw: isize, subs: Vec<CalendarSubscription>) {
    std::thread::spawn(move || {
        let ((today_y, today_m, today_d), _now_min, local_offset_min) = local_today_and_tz();
        let active_subs: Vec<CalendarSubscription> =
            subs.into_iter().filter(|s| s.enabled).collect();
        let mut all_events = Vec::new();
        let mut first_err: Option<String> = None;
        let mut ok_count = 0usize;

        for (idx, sub) in active_subs.iter().enumerate() {
            let label = normalize_ics_source_label(sub);
            let color = CalendarColorTag::from_source_index(idx + 1);
            match fetch_ics_source(&sub.url_or_path) {
                Ok(raw) => {
                    let parsed = parse_ics_events(
                        &raw,
                        &label,
                        color,
                        (today_y, today_m, today_d),
                        CALENDAR_SYNC_HORIZON_DAYS,
                        local_offset_min,
                    );
                    all_events.extend(parsed);
                    ok_count += 1;
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(format!("{label}: {e}"));
                    }
                }
            }
        }

        // Deduplicate by synthetic id across overlapping subscriptions
        let mut seen = HashSet::new();
        all_events.retain(|ev| seen.insert(ev.id.clone()));

        let epoch_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        save_synced_cache(&all_events, epoch_secs);
        store_pending_sync_result(CalendarSyncResult {
            events: all_events,
            synced_at_epoch_secs: epoch_secs,
            error: first_err,
            source_count: ok_count,
        });

        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        if !hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_APP_CALENDAR_SYNC_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    });
}
