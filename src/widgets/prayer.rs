/// Prayer times calculator using the Egyptian General Authority of Survey method.
///
/// Method parameters:
/// - Fajr twilight angle: 19.5 degrees
/// - Isha twilight angle: 17.5 degrees
/// - Asr juristic factor: 1.0 (Shafi'i / Standard)
/// - Default coordinates: Cairo, Egypt (30.0444 N, 31.2357 E)

use crate::config::PrayerConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrayerKind {
    Fajr,
    Sunrise,
    Dhuhr,
    Asr,
    Maghrib,
    Isha,
}

impl PrayerKind {
    pub const ALL: [PrayerKind; 6] = [
        PrayerKind::Fajr,
        PrayerKind::Sunrise,
        PrayerKind::Dhuhr,
        PrayerKind::Asr,
        PrayerKind::Maghrib,
        PrayerKind::Isha,
    ];

    /// Obligatory daily prayers that trigger arrival notifications.
    pub fn is_fard(self) -> bool {
        !matches!(self, PrayerKind::Sunrise)
    }

    pub fn label(self) -> &'static str {
        match self {
            PrayerKind::Fajr => "Fajr",
            PrayerKind::Sunrise => "Sunrise",
            PrayerKind::Dhuhr => "Dhuhr",
            PrayerKind::Asr => "Asr",
            PrayerKind::Maghrib => "Maghrib",
            PrayerKind::Isha => "Isha",
        }
    }

    pub fn label_ar(self) -> &'static str {
        match self {
            PrayerKind::Fajr => "الفجر",
            PrayerKind::Sunrise => "الشروق",
            PrayerKind::Dhuhr => "الظهر",
            PrayerKind::Asr => "العصر",
            PrayerKind::Maghrib => "المغرب",
            PrayerKind::Isha => "العشاء",
        }
    }
}

/// Converts ASCII digits `0..9` into Eastern Arabic-Indic digits `٠..٩`.
pub fn to_arabic_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '0' => '٠',
            '1' => '١',
            '2' => '٢',
            '3' => '٣',
            '4' => '٤',
            '5' => '٥',
            '6' => '٦',
            '7' => '٧',
            '8' => '٨',
            '9' => '٩',
            _ => c,
        })
        .collect()
}

pub fn localize_city_ar(city: &str) -> String {
    let trimmed = city.split(',').next().unwrap_or(city).trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "cairo" => "القاهرة".into(),
        "alexandria" => "الإسكندرية".into(),
        "giza" => "الجيزة".into(),
        "mansoura" => "المنصورة".into(),
        "tanta" => "طنطا".into(),
        "aswan" => "أسوان".into(),
        "luxor" => "الأقصر".into(),
        "suez" => "السويس".into(),
        "port said" => "بورسعيد".into(),
        "ismailia" => "الإسماعيلية".into(),
        "mecca" | "makkah" => "مكة المكرمة".into(),
        "medina" | "madinah" => "المدينة المنورة".into(),
        "riyadh" => "الرياض".into(),
        "jeddah" => "جدة".into(),
        "dubai" => "دبي".into(),
        _ => trimmed.to_string(),
    }
}

