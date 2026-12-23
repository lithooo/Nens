//! Live Ticker Widget — Optional Currencies (FX), Crypto, Stocks & Live Sports feed.
//! Zero background network traffic when `WidgetId::LiveTicker` is disabled.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW};

use crate::config::{AppConfig, LiveTickerMode, WidgetId};
use crate::logger;
use crate::widgets::gemini::winhttp_request_bytes_with_stop;

pub const WM_APP_LIVE_TICKER_UPDATED: u32 = 0x8000 + 94;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SportsMatchState {
    Live,
    Upcoming,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SportsMatchInfo {
    pub competition: String,
    pub home_name: String,
    pub home_abbr: String,
    pub home_color: [u8; 3],
    pub home_score: Option<String>,
    pub away_name: String,
    pub away_abbr: String,
    pub away_color: [u8; 3],
    pub away_score: Option<String>,
    pub status_label: String,
    pub kickoff_local: String,
    pub state: SportsMatchState,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TickerItem {
    pub symbol: String,
    pub primary: String,
    pub secondary: String,
    pub change_pct: Option<f32>,
    pub is_live: bool,
    pub sports: Option<SportsMatchInfo>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveTickerSnapshot {
    pub mode: LiveTickerMode,
    pub items: Vec<TickerItem>,
    pub updated_epoch_secs: u64,
    pub stale: bool,
    pub offline_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LiveTickerQuery {
    pub enabled: bool,
    pub mode: LiveTickerMode,
    pub fx_pairs: String,
    pub crypto: String,
    pub stocks: String,
    pub sports: String,
}

impl LiveTickerQuery {
    #[must_use]
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self {
            enabled: is_live_ticker_polling_allowed(cfg),
            mode: cfg.live_ticker_mode,
            fx_pairs: cfg.live_ticker_fx_pairs.clone(),
            crypto: cfg.live_ticker_crypto.clone(),
            stocks: cfg.live_ticker_stocks.clone(),
            sports: cfg.live_ticker_sports.clone(),
        }
    }
}

/// Strictly enforces "Off Switch = Off": returns `true` only when `WidgetId::LiveTicker` is enabled.
#[must_use]
pub fn is_live_ticker_polling_allowed(cfg: &AppConfig) -> bool {
    cfg.widget_slot(WidgetId::LiveTicker).enabled
}

static LIVE_TICKER_MAILBOX: OnceLock<Mutex<Option<LiveTickerSnapshot>>> = OnceLock::new();
static LIVE_TICKER_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

fn mailbox() -> &'static Mutex<Option<LiveTickerSnapshot>> {
    LIVE_TICKER_MAILBOX.get_or_init(|| Mutex::new(None))
}

pub fn take_live_ticker_update() -> Option<LiveTickerSnapshot> {
    mailbox().lock().ok().and_then(|mut g| g.take())
}

fn epoch_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn winhttp_get_json(host: &str, path: &str) -> Result<String, String> {
    let hdr = "Accept: application/json\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36\r\n";
    let (status, _ct, bytes) =
        winhttp_request_bytes_with_stop("GET", host, path, hdr, &[], 7_500, None)?;
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    String::from_utf8(bytes).map_err(|e| format!("UTF-8 error: {e}"))
}

#[must_use]
pub fn parse_fx_pairs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for tok in raw.split([',', ';', '\n']) {
        let clean = tok.trim().to_ascii_uppercase();
        if clean.is_empty() {
            continue;
        }
        let mut parts = clean.split(['/', '-', ' ']).filter(|s| !s.is_empty());
        let Some(base) = parts.next() else { continue };
        let quote = parts.next().unwrap_or("EGP");
        let base_c: String = base.chars().filter(|c| c.is_ascii_alphabetic()).take(4).collect();
        let quote_c: String = quote.chars().filter(|c| c.is_ascii_alphabetic()).take(4).collect();
        if base_c.len() == 3 && quote_c.len() == 3 && base_c != quote_c {
            out.push((base_c, quote_c));
        }
    }
    if out.is_empty() {
        out.push(("USD".into(), "EGP".into()));
        out.push(("EUR".into(), "EGP".into()));
    }
    out.truncate(8);
    out
}

#[must_use]
pub fn map_crypto_symbol_to_coingecko_id(sym: &str) -> String {
    match sym.trim().to_ascii_uppercase().as_str() {
        "BTC" | "XBT" => "bitcoin".into(),
        "ETH" => "ethereum".into(),
        "SOL" => "solana".into(),
        "BNB" => "binancecoin".into(),
        "XRP" => "ripple".into(),
        "DOGE" => "dogecoin".into(),
        "ADA" => "cardano".into(),
        "TON" => "the-open-network".into(),
        "AVAX" => "avalanche-2".into(),
        "LINK" => "chainlink".into(),
        "DOT" => "polkadot".into(),
        "LTC" => "litecoin".into(),
        "USDT" => "tether".into(),
        "USDC" => "usd-coin".into(),
        other => other.to_ascii_lowercase(),
    }
}

#[must_use]
pub fn parse_crypto_symbols(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for tok in raw.split([',', ';', '\n']) {
        let sym = tok.trim().to_ascii_uppercase();
        if sym.is_empty() {
            continue;
        }
        let clean_sym: String = sym
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(16)
            .collect();
        if !clean_sym.is_empty() {
            let id = map_crypto_symbol_to_coingecko_id(&clean_sym);
            if !out.iter().any(|(_, existing): &(String, String)| existing == &id) {
                out.push((clean_sym, id));
            }
        }
    }
    if out.is_empty() {
        out.push(("BTC".into(), "bitcoin".into()));
        out.push(("ETH".into(), "ethereum".into()));
    }
    out.truncate(8);
    out
}

#[must_use]
pub fn parse_stock_tickers(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tok in raw.split([',', ';', '\n']) {
        let clean: String = tok
            .trim()
            .to_ascii_uppercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '^' | '='))
            .take(12)
            .collect();
        if !clean.is_empty() && !out.iter().any(|s| s == &clean) {
            out.push(clean);
        }
    }
    if out.is_empty() {
        out.push("NVDA".into());
        out.push("AAPL".into());
    }
    out.truncate(6);
    out
}

