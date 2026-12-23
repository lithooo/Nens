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

#[derive(Debug, Clone, PartialEq)]
pub struct TickerItem {
    pub symbol: String,
    pub primary: String,
    pub secondary: String,
    pub change_pct: Option<f32>,
    pub is_live: bool,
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
    let hdr = "Accept: application/json\r\nUser-Agent: Nens/1.5\r\n";
    let (status, _ct, bytes) =
        winhttp_request_bytes_with_stop("GET", host, path, hdr, &[], 7_000, None)?;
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
    })
}

fn format_espn_kickoff(date_str: &str) -> String {
    // Expects ISO-8601 like "2026-04-12T19:30Z" or "2026-04-12T19:30:00Z"
    if let Some(t_pos) = date_str.find('T') {
        let rest = &date_str[t_pos + 1..];
        if rest.len() >= 5 {
            return format!("{}Z", &rest[..5]);
        }
    }
    "Soon".into()
}

/// Parses ESPN public scoreboard JSON (`events[]` -> `competitions[0].competitors[]`).
#[must_use]
pub fn parse_espn_sports_json(keywords: &[String], body: &str) -> Vec<TickerItem> {
    let Ok(val) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let league_name = val
        .get("leagues")
        .and_then(|l| l.as_array())
        .and_then(|a| a.first())
        .and_then(|l| l.get("abbreviation").or_else(|| l.get("name")))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let Some(events) = val.get("events").and_then(|e| e.as_array()) else {
        return Vec::new();
    };

    let kw_lows: Vec<String> = keywords
        .iter()
        .map(|k| k.trim().to_ascii_lowercase())
        .filter(|k| !k.is_empty())
        .collect();
    let league_matched = !league_name.is_empty()
        && kw_lows
            .iter()
            .any(|k| league_name.contains(k) || k.contains(&league_name));

    let mut out = Vec::new();
    for ev in events {
        let ev_name = ev
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let ev_short = ev
            .get("shortName")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let Some(comp) = ev
            .get("competitions")
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
        else {
            continue;
        };
        let Some(competitors) = comp.get("competitors").and_then(|c| c.as_array()) else {
            continue;
        };

        let mut home_opt: Option<(&str, &str)> = None;
        let mut away_opt: Option<(&str, &str)> = None;
        let mut team_haystack = String::new();
        team_haystack.push_str(&ev_name);

        for c in competitors {
            let abbr = c
                .get("team")
                .and_then(|t| t.get("abbreviation").or_else(|| t.get("shortDisplayName")))
                .and_then(|v| v.as_str())
                .unwrap_or("TM");
            let disp = c
                .get("team")
                .and_then(|t| t.get("displayName"))
                .and_then(|v| v.as_str())
                .unwrap_or(abbr);
            let score = c.get("score").and_then(|v| v.as_str()).unwrap_or("0");
            let ha = c.get("homeAway").and_then(|v| v.as_str()).unwrap_or("");
            team_haystack.push(' ');
            team_haystack.push_str(&disp.to_ascii_lowercase());
            team_haystack.push(' ');
            team_haystack.push_str(&abbr.to_ascii_lowercase());
            if ha == "home" || home_opt.is_none() {
                if home_opt.is_none() {
                    home_opt = Some((abbr, score));
                } else {
                    away_opt = Some((abbr, score));
                }
            } else {
                away_opt = Some((abbr, score));
            }
        }

        let matches_kw = kw_lows.is_empty()
            || league_matched
            || kw_lows.iter().any(|k| team_haystack.contains(k.as_str()));
        if !matches_kw {
            continue;
        }

        let status_type = ev
            .get("status")
            .and_then(|s| s.get("type"))
            .or_else(|| comp.get("status").and_then(|s| s.get("type")));
        let state = status_type
            .and_then(|t| t.get("state"))
            .and_then(|v| v.as_str())
            .unwrap_or("pre");
        let short_detail = status_type
            .and_then(|t| t.get("shortDetail"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let (h_abbr, h_score) = home_opt.unwrap_or(("HOME", "0"));
        let (a_abbr, a_score) = away_opt.unwrap_or(("AWAY", "0"));
        let matchup = if !h_abbr.is_empty() && !a_abbr.is_empty() {
            format!("{h_abbr} vs {a_abbr}")
        } else if !ev_short.is_empty() {
            ev_short.to_string()
        } else {
            "Match".into()
        };
        let is_live = state.eq_ignore_ascii_case("in");
        let is_post = state.eq_ignore_ascii_case("post");

        let (primary, secondary) = if is_live || is_post {
            let clk = if !short_detail.is_empty() {
                short_detail.to_string()
            } else if is_live {
                "LIVE".into()
            } else {
                "FT".into()
            };
            (format!("{h_score}-{a_score}"), clk)
        } else {
            let date_s = ev.get("date").and_then(|v| v.as_str()).unwrap_or("");
            let time_lbl = if !short_detail.is_empty() && short_detail.len() <= 14 {
                short_detail.to_string()
            } else {
                format_espn_kickoff(date_s)
            };
            (time_lbl, "Sched".into())
        };

        out.push(TickerItem {
            symbol: matchup,
            primary,
            secondary,
            change_pct: None,
            is_live,
        });
    }
    out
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
            let endpoints = [
                "/apis/site/v2/sports/soccer/eng.1/scoreboard",
                "/apis/site/v2/sports/soccer/esp.1/scoreboard",
                "/apis/site/v2/sports/soccer/uefa.champions/scoreboard",
                "/apis/site/v2/sports/soccer/egy.1/scoreboard",
                "/apis/site/v2/sports/basketball/nba/scoreboard",
            ];
            let mut any_ok = false;
            let mut last_err = None;
            for path in endpoints {
                match winhttp_get_json("site.api.espn.com", path) {
                    Ok(body) => {
                        any_ok = true;
                        for it in parse_espn_sports_json(&keywords, &body) {
                            if !items.iter().any(|e: &TickerItem| e.symbol == it.symbol) {
                                items.push(it);
                            }
                        }
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !any_ok && items.is_empty() {
                return Err(last_err.unwrap_or_else(|| "Sports feed unavailable".into()));
            }
            items.sort_by_key(|it| !it.is_live);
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