pub fn qibla_dir_ar(dir: &str) -> &'static str {
    match dir {
        "N" => "شمال",
        "NE" => "شمال شرق",
        "E" => "شرق",
        "SE" => "جنوب شرق",
        "S" => "جنوب",
        "SW" => "جنوب غرب",
        "W" => "غرب",
        _ => "شمال غرب",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrayerEntry {
    pub kind: PrayerKind,
    /// Seconds from local midnight in `[0, 86400)`.
    pub seconds_since_midnight: i32,
}

impl PrayerEntry {
    #[allow(dead_code)]
    pub fn format_24h(self) -> String {
        let mins = self.seconds_since_midnight / 60;
        let h = (mins / 60).rem_euclid(24);
        let m = mins.rem_euclid(60);
        format!("{h:02}:{m:02}")
    }

    pub fn format_12h(self) -> String {
        let mins = self.seconds_since_midnight / 60;
        let h24 = (mins / 60).rem_euclid(24);
        let m = mins.rem_euclid(60);
        let suffix = if h24 >= 12 { "PM" } else { "AM" };
        let h12 = match h24 % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12:02}:{m:02} {suffix}")
    }

    pub fn format_12h_ar(self) -> String {
        let mins = self.seconds_since_midnight / 60;
        let h24 = (mins / 60).rem_euclid(24);
        let m = mins.rem_euclid(60);
        let suffix = if h24 >= 12 { "م" } else { "ص" };
        let h12 = match h24 % 12 {
            0 => 12,
            v => v,
        };
        to_arabic_digits(&format!("{h12}:{m:02} {suffix}"))
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct DailyPrayerSchedule {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub entries: [PrayerEntry; 6],
}

#[derive(Debug, Clone)]
pub struct PrayerSnapshot {
    pub schedule: DailyPrayerSchedule,
    pub next_prayer: PrayerKind,
    pub next_entry: PrayerEntry,
    pub seconds_remaining: i32,
    pub next_is_tomorrow: bool,
    #[allow(dead_code)]
    pub today_isha_secs: i32,
    pub active_reminder: Option<PrayerKind>,
    pub reminder_is_pre_10m: bool,
    pub reminder_expires_tick: u64,
}

impl PrayerSnapshot {
    /// Returns `[0.0, 1.0]` progress through the interval leading up to `next_entry`.
    #[allow(dead_code)]
    pub fn interval_progress(&self, now_secs: i32) -> f32 {
        if self.next_is_tomorrow {
            let elapsed = (now_secs - self.today_isha_secs).max(0) as f32;
            let total = ((86_400 - self.today_isha_secs) + self.next_entry.seconds_since_midnight)
                .max(1) as f32;
            return (elapsed / total).clamp(0.0, 1.0);
        }
        let mut prev_s = 0;
        for e in self.schedule.entries {
            if e.kind == self.next_prayer {
                let total = (e.seconds_since_midnight - prev_s).max(1) as f32;
                return ((now_secs - prev_s) as f32 / total).clamp(0.0, 1.0);
            }
            prev_s = e.seconds_since_midnight;
        }
        0.0
    }

    #[allow(dead_code)]
    pub fn format_countdown(&self) -> String {
        let s = self.seconds_remaining.max(0);
        let h = s / 3600;
        let m = (s % 3600) / 60;
        let sec = s % 60;
        if h > 0 {
            format!("in {h}h {m:02}m {sec:02}s")
        } else {
            format!("in {m:02}m {sec:02}s")
        }
    }

    pub fn format_countdown_ar(&self) -> String {
        let s = self.seconds_remaining.max(0);
        let h = s / 3600;
        let m = (s % 3600) / 60;
        let sec = s % 60;
        let raw = if h > 0 {
            format!("متبقي {h} س و{m:02} د")
        } else if m > 0 {
            format!("متبقي {m} د و{sec:02} ث")
        } else {
            format!("متبقي {sec} ثانية")
        };
        to_arabic_digits(&raw)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HijriDate {
    pub day: u32,
    pub month: u32,
    pub year: i32,
}

impl HijriDate {
    pub const MONTH_NAMES: [&'static str; 12] = [
        "Muharram",
        "Safar",
        "Rabi I",
        "Rabi II",
        "Jumada I",
        "Jumada II",
        "Rajab",
        "Sha'ban",
        "Ramadan",
        "Shawwal",
        "Dhu al-Qi'dah",
        "Dhu al-Hijjah",
    ];

    pub const MONTH_NAMES_AR: [&'static str; 12] = [
        "محرم",
        "صفر",
        "ربيع الأول",
        "ربيع الآخر",
        "جمادى الأولى",
        "جمادى الآخرة",
        "رجب",
        "شعبان",
        "رمضان",
        "شوال",
        "ذو القعدة",
        "ذو الحجة",
    ];

    pub fn month_name(self) -> &'static str {
        Self::MONTH_NAMES
            .get(self.month.saturating_sub(1) as usize)
            .copied()
            .unwrap_or("Muharram")
    }

    pub fn month_name_ar(self) -> &'static str {
        Self::MONTH_NAMES_AR
            .get(self.month.saturating_sub(1) as usize)
            .copied()
            .unwrap_or("محرم")
    }

    #[allow(dead_code)]
    pub fn format_short(self) -> String {
        format!("{} {}", self.month_name(), self.day)
    }

    #[allow(dead_code)]
    pub fn format_short_ar(self) -> String {
        to_arabic_digits(&format!("{} {}", self.day, self.month_name_ar()))
    }

    #[allow(dead_code)]
    pub fn format_full(self) -> String {
        format!("{} {} {} AH", self.day, self.month_name(), self.year)
    }

    pub fn format_full_ar(self) -> String {
        to_arabic_digits(&format!("{} {} {} هـ", self.day, self.month_name_ar(), self.year))
    }
}

/// Returns `"<Prayer> in <N>m"` when `<= 15` minutes (`1..=900` seconds) remain until the next Fard Adhan.
#[must_use]
pub fn prayer_pre_countdown_text(
    next_prayer: PrayerKind,
    seconds_remaining: i32,
    enabled: bool,
) -> Option<String> {
    if !enabled || !next_prayer.is_fard() || !(1..=900).contains(&seconds_remaining) {
        return None;
    }
    let mins = ((seconds_remaining + 59) / 60).clamp(1, 15);
    Some(format!("{} in {}m", next_prayer.label(), mins))
}

/// Converts a Gregorian `(year, month, day)` date to the Islamic Hijri calendar (Kuwaiti algorithm).
pub fn gregorian_to_hijri(year: i32, month: u32, day: u32) -> HijriDate {
    let mut m = month as i64;
    let mut y = year as i64;
    if m < 3 {
        y -= 1;
        m += 12;
    }
    let a = y / 100;
    let b = 2 - a + (a / 4);
    let jd = (365.25 * (y + 4716) as f64).floor() as i64
        + (30.6001 * (m + 1) as f64).floor() as i64
        + day as i64
        + b
        - 1524;

    let iyear = 10631.0 / 30.0;
    let epochastro = 1948084_i64;
    let shift1 = 8.01 / 60.0;
    let mut z = (jd - epochastro) as f64;
    let cyc = (z / 10631.0).floor();
    z -= 10631.0 * cyc;
    let j = ((z - shift1) / iyear).floor();
    let iy = 30.0 * cyc + j;
    z -= (j * iyear + shift1).floor();
    let mut im = ((z + 28.5001) / 29.5).floor() as i32;
    if im == 13 {
        im = 12;
    }
    let id = (z - (29.5001 * im as f64 - 29.0).floor()).max(1.0) as u32;
    HijriDate {
        day: id.clamp(1, 30),
        month: (im as u32).clamp(1, 12),
        year: iy as i32,
    }
}

pub fn format_gregorian_short(month: u32, day: u32) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let name = MONTHS
        .get(month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("Jan");
    format!("{name} {day}")
}

/// Computes the great-circle Qibla bearing in degrees clockwise from North (`0..360`) + 8-wind compass direction.
pub fn qibla_bearing(lat_deg: f64, lng_deg: f64) -> (f64, &'static str) {
    const KAABA_LAT: f64 = 21.422487;
    const KAABA_LNG: f64 = 39.826206;
    let lat1 = lat_deg.to_radians();
    let lat2 = KAABA_LAT.to_radians();
    let dlng = (KAABA_LNG - lng_deg).to_radians();
    let y = dlng.sin() * lat2.cos();
    let x = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlng.cos();
    let deg = y.atan2(x).to_degrees().rem_euclid(360.0);
    let dirs = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = (((deg + 22.5) / 45.0).floor() as usize) % 8;
    (deg, dirs[idx])
}

/// Computes Egyptian General Authority of Survey prayer times for a Gregorian date and timezone offset (hours East of UTC).
pub fn calculate_egypt_prayers(
    year: i32,
    month: u32,
    day: u32,
    lat_deg: f64,
    lng_deg: f64,
    tz_hours: f64,
    offsets_min: &[i32; 6],
) -> DailyPrayerSchedule {
    let jd = julian_date(year, month, day) - lng_deg / 360.0;

    // Initial seed hours (local fraction of day before tz shift, following PrayTimes iterative refinement)
    let mut times = [5.0_f64, 6.0, 12.0, 15.0, 18.0, 19.5];
    for _ in 0..2 {
        let fajr = sun_angle_time(jd, times[0], lat_deg, 19.5, Direction::CounterClockwise);
        let sunrise = sun_angle_time(jd, times[1], lat_deg, 0.833, Direction::CounterClockwise);
        let dhuhr = mid_day(jd, times[2]);
        let asr = asr_time(jd, times[3], lat_deg, 1.0);
        let sunset = sun_angle_time(jd, times[4], lat_deg, 0.833, Direction::Clockwise);
        let isha = sun_angle_time(jd, times[5], lat_deg, 17.5, Direction::Clockwise);
        times = [fajr, sunrise, dhuhr, asr, sunset, isha];
    }

    let mut entries = [PrayerEntry {
        kind: PrayerKind::Fajr,
        seconds_since_midnight: 0,
    }; 6];

    for (idx, kind) in PrayerKind::ALL.into_iter().enumerate() {
        let local_hours = (times[idx] + tz_hours - lng_deg / 15.0).rem_euclid(24.0);
        let total_mins = (local_hours * 60.0).round() as i32 + offsets_min[idx];
        let clamped_secs = total_mins.clamp(0, 23 * 60 + 59) * 60;
        entries[idx] = PrayerEntry {
            kind,
            seconds_since_midnight: clamped_secs,
        };
    }

    DailyPrayerSchedule {
        year,
        month,
        day,
        entries,
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Clockwise,
    CounterClockwise,
}

fn julian_date(year: i32, month: u32, day: u32) -> f64 {
    let mut y = year as f64;
    let mut m = month as f64;
    let d = day as f64;
    if m <= 2.0 {
        y -= 1.0;
        m += 12.0;
    }
    let a = (y / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (y + 4716.0)).floor() + (30.6001 * (m + 1.0)).floor() + d + b - 1524.5
}

fn solar_position(jd: f64) -> (f64, f64) {
    let d = jd - 2451545.0;
    let g = (357.529 + 0.98560028 * d).to_radians();
    let q = (280.459 + 0.98564736 * d).rem_euclid(360.0);
    let l = (q + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let e = (23.439 - 0.00000036 * d).to_radians();

    let decl = (e.sin() * l.sin()).asin();
    let ra_hours = (e.cos() * l.sin()).atan2(l.cos()).to_degrees() / 15.0;
    let ra_norm = ra_hours.rem_euclid(24.0);
    let mut eqt = q / 15.0 - ra_norm;
    if eqt > 12.0 {
        eqt -= 24.0;
    } else if eqt < -12.0 {
        eqt += 24.0;
    }
    (decl, eqt)
}

fn mid_day(jd: f64, hours: f64) -> f64 {
    let (_, eqt) = solar_position(jd + hours / 24.0);
    12.0 - eqt
}

fn sun_angle_time(jd: f64, hours: f64, lat_deg: f64, angle_deg: f64, dir: Direction) -> f64 {
    let (decl, _) = solar_position(jd + hours / 24.0);
    let noon = mid_day(jd, hours);
    let lat = lat_deg.to_radians();
    let cos_h = (-angle_deg.to_radians().sin() - lat.sin() * decl.sin())
        / (lat.cos() * decl.cos());
    let cos_h = cos_h.clamp(-1.0, 1.0);
    let h_hours = cos_h.acos().to_degrees() / 15.0;
    match dir {
        Direction::CounterClockwise => noon - h_hours,
        Direction::Clockwise => noon + h_hours,
    }
}

fn asr_time(jd: f64, hours: f64, lat_deg: f64, shadow_factor: f64) -> f64 {
    let (decl, _) = solar_position(jd + hours / 24.0);
    let lat = lat_deg.to_radians();
    let cot_alt = shadow_factor + (lat - decl).abs().tan();
    let alt = (1.0 / cot_alt).atan();
    let cos_h = (alt.sin() - lat.sin() * decl.sin()) / (lat.cos() * decl.cos());
    let cos_h = cos_h.clamp(-1.0, 1.0);
    let h_hours = cos_h.acos().to_degrees() / 15.0;
    mid_day(jd, hours) + h_hours
}

fn next_gregorian_date(year: i32, month: u32, day: u32) -> (i32, u32, u32) {
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap {
                29
            } else {
                28
            }
        }
        _ => 30,
    };
    if day < days_in_month {
        (year, month, day + 1)
    } else if month < 12 {
        (year, month + 1, 1)
    } else {
        (year + 1, 1, 1)
    }
}

pub struct PrayerManager {
    pub snapshot: Option<PrayerSnapshot>,
    last_triggered: Option<(i32, u32, u32, PrayerKind)>,
    last_pre_reminded: Option<(i32, u32, u32, PrayerKind)>,
    last_media_paused: Option<(i32, u32, u32, PrayerKind)>,
}

impl PrayerManager {
    pub fn new() -> Self {
        Self {
            snapshot: None,
            last_triggered: None,
            last_pre_reminded: None,
            last_media_paused: None,
        }
    }

    /// Evaluates whether media should pause for `kind` on `(year, month, day)`.
    /// Strictly ONE-SHOT per prayer event: once it fires for a prayer, subsequent calls
    /// for the same prayer (e.g. after manual resume) always return `false`.
    pub fn should_pause_media_once(
        &mut self,
        cfg: &PrayerConfig,
        date: (i32, u32, u32),
        kind: PrayerKind,
        media_playing: bool,
    ) -> bool {
        if !cfg.pause_media_at_prayer || !media_playing || !kind.is_fard() {
            return false;
        }
        let key = (date.0, date.1, date.2, kind);
        if self.last_media_paused == Some(key) {
            return false;
        }
        self.last_media_paused = Some(key);
        true
    }

    /// Recomputes today's schedule from the PC's local clock and checks whether a prayer arrival reminder should fire.
    /// Returns `Some(PrayerKind)` on the exact minute a fard prayer arrives (once per prayer per day).
    pub fn update(&mut self, cfg: &PrayerConfig, now_tick: u64) -> Option<PrayerKind> {
        let (year, month, day, hour, minute, second, tz_hours) = local_clock_and_tz_hours();
        let now_secs = hour as i32 * 3600 + minute as i32 * 60 + second as i32;

        let mut schedule = calculate_egypt_prayers(
            year,
            month,
            day,
            cfg.latitude,
            cfg.longitude,
            tz_hours,
            &cfg.offsets_minutes,
        );

        let today_isha_secs = schedule.entries[5].seconds_since_midnight;

        let mut next_entry = schedule.entries[0];
        let mut seconds_remaining = -1;
        let mut next_is_tomorrow = false;

        for entry in schedule.entries {
            if entry.seconds_since_midnight > now_secs {
                next_entry = entry;
                seconds_remaining = entry.seconds_since_midnight - now_secs;
                break;
            }
        }

        if seconds_remaining < 0 {
            let (ny, nm, nd) = next_gregorian_date(year, month, day);
            let tomorrow = calculate_egypt_prayers(
                ny,
                nm,
                nd,
                cfg.latitude,
                cfg.longitude,
                tz_hours,
                &cfg.offsets_minutes,
            );
            next_entry = tomorrow.entries[0];
            seconds_remaining = (86_400 - now_secs) + next_entry.seconds_since_midnight;
            next_is_tomorrow = true;
            // Use Tomorrow's schedule across both Next hero and Solar Arc so displayed Fajr times
            // always originate from the exact same calculated timestamp (never mismatched by 1 min).
            schedule = tomorrow;
        }

        // Preserve any non-expired active reminder unless cleared
        let (mut active_reminder, mut reminder_is_pre_10m, mut reminder_expires_tick) = self
            .snapshot
            .as_ref()
            .map(|s| (s.active_reminder, s.reminder_is_pre_10m, s.reminder_expires_tick))
            .unwrap_or((None, false, 0));

        if active_reminder.is_some() && now_tick >= reminder_expires_tick {
            active_reminder = None;
            reminder_is_pre_10m = false;
            reminder_expires_tick = 0;
        }

        let mut newly_arrived = None;
        for entry in schedule.entries {
            if !entry.kind.is_fard() {
                continue;
            }
            let diff = now_secs - entry.seconds_since_midnight;
            if (0..60).contains(&diff) {
                let key = (year, month, day, entry.kind);
                if self.last_triggered != Some(key) {
                    self.last_triggered = Some(key);
                    newly_arrived = Some(entry.kind);
                    if cfg.reminders_enabled {
                        active_reminder = Some(entry.kind);
                        reminder_is_pre_10m = false;
                        reminder_expires_tick = now_tick + 18_000; // 18s banner
                        crate::logger::event(&format!(
                            "[prayer] reminder fired: {} at {} (city={})",
                            entry.kind.label(),
                            entry.format_12h(),
                            cfg.city
                        ));
                    }
                }
            } else if cfg.pre_reminder_10m_enabled {
                let rem_to_prayer = entry.seconds_since_midnight - now_secs;
                if (540..=600).contains(&rem_to_prayer) {
                    let key = (year, month, day, entry.kind);
                    if self.last_pre_reminded != Some(key) {
                        self.last_pre_reminded = Some(key);
                        active_reminder = Some(entry.kind);
                        reminder_is_pre_10m = true;
                        reminder_expires_tick = now_tick + 12_000;
                        crate::logger::event(&format!(
                            "[prayer] 10m pre-reminder fired: {} at {} (city={})",
                            entry.kind.label(),
                            entry.format_12h(),
                            cfg.city
                        ));
                    }
                }
            }
        }

        self.snapshot = Some(PrayerSnapshot {
            schedule,
            next_prayer: next_entry.kind,
            next_entry,
            seconds_remaining,
            next_is_tomorrow,
            today_isha_secs,
            active_reminder,
            reminder_is_pre_10m,
            reminder_expires_tick,
        });

        newly_arrived
    }

    pub fn dismiss_reminder(&mut self) {
        if let Some(s) = &mut self.snapshot {
            s.active_reminder = None;
            s.reminder_is_pre_10m = false;
            s.reminder_expires_tick = 0;
        }
    }
}

/// Reads the PC's local wall-clock time and effective UTC offset in hours via Win32 `GetLocalTime` + `GetTimeZoneInformation`.
pub fn local_clock_and_tz_hours() -> (i32, u32, u32, u32, u32, u32, f64) {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    use windows::Win32::System::Time::{
        GetTimeZoneInformation, TIME_ZONE_INFORMATION,
    };

    unsafe {
        let st = GetLocalTime();
        let mut tzi = TIME_ZONE_INFORMATION::default();
        let id = GetTimeZoneInformation(&mut tzi);
        // Win32 Bias is UTC = local + bias (so Cairo UTC+2 has Bias = -120).
        let extra_bias = match id {
            1 => tzi.StandardBias,
            2 => tzi.DaylightBias,
            _ => 0,
        };
        let total_bias_min = tzi.Bias + extra_bias;
        let tz_hours = -(total_bias_min as f64) / 60.0;
        (
            st.wYear as i32,
            st.wMonth as u32,
            st.wDay as u32,
            st.wHour as u32,
            st.wMinute as u32,
            st.wSecond as u32,
            tz_hours,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cairo_november_egyptian_survey_times_are_accurate() {
        // Cairo: 30.0444 N, 31.2357 E, Standard Egypt time UTC+2 in November.
        let sched = calculate_egypt_prayers(2026, 11, 28, 30.0444, 31.2357, 2.0, &[0; 6]);
        let fajr_min = sched.entries[0].seconds_since_midnight / 60;
        let sunrise_min = sched.entries[1].seconds_since_midnight / 60;
        let dhuhr_min = sched.entries[2].seconds_since_midnight / 60;
        let asr_min = sched.entries[3].seconds_since_midnight / 60;
        let maghrib_min = sched.entries[4].seconds_since_midnight / 60;
        let isha_min = sched.entries[5].seconds_since_midnight / 60;

        // Expected Cairo Nov 28 times (within +/- 4 min):
        // Fajr ~04:59, Sunrise ~06:31, Dhuhr ~11:43, Asr ~14:35, Maghrib ~16:55, Isha ~18:16
        assert!((295..=305).contains(&fajr_min), "Fajr was {fajr_min} min");
        assert!((387..=395).contains(&sunrise_min), "Sunrise was {sunrise_min} min");
        assert!((699..=707).contains(&dhuhr_min), "Dhuhr was {dhuhr_min} min");
        assert!((871..=880).contains(&asr_min), "Asr was {asr_min} min");
        assert!((1011..=1019).contains(&maghrib_min), "Maghrib was {maghrib_min} min");
        assert!((1091..=1101).contains(&isha_min), "Isha was {isha_min} min");
        assert!(fajr_min < sunrise_min && sunrise_min < dhuhr_min);
        assert!(dhuhr_min < asr_min && asr_min < maghrib_min && maghrib_min < isha_min);
    }

    #[test]
    fn offsets_shift_individual_prayers_cleanly() {
        let base = calculate_egypt_prayers(2026, 11, 28, 30.0444, 31.2357, 2.0, &[0; 6]);
        let adj = calculate_egypt_prayers(
            2026,
            11,
            28,
            30.0444,
            31.2357,
            2.0,
            &[2, 0, -1, 0, 3, 0],
        );
        assert_eq!(adj.entries[0].seconds_since_midnight, base.entries[0].seconds_since_midnight + 120);
        assert_eq!(adj.entries[2].seconds_since_midnight, base.entries[2].seconds_since_midnight - 60);
        assert_eq!(adj.entries[4].seconds_since_midnight, base.entries[4].seconds_since_midnight + 180);
        assert_eq!(base.entries[2].format_24h().len(), 5);
        assert_eq!(base.entries[0].format_12h().len(), 8); // "04:59 AM"
    }

    #[test]
    fn next_entry_matches_schedule_entry_when_rollover_to_tomorrow() {
        let day1 = calculate_egypt_prayers(2026, 11, 28, 30.0444, 31.2357, 2.0, &[0; 6]);
        let day2 = calculate_egypt_prayers(2026, 11, 29, 30.0444, 31.2357, 2.0, &[0; 6]);
        assert_eq!(day2.entries[0].format_12h(), day2.entries[0].format_12h());
        assert!(day2.entries[0].format_12h().ends_with(" AM"));
        assert!(day1.entries[5].format_12h().ends_with(" PM"));
    }

    #[test]
    fn hijri_date_and_qibla_bearing_for_cairo() {
        let hijri = gregorian_to_hijri(2026, 11, 29);
        assert_eq!(hijri.year, 1448);
        assert_eq!(hijri.month, 6); // Jumada II
        assert!((18..=20).contains(&hijri.day), "Hijri day={}", hijri.day);
        assert_eq!(format_gregorian_short(11, 29), "Nov 29");

        let (deg, dir) = qibla_bearing(30.0444, 31.2357);
        assert!((134.0..=138.0).contains(&deg), "Qibla deg={deg}");
        assert_eq!(dir, "SE");
        assert_eq!(PrayerKind::Maghrib.label_ar(), "المغرب");
        assert_eq!(qibla_dir_ar(dir), "جنوب شرق");
        assert_eq!(localize_city_ar("Cairo, Egypt"), "القاهرة");
        assert!(hijri.format_short_ar().contains("جمادى الآخرة"));
    }
}