#[must_use]
pub fn parse_sports_keywords(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tok in raw.split([',', ';', '\n']) {
        let clean = tok.trim().to_string();
        if !clean.is_empty() && !out.iter().any(|s: &String| s.eq_ignore_ascii_case(&clean)) {
            out.push(clean);
        }
    }
    if out.is_empty() {
        out.push("Real Madrid".into());
        out.push("Liverpool".into());
        out.push("Al Ahly".into());
    }
    out.truncate(8);
    out
}

/// Parses `open.er-api.com` (`{"rates":{"EGP":49.2,...}}`) or `frankfurter.app` FX JSON.
#[must_use]
pub fn parse_fx_json(base: &str, targets: &[String], body: &str) -> Vec<TickerItem> {
    let Ok(val) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(rates) = val.get("rates").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let base_u = base.trim().to_ascii_uppercase();
    let mut items = Vec::new();
    for t in targets {
        let tu = t.trim().to_ascii_uppercase();
        if let Some(rate) = rates.get(&tu).and_then(|v| v.as_f64()) {
            let formatted = if rate >= 100.0 {
                format!("{rate:.1}")
            } else if rate >= 10.0 {
                format!("{rate:.2}")
            } else {
                format!("{rate:.4}")
            };
            items.push(TickerItem {
                symbol: format!("{base_u}/{tu}"),
                primary: formatted,
                secondary: format!("1 {base_u} = {tu}"),
                change_pct: None,
                is_live: false,
                sports: None,
            });
        }
    }
    items
}

/// Parses CoinGecko `/api/v3/simple/price?ids=...&vs_currencies=usd&include_24hr_change=true` JSON.
#[must_use]
pub fn parse_coingecko_json(symbols: &[(String, String)], body: &str) -> Vec<TickerItem> {
    let Ok(val) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(obj) = val.as_object() else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for (sym, id) in symbols {
        let Some(entry) = obj.get(id).and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(usd) = entry.get("usd").and_then(|v| v.as_f64()) else {
            continue;
        };
        let chg = entry
            .get("usd_24h_change")
            .and_then(|v| v.as_f64())
            .map(|c| c as f32);
        let primary = if usd >= 1000.0 {
            format!("${usd:.0}")
        } else if usd >= 1.0 {
            format!("${usd:.2}")
        } else {
            format!("${usd:.4}")
        };
        let secondary = chg
            .map(|c| format!("{:+.1}%", c))
            .unwrap_or_else(|| "USD".into());
        items.push(TickerItem {
            symbol: sym.clone(),
            primary,
            secondary,
            change_pct: chg,
            is_live: false,
            sports: None,
        });
    }
    items
}

/// Parses Yahoo Finance `/v8/finance/chart/{TICKER}` JSON.
#[must_use]
pub fn parse_yahoo_stocks_json(ticker: &str, body: &str) -> Option<TickerItem> {
    let val: Value = serde_json::from_str(body).ok()?;
    let meta = val
        .get("chart")?
        .get("result")?
        .as_array()?
        .first()?
        .get("meta")?;
    let price = meta.get("regularMarketPrice")?.as_f64()?;
    let prev = meta
        .get("chartPreviousClose")
        .or_else(|| meta.get("previousClose"))
        .and_then(|v| v.as_f64())
        .filter(|&p| p > 0.0);
    let chg_pct = prev.map(|p| (((price - p) / p) * 100.0) as f32);
    let primary = if price >= 1000.0 {
        format!("${price:.1}")
    } else {
        format!("${price:.2}")
    };
    let secondary = chg_pct
        .map(|c| format!("{:+.2}%", c))
        .unwrap_or_else(|| "Spot".into());
    Some(TickerItem {
        symbol: ticker.trim().to_ascii_uppercase(),
        primary,
        secondary,
        change_pct: chg_pct,
        is_live: false,
        sports: None,
    })
}

#[must_use]
pub fn normalize_sports_token(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Expands common club/league aliases so "Al Ahly", "Ahly", "Al-Ahly", "Man City", etc. match reliably.
#[must_use]
pub fn canonical_sports_aliases(keyword: &str) -> Vec<String> {
    let norm = normalize_sports_token(keyword);
    if norm.is_empty() {
        return Vec::new();
    }
    let compact = norm.replace(' ', "");
    let mut aliases = vec![norm.clone()];
    if compact != norm {
        aliases.push(compact.clone());
    }
    let extra: &[&str] = match compact.as_str() {
        "alahly" | "ahly" | "alahlysc" | "alahlycairo" => &["al ahly", "ahly", "ahl", "al ahly sc"],
        "zamalek" | "elzamalek" | "zamaleksc" => &["zamalek", "zam", "zamalek sc"],
        "pyramids" | "pyramidsfc" => &["pyramids", "pyr", "pyramids fc"],
        "realmadrid" | "real" | "madrid" => &["real madrid", "rma", "r. madrid"],
        "barcelona" | "barca" | "fcb" => &["barcelona", "barca", "bar", "fc barcelona"],
        "liverpool" | "lfc" => &["liverpool", "liv", "liverpool fc"],
        "mancity" | "manchestercity" | "city" => &["manchester city", "man city", "mci"],
        "manutd" | "manunited" | "manchesterunited" => &["manchester united", "man united", "man utd", "mun"],
        "arsenal" | "afc" => &["arsenal", "ars", "arsenal fc"],
        "chelsea" | "cfc" => &["chelsea", "che", "chelsea fc"],
        "bayern" | "bayernmunich" | "fcbayern" => &["bayern munich", "bayern", "fcb"],
        "psg" | "parissaintgermain" => &["paris saint germain", "paris saint-germain", "psg"],
        "egypt" | "egy" | "egyptian" | "egyptianleague" | "epl" => &["egy", "egypt", "premier league"],
        _ => &[],
    };
    for e in extra {
        let en = normalize_sports_token(e);
        if !aliases.iter().any(|a| a == &en) {
            aliases.push(en);
        }
    }
    aliases
}

/// Maps well-known Egyptian, African, and European football clubs to their public ESPN soccer team ID.
#[must_use]
pub fn known_espn_soccer_team_id(keyword: &str) -> Option<&'static str> {
    let compact = normalize_sports_token(keyword).replace(' ', "");
    match compact.as_str() {
        "alahly" | "ahly" | "alahlysc" | "alahlycairo" | "ahl" => Some("10207"),
        "zamalek" | "elzamalek" | "zamaleksc" | "zam" => Some("8392"),
        "pyramids" | "pyramidsfc" | "pyr" => Some("20220"),
        "realmadrid" | "rma" => Some("86"),
        "barcelona" | "barca" | "bar" | "fcbarcelona" => Some("83"),
        "liverpool" | "lfc" | "liv" => Some("364"),
        "mancity" | "manchestercity" | "mci" => Some("382"),
        "arsenal" | "ars" => Some("359"),
        "chelsea" | "che" => Some("363"),
        "manutd" | "manunited" | "manchesterunited" | "mun" => Some("360"),
        "bayern" | "bayernmunich" | "fcbayern" => Some("132"),
        "psg" | "parissaintgermain" => Some("160"),
        _ => None,
    }
}

fn parse_espn_hex_color(s: Option<&str>) -> Option<[u8; 3]> {
    let raw = s?.trim().trim_start_matches('#');
    if raw.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
    let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
    let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
    // Ignore near-black colors that vanish on pure #000000 OLED backgrounds.
    if (r as u16 + g as u16 + b as u16) < 90 {
        return None;
    }
    Some([r, g, b])
}

/// Resolves a high-contrast club crest primary color for OLED badges.
#[must_use]
pub fn resolve_club_primary_color(
    name: &str,
    abbr: &str,
    espn_color: Option<&str>,
    espn_alt: Option<&str>,
) -> [u8; 3] {
    let n = normalize_sports_token(name);
    let a = abbr.trim().to_ascii_lowercase();
    if n.contains("ahly") || a == "ahl" {
        return [200, 16, 46]; // Al Ahly crimson #C8102E
    }
    if n.contains("zamalek") || a == "zam" {
        return [238, 238, 244]; // Zamalek crisp white
    }
    if n.contains("pyramids") || a == "pyr" {
        return [56, 189, 248]; // Pyramids sky blue
    }
    if n.contains("real madrid") || a == "rma" {
        return [242, 218, 134]; // Real Madrid white/gold
    }
    if n.contains("barcelona") || a == "bar" {
        return [165, 0, 68]; // Barcelona blaugrana
    }
    if n.contains("liverpool") || a == "liv" {
        return [200, 16, 46];
    }
    if n.contains("manchester city") || n.contains("man city") || a == "mci" {
        return [108, 171, 221];
    }
    if n.contains("arsenal") || a == "ars" {
        return [239, 1, 7];
    }
    if n.contains("chelsea") || a == "che" {
        return [3, 102, 214];
    }
    if n.contains("manchester united") || n.contains("man united") || a == "mun" {
        return [218, 41, 28];
    }
    if n.contains("paris saint") || a == "psg" {
        return [37, 99, 235];
    }
    if n.contains("bayern") {
        return [220, 5, 45];
    }
    if let Some(c) = parse_espn_hex_color(espn_color).or_else(|| parse_espn_hex_color(espn_alt)) {
        return c;
    }
    const FALLBACKS: [[u8; 3]; 6] = [
        [59, 130, 246],
        [16, 185, 129],
        [245, 158, 11],
        [239, 68, 68],
        [139, 92, 246],
        [14, 165, 233],
    ];
    let hash: usize = name
        .bytes()
        .chain(abbr.bytes())
        .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    FALLBACKS[hash % FALLBACKS.len()]
}

fn current_local_tz_offset_mins() -> i32 {
    let (_, _, _, _, _, _, tz_hours) = crate::widgets::prayer::local_clock_and_tz_hours();
    (tz_hours * 60.0).round() as i32
}

/// Converts an ESPN UTC ISO-8601 kickoff timestamp (e.g. `"2026-12-23T18:00Z"`) into `"HH:MM"` local time.
#[must_use]
pub fn format_espn_kickoff_local(date_str: &str, tz_offset_mins: i32) -> String {
    if let Some(t_pos) = date_str.find('T') {
        let rest = &date_str[t_pos + 1..];
        if rest.len() >= 5 {
            if let (Ok(hh), Ok(mm)) = (rest[..2].parse::<i32>(), rest[3..5].parse::<i32>()) {
                let total = (hh * 60 + mm + tz_offset_mins).rem_euclid(1440);
                return format!("{:02}:{:02}", total / 60, total % 60);
            }
        }
    }
    "TBD".into()
}

fn compact_sports_status(state: SportsMatchState, short_detail: &str, display_clock: &str) -> String {
    let sd = short_detail.trim();
    let up = sd.to_ascii_uppercase();
    match state {
        SportsMatchState::Live => {
            if up.contains("HT") || up.contains("HALF") {
                "HT".into()
            } else if !display_clock.trim().is_empty() {
                let dc = display_clock.trim();
                if dc.ends_with('\'') { dc.to_string() } else { format!("{dc}'") }
            } else if !sd.is_empty() && sd.len() <= 8 {
                sd.to_string()
            } else {
                "LIVE".into()
            }
        }
        SportsMatchState::Finished => {
            if up.contains("PEN") {
                "PEN".into()
            } else if up.contains("AET") {
                "AET".into()
            } else {
                "FT".into()
            }
        }
        SportsMatchState::Upcoming => "UP".into(),
    }
}

fn compact_club_abbr(raw_abbr: &str, disp_name: &str) -> String {
    let a = raw_abbr.trim().to_ascii_uppercase();
    if !a.is_empty() && a.len() <= 3 {
        return a;
    }
    let clean: String = if !a.is_empty() { a } else { disp_name.to_ascii_uppercase() }
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(3)
        .collect();
    if clean.is_empty() { "CLB".into() } else { clean }
}

fn extract_espn_score(c: &Value) -> Option<String> {
    let score_val = c.get("score")?;
    if let Some(s) = score_val.as_str() {
        let t = s.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Some(dv) = score_val.get("displayValue").and_then(|v| v.as_str()) {
        let t = dv.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    if let Some(n) = score_val.as_f64() {
        return Some(format!("{n:.0}"));
    }
    None
}

fn parse_espn_event_to_ticker_item(
    ev: &Value,
    default_league: &str,
    tz_offset_mins: i32,
) -> Option<(TickerItem, String)> {
    let ev_name = ev
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let comp_label = ev
        .get("league")
        .and_then(|l| l.get("name").or_else(|| l.get("abbreviation")))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_league)
        .trim()
        .to_string();
    let comp = ev.get("competitions")?.as_array()?.first()?;
    let competitors = comp.get("competitors")?.as_array()?;
    if competitors.is_empty() {
        return None;
    }

    struct Side {
        name: String,
        abbr: String,
        color: [u8; 3],
        score: Option<String>,
    }
    let mut home_opt: Option<Side> = None;
    let mut away_opt: Option<Side> = None;
    let mut haystack = normalize_sports_token(ev_name);
    haystack.push(' ');
    haystack.push_str(&normalize_sports_token(&comp_label));

    for c in competitors {
        let team = c.get("team");
        let disp = team
            .and_then(|t| {
                t.get("shortDisplayName")
                    .or_else(|| t.get("displayName"))
                    .or_else(|| t.get("name"))
            })
            .and_then(|v| v.as_str())
            .unwrap_or("Club");
        let full_disp = team
            .and_then(|t| t.get("displayName"))
            .and_then(|v| v.as_str())
            .unwrap_or(disp);
        let raw_abbr = team
            .and_then(|t| t.get("abbreviation"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let abbr = compact_club_abbr(raw_abbr, disp);
        let espn_col = team.and_then(|t| t.get("color")).and_then(|v| v.as_str());
        let espn_alt = team.and_then(|t| t.get("alternateColor")).and_then(|v| v.as_str());
        let color = resolve_club_primary_color(full_disp, &abbr, espn_col, espn_alt);
        let score = extract_espn_score(c);
        let ha = c.get("homeAway").and_then(|v| v.as_str()).unwrap_or("");

        haystack.push(' ');
        haystack.push_str(&normalize_sports_token(full_disp));
        haystack.push(' ');
        haystack.push_str(&normalize_sports_token(&abbr));

        let side = Side {
            name: disp.trim().to_string(),
            abbr,
            color,
            score,
        };
        if ha.eq_ignore_ascii_case("home") && home_opt.is_none() {
            home_opt = Some(side);
        } else if ha.eq_ignore_ascii_case("away") && away_opt.is_none() {
            away_opt = Some(side);
        } else if home_opt.is_none() {
            home_opt = Some(side);
        } else if away_opt.is_none() {
            away_opt = Some(side);
        }
    }

    let home = home_opt.unwrap_or(Side {
        name: "Home".into(),
        abbr: "HOM".into(),
        color: [59, 130, 246],
        score: None,
    });
    let away = away_opt.unwrap_or(Side {
        name: "Away".into(),
        abbr: "AWY".into(),
        color: [148, 163, 184],
        score: None,
    });

    let status_obj = ev
        .get("status")
        .or_else(|| comp.get("status"));
    let status_type = status_obj.and_then(|s| s.get("type"));
    let state_str = status_type
        .and_then(|t| t.get("state"))
        .and_then(|v| v.as_str())
        .unwrap_or("pre");
    let short_detail = status_type
        .and_then(|t| t.get("shortDetail"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let display_clock = status_obj
        .and_then(|s| s.get("displayClock"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let match_state = if state_str.eq_ignore_ascii_case("in") {
        SportsMatchState::Live
    } else if state_str.eq_ignore_ascii_case("post") {
        SportsMatchState::Finished
    } else {
        SportsMatchState::Upcoming
    };

    let date_s = ev.get("date").and_then(|v| v.as_str()).unwrap_or("");
    let kickoff_local = format_espn_kickoff_local(date_s, tz_offset_mins);
    let status_label = compact_sports_status(match_state, short_detail, display_clock);

    let (primary, secondary) = match match_state {
        SportsMatchState::Live | SportsMatchState::Finished => {
            let hs = home.score.as_deref().unwrap_or("0");
            let aws = away.score.as_deref().unwrap_or("0");
            (format!("{hs}-{aws}"), status_label.clone())
        }
        SportsMatchState::Upcoming => (kickoff_local.clone(), "Sched".into()),
    };

    let symbol = format!("{} vs {}", home.abbr, away.abbr);
    let is_live = match_state == SportsMatchState::Live;
    let info = SportsMatchInfo {
        competition: if comp_label.is_empty() { "Football".into() } else { comp_label },
        home_name: home.name,
        home_abbr: home.abbr,
        home_color: home.color,
        home_score: home.score,
        away_name: away.name,
        away_abbr: away.abbr,
        away_color: away.color,
        away_score: away.score,
        status_label,
        kickoff_local,
        state: match_state,
    };

    Some((
        TickerItem {
            symbol,
            primary,
            secondary,
            change_pct: None,
            is_live,
            sports: Some(info),
        },
        haystack,
    ))
}

fn haystack_matches_keyword(haystack: &str, keyword: &str) -> bool {
    let aliases = canonical_sports_aliases(keyword);
    aliases.iter().any(|a| haystack.contains(a.as_str()))
}

/// Parses ESPN public scoreboard JSON (`events[]` -> `competitions[0].competitors[]`)
/// with alias-aware team matching (`"Al Ahly"`, `"Al-Ahly"`, `"Ahly"`, etc.).
#[cfg(test)]
#[must_use]
pub fn parse_espn_sports_json(keywords: &[String], body: &str) -> Vec<TickerItem> {
    parse_espn_sports_json_with_tz(keywords, body, current_local_tz_offset_mins())
}

#[must_use]
pub fn parse_espn_sports_json_with_tz(
    keywords: &[String],
    body: &str,
    tz_offset_mins: i32,
) -> Vec<TickerItem> {
    let Ok(val) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let league_disp = val
        .get("leagues")
        .and_then(|l| l.as_array())
        .and_then(|a| a.first())
        .and_then(|l| l.get("name").or_else(|| l.get("abbreviation")))
        .and_then(|v| v.as_str())
        .unwrap_or("Football");
    let league_norm = normalize_sports_token(league_disp);
    let Some(events) = val.get("events").and_then(|e| e.as_array()) else {
        return Vec::new();
    };

    let league_matched = !league_norm.is_empty()
        && keywords.iter().any(|k| {
            canonical_sports_aliases(k)
                .iter()
                .any(|a| a.len() >= 3 && (league_norm.contains(a.as_str()) || a.contains(&league_norm)))
        });

    let mut out = Vec::new();
    for ev in events {
        let Some((item, haystack)) = parse_espn_event_to_ticker_item(ev, league_disp, tz_offset_mins)
        else {
            continue;
        };
        let matches_kw = keywords.is_empty()
            || league_matched
            || keywords.iter().any(|k| haystack_matches_keyword(&haystack, k));
        if matches_kw {
            out.push(item);
        }
    }
    out
}

/// Parses ESPN team schedule JSON (`/teams/{id}/schedule`) and picks the best match:
/// Live > Earliest Upcoming > Most Recent Finished.
#[must_use]
pub fn parse_espn_team_schedule_json(body: &str, tz_offset_mins: i32) -> Option<TickerItem> {
    let val: Value = serde_json::from_str(body).ok()?;
    let default_league = val
        .get("season")
        .and_then(|s| s.get("displayName").or_else(|| s.get("name")))
        .and_then(|v| v.as_str())
        .unwrap_or("Football");
    let events = val.get("events")?.as_array()?;

    let mut live_opt: Option<TickerItem> = None;
    let mut upcoming: Vec<(String, TickerItem)> = Vec::new();
    let mut finished: Vec<(String, TickerItem)> = Vec::new();

    for ev in events {
        let date_key = ev.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some((item, _)) = parse_espn_event_to_ticker_item(ev, default_league, tz_offset_mins)
        else {
            continue;
        };
        let state = item
            .sports
            .as_ref()
            .map(|s| s.state)
            .unwrap_or(SportsMatchState::Upcoming);
        match state {
            SportsMatchState::Live => {
                live_opt = Some(item);
                break;
            }
            SportsMatchState::Upcoming => upcoming.push((date_key, item)),
            SportsMatchState::Finished => finished.push((date_key, item)),
        }
    }

    if let Some(live) = live_opt {
        return Some(live);
    }
    if !upcoming.is_empty() {
        upcoming.sort_by(|a, b| a.0.cmp(&b.0));
        return upcoming.into_iter().next().map(|(_, it)| it);
    }
    if !finished.is_empty() {
        finished.sort_by(|a, b| b.0.cmp(&a.0));
        return finished.into_iter().next().map(|(_, it)| it);
    }
    None
}

fn fetch_live_ticker_blocking(query: &LiveTickerQuery) -> Result<LiveTickerSnapshot, String> {
    let mut items = Vec::new();
    match query.mode {
        LiveTickerMode::Currencies => {
            let pairs = parse_fx_pairs(&query.fx_pairs);
            let mut by_base: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (b, q) in pairs {
                by_base.entry(b).or_default().push(q);
            }
            let mut last_err = None;
            for (base, targets) in by_base {
                let path = format!("/v6/latest/{base}");
                match winhttp_get_json("open.er-api.com", &path) {
                    Ok(body) => {
                        let parsed = parse_fx_json(&base, &targets, &body);
                        items.extend(parsed);
                    }
                    Err(e) => {
                        let to_list = targets.join(",");
                        let fb_path = format!("/latest?from={base}&to={to_list}");
                        match winhttp_get_json("api.frankfurter.app", &fb_path) {
                            Ok(body) => items.extend(parse_fx_json(&base, &targets, &body)),
                            Err(e2) => last_err = Some(format!("{e} / {e2}")),
                        }
                    }
                }
            }
            if items.is_empty() {
                return Err(last_err.unwrap_or_else(|| "No FX rates returned".into()));
            }
        }
        LiveTickerMode::Crypto => {
            let syms = parse_crypto_symbols(&query.crypto);
            let ids: Vec<String> = syms.iter().map(|(_, id)| id.clone()).collect();
            let path = format!(
                "/api/v3/simple/price?ids={}&vs_currencies=usd&include_24hr_change=true",
                ids.join(",")
            );
            let body = winhttp_get_json("api.coingecko.com", &path)?;
            items = parse_coingecko_json(&syms, &body);
            if items.is_empty() {
                return Err("No crypto quotes matched".into());
            }
        }
        LiveTickerMode::Stocks => {
            let tickers = parse_stock_tickers(&query.stocks);
            let mut last_err = None;
            for sym in tickers {
                let path = format!("/v8/finance/chart/{sym}?interval=1d&range=2d");
                match winhttp_get_json("query1.finance.yahoo.com", &path) {
                    Ok(body) => {
                        if let Some(it) = parse_yahoo_stocks_json(&sym, &body) {
                            items.push(it);
                        }
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if items.is_empty() {
                return Err(last_err.unwrap_or_else(|| "No stock quotes returned".into()));
            }
        }
        LiveTickerMode::Sports => {
            let keywords = parse_sports_keywords(&query.sports);
            let tz_mins = current_local_tz_offset_mins();
            let endpoints = [
                "/apis/site/v2/sports/soccer/egy.1/scoreboard",
                "/apis/site/v2/sports/soccer/caf.champions/scoreboard",
                "/apis/site/v2/sports/soccer/eng.1/scoreboard",
                "/apis/site/v2/sports/soccer/esp.1/scoreboard",
                "/apis/site/v2/sports/soccer/uefa.champions/scoreboard",
            ];
            let mut any_ok = false;
            let mut last_err = None;
            let mut unmatched_featured: Vec<TickerItem> = Vec::new();
            let mut matched_kw = vec![false; keywords.len()];

            for path in endpoints {
                match winhttp_get_json("site.web.api.espn.com", path) {
                    Ok(body) => {
                        any_ok = true;
                        let all_events = parse_espn_sports_json_with_tz(&[], &body, tz_mins);
                        for it in &all_events {
                            if unmatched_featured.len() < 8
                                && !unmatched_featured.iter().any(|e| e.symbol == it.symbol)
                            {
                                unmatched_featured.push(it.clone());
                            }
                        }
                        for (ki, kw) in keywords.iter().enumerate() {
                            let hits = parse_espn_sports_json_with_tz(
                                std::slice::from_ref(kw),
                                &body,
                                tz_mins,
                            );
                            if !hits.is_empty() {
                                matched_kw[ki] = true;
                                for it in hits {
                                    if !items.iter().any(|e: &TickerItem| e.symbol == it.symbol) {
                                        items.push(it);
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => last_err = Some(e),
                }
            }

            // Fallback: fetch ESPN team schedule for favorite clubs (e.g. Al Ahly, Zamalek, Real Madrid)
            // when the daily scoreboard didn't carry a match for them.
            for (ki, kw) in keywords.iter().enumerate() {
                if matched_kw[ki] {
                    continue;
                }
                if let Some(tid) = known_espn_soccer_team_id(kw) {
                    let sched_path =
                        format!("/apis/site/v2/sports/soccer/all/teams/{tid}/schedule");
                    match winhttp_get_json("site.web.api.espn.com", &sched_path) {
                        Ok(body) => {
                            any_ok = true;
                            if let Some(it) = parse_espn_team_schedule_json(&body, tz_mins) {
                                if !items.iter().any(|e: &TickerItem| e.symbol == it.symbol) {
                                    items.push(it);
                                }
                            }
                        }
                        Err(e) => last_err = Some(e),
                    }
                }
            }

            if items.is_empty() && any_ok {
                items = unmatched_featured;
            }
            if !any_ok && items.is_empty() {
                return Err(last_err.unwrap_or_else(|| "Sports feed unavailable".into()));
            }
            items.sort_by_key(|it| match it.sports.as_ref().map(|s| s.state) {
                Some(SportsMatchState::Live) => 0u8,
                Some(SportsMatchState::Upcoming) => 1u8,
                Some(SportsMatchState::Finished) => 2u8,
                None => 3u8,
            });
            items.truncate(8);
        }
    }

    Ok(LiveTickerSnapshot {
        mode: query.mode,
        items,
        updated_epoch_secs: epoch_secs_now(),
        stale: false,
        offline_error: None,
    })
}

pub fn spawn_live_ticker_fetch(
    hwnd_raw: usize,
    query: LiveTickerQuery,
    prev_cache: Option<LiveTickerSnapshot>,
) {
    // Hard gate: zero network traffic when LiveTicker is disabled!
    if !query.enabled {
        return;
    }
    if LIVE_TICKER_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    std::thread::Builder::new()
        .name("LiveTicker".into())
        .spawn(move || {
            let snap = match fetch_live_ticker_blocking(&query) {
                Ok(s) => s,
                Err(err) => {
                    logger::warn(&format!("LiveTicker fetch failed ({:?}): {err}", query.mode));
                    if let Some(mut prev) = prev_cache.filter(|p| p.mode == query.mode && !p.items.is_empty()) {
                        prev.stale = true;
                        prev.offline_error = Some("Offline · showing cached".into());
                        prev
                    } else {
                        LiveTickerSnapshot {
                            mode: query.mode,
                            items: Vec::new(),
                            updated_epoch_secs: epoch_secs_now(),
                            stale: true,
                            offline_error: Some("Offline · check connection".into()),
                        }
                    }
                }
            };
            if let Ok(mut g) = mailbox().lock() {
                *g = Some(snap);
            }
            LIVE_TICKER_IN_FLIGHT.store(false, Ordering::Release);
            if hwnd_raw != 0 {
                let hwnd = HWND(hwnd_raw as _);
                unsafe {
                    if IsWindow(Some(hwnd)).as_bool() {
                        let _ = PostMessageW(
                            Some(hwnd),
                            WM_APP_LIVE_TICKER_UPDATED,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
        })
        .ok();
}
