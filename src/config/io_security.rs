use super::*;

pub(super) fn real_app_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("MyNotch");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn app_data_dir() -> PathBuf {
    #[cfg(test)]
    {
        let dir = std::env::temp_dir().join("MyNotch_UnitTests");
        let _ = fs::create_dir_all(&dir);
        dir
    }
    #[cfg(not(test))]
    {
        real_app_data_dir()
    }
}

pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn api_key_file_path() -> PathBuf {
    real_app_data_dir().join("gemini.key")
}

pub fn shelf_file_path() -> PathBuf {
    app_data_dir().join("shelf.json")
}

pub fn ai_history_file_path() -> PathBuf {
    app_data_dir().join("ai_history.json")
}

pub fn pinned_clipboard_file_path() -> PathBuf {
    app_data_dir().join("pinned_clipboard.json")
}

pub fn notes_file_path() -> PathBuf {
    app_data_dir().join("notes.json")
}

pub fn calendar_file_path() -> PathBuf {
    app_data_dir().join("calendar.json")
}

pub fn calendar_cache_file_path() -> PathBuf {
    app_data_dir().join("calendar_sync_cache.json")
}

pub fn cf_tunnel_key_file_path() -> PathBuf {
    app_data_dir().join("cf_tunnel.key")
}

/// Normalizes and deduplicates Focus Distraction Guard keywords/process names case-insensitively.
pub fn normalize_focus_keywords(list: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    let mut cleaned = Vec::with_capacity(list.len());
    for raw in list.iter() {
        let kw = raw.trim().to_ascii_lowercase();
        if !kw.is_empty() && seen.insert(kw.clone()) {
            cleaned.push(kw);
        }
    }
    *list = cleaned;
}

/// Normalizes and deduplicates per-app auto-hide `.exe` names case-insensitively.
pub fn normalize_hidden_apps_list(list: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    let mut cleaned = Vec::with_capacity(list.len());
    for raw in list.iter() {
        let base = raw
            .trim()
            .trim_matches('"')
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if base.is_empty() {
            continue;
        }
        let exe = if base.ends_with(".exe") {
            base
        } else {
            format!("{base}.exe")
        };
        if seen.insert(exe.clone()) {
            cleaned.push(exe);
        }
    }
    *list = cleaned;
}

pub fn normalize_named_tunnel_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 256
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '<' | '>'))
    {
        return Err("Named tunnel URL contains invalid characters".into());
    }
    let low = trimmed.to_ascii_lowercase();
    if !low.starts_with("https://") {
        return Err("Named tunnel URL must start with https://".into());
    }
    let host = &trimmed[8..];
    if host.is_empty() || !host.contains('.') {
        return Err("Named tunnel URL must include a valid domain".into());
    }
    Ok(trimmed.to_string())
}

pub fn is_deprecated_model(model: &str) -> bool {
    let low = model.trim().trim_start_matches("models/").to_ascii_lowercase();
    let is_retired_2_5_chat = low.starts_with("gemini-2.5-")
        && !low.contains("native-audio")
        && !low.contains("-tts");
    is_retired_2_5_chat
        || matches!(
            low.as_str(),
            "gemini-4-neon"
                | "gemini-4-carbon"
                | "gemini-4-hydrogen"
                | "gemini-4-argon"
                | "gemini-3.8-pro"
                | "gemini-3.7-flash"
                | "gemini-3.6-flash"
                | "gemini-3.5-flash"
                | "gemini-3.8-live"
                | "gemini-2.0-flash-exp"
                | "gemini-1.5-flash"
                | "gemini-1.5-pro"
                | "gemini-1.0-pro"
                | "gemini-pro"
        )
        || low.contains("-image")
        || low.contains("computer-use")
}

pub fn load_config_and_key() -> (AppConfig, String) {
    let cfg_path = config_file_path();
    let mut cfg = match fs::read_to_string(&cfg_path) {
        Ok(raw) => match serde_json::from_str::<AppConfig>(&raw) {
            Ok(parsed) => {
                logger::info(&format!("Loaded config from {}", cfg_path.display()));
                parsed
            }
            Err(e) => {
                logger::warn(&format!("Failed to parse {}: {e}; using defaults", cfg_path.display()));
                AppConfig::default()
            }
        },
        Err(_) => {
            logger::info(&format!("No existing config at {}; using defaults", cfg_path.display()));
            AppConfig::default()
        }
    };

    cfg.notch_scale = cfg.notch_scale.clamp(0.85, 1.50);
    cfg.notch_width_scale = cfg.notch_width_scale.clamp(0.85, 1.25);
    cfg.font_scale = cfg.font_scale.clamp(0.85, 1.25);
    cfg.collapse_delay_secs = cfg.collapse_delay_secs.clamp(0.5, 30.0);
    cfg.hide_delay_secs = cfg.hide_delay_secs.clamp(0.5, 30.0);
    cfg.outside_click_hide_delay_secs = cfg.outside_click_hide_delay_secs.clamp(0.3, 30.0);
    cfg.ambient_glow_strength = cfg.ambient_glow_strength.clamp(0.0, 1.50);
    cfg.corner_roundness = cfg.corner_roundness.clamp(0.65, 1.35);
    cfg.focus_sound_volume = cfg.focus_sound_volume.clamp(0.0, 1.0);
    for v in &mut cfg.focus_mixer_volumes {
        *v = v.clamp(0.0, 1.0);
    }
    if cfg.focus_custom_mixes.is_empty() {
        cfg.focus_custom_mixes = default_focus_custom_mixes();
    }
    for mix in &mut cfg.focus_custom_mixes {
        for v in &mut mix.volumes {
            *v = v.clamp(0.0, 1.0);
        }
    }
    cfg.mascot_peek_interval_secs = cfg.mascot_peek_interval_secs.clamp(5.0, 300.0);
    cfg.mascot_peek_duration_secs = cfg.mascot_peek_duration_secs.clamp(1.0, 15.0);
    cfg.mascot_eye_size = cfg.mascot_eye_size.clamp(0.6, 1.6);
    if !cfg.mascot_expr_enabled.iter().any(|&v| v) {
        cfg.mascot_expr_enabled[0] = true;
    }
    cfg.top_offset_px = cfg.top_offset_px.clamp(0.0, 24.0);
    cfg.visualizer_sensitivity = cfg.visualizer_sensitivity.clamp(0.3, 2.5);
    cfg.lyrics_font_scale = cfg.lyrics_font_scale.clamp(0.75, 1.50);
    cfg.float_lyrics_max_width = cfg.float_lyrics_max_width.clamp(320.0, 720.0);
    cfg.marquee_speed_px_s = if cfg.marquee_speed_px_s.is_finite() {
        cfg.marquee_speed_px_s.clamp(16.0, 64.0)
    } else {
        default_marquee_speed()
    };
    cfg.top_edge_hint_opacity = cfg.top_edge_hint_opacity.clamp(0.05, 1.0);
    cfg.hover_open_delay_ms = cfg.hover_open_delay_ms.min(800);
    cfg.hidden_trigger_width_px = cfg.hidden_trigger_width_px.clamp(36.0, 180.0);
    cfg.hidden_trigger_height_px = cfg.hidden_trigger_height_px.clamp(3.0, 10.0);
    cfg.specular_rim_intensity = cfg.specular_rim_intensity.clamp(0.0, 2.0);
    cfg.spring_speed_scale = cfg.spring_speed_scale.clamp(0.5, 2.0);
    cfg.dock_reveal_speed = cfg.dock_reveal_speed.clamp(0.5, 2.5);
    cfg.spring_damping_scale = cfg.spring_damping_scale.clamp(0.75, 1.35);
    cfg.magnetic_edge_pull_strength = cfg.magnetic_edge_pull_strength.clamp(0.0, 2.50);
    cfg.snap_break_distance_px = cfg.snap_break_distance_px.clamp(10.0, 100.0);
    cfg.droplet_ripple_intensity = cfg.droplet_ripple_intensity.clamp(0.0, 2.0);
    cfg.album_liquid_bg_intensity = cfg.album_liquid_bg_intensity.clamp(0.0, 1.5);
    cfg.ui_micro_sounds_volume = cfg.ui_micro_sounds_volume.clamp(0.0, 1.0);
    cfg.ui_sound_volume = cfg.ui_sound_volume.clamp(0.0, 1.0);
    cfg.downloads_auto_shelf_ttl_mins = cfg.downloads_auto_shelf_ttl_mins.min(1440);
    cfg.drag_detect_margin_px = cfg.drag_detect_margin_px.clamp(16, 96);
    cfg.excluded_monitors.retain(|s| !s.trim().is_empty());
    normalize_hidden_apps_list(&mut cfg.hidden_apps);
    normalize_focus_keywords(&mut cfg.focus_distraction_keywords);
    cfg.normalize_pages();
    cfg.normalize_widgets();

    if cfg.cached_ai_models.is_empty() {
        cfg.cached_ai_models = default_ai_models();
    } else {
        cfg.cached_ai_models.retain(|m| !is_deprecated_model(m));
        if cfg.cached_ai_models.is_empty() {
            cfg.cached_ai_models = default_ai_models();
        }
    }
    if is_deprecated_model(&cfg.ai_model) || cfg.ai_model.trim().is_empty() {
        logger::info(&format!(
            "Migrating deprecated/empty Gemini model '{}' -> 'gemini-3.5-flash-lite'",
            cfg.ai_model
        ));
        cfg.ai_model = default_ai_model();
    }
    if cfg.ai_personas.is_empty() {
        cfg.ai_personas = default_ai_personas();
    }
    if cfg.ai_active_persona.trim().is_empty() {
        cfg.ai_active_persona = "default".to_string();
    }
    if cfg.phone_drop.listen_port == 0 {
        cfg.phone_drop.listen_port = default_phone_drop_port();
    }
    cfg.phone_drop.cloudflare_named_tunnel_url =
        normalize_named_tunnel_url(&cfg.phone_drop.cloudflare_named_tunnel_url)
            .unwrap_or_default();
    let mut needs_save = false;
    if cfg.phone_drop.pair_token.trim().is_empty() {
        cfg.phone_drop.pair_token = generate_pairing_token_256();
        needs_save = true;
    }

    if cfg_path.exists() {
        cfg.launch_at_startup = is_startup_enabled();
    } else {
        cfg.onboarding_completed = false;
        if cfg.launch_at_startup && !is_startup_enabled() {
            let _ = set_startup_enabled(true);
        }
    }

    let mut api_key = load_dpapi_key().unwrap_or_default();
    if api_key.is_empty() && !cfg.gemini_api_key.trim().is_empty() {
        api_key = cfg.gemini_api_key.trim().to_string();
        logger::info("Migrating plaintext gemini_api_key into DPAPI storage");
        let _ = save_dpapi_key(&api_key);
        cfg.gemini_api_key.clear();
        needs_save = true;
    }

    // Auto-mark onboarding completed on existing installations that already have paired/configured data
    if !cfg.onboarding_completed && cfg_path.exists() {
        let has_existing_data = !api_key.is_empty()
            || cfg.phone_drop.paired_device.is_some()
            || cfg.focus_today_secs > 0
            || !cfg.daily_glance_last_date.is_empty()
            || !cfg.muted_notification_apps.is_empty()
            || cfg.shape_mode != NotchShapeMode::MacBookNotch
            || (cfg.notch_scale - 1.0).abs() > 0.01;
        if has_existing_data {
            cfg.onboarding_completed = true;
            needs_save = true;
        }
    }
    if needs_save {
        let _ = save_config(&cfg);
    } else if cfg_path.exists() {
        let mut sanitized = cfg.clone();
        sanitized.gemini_api_key.clear();
        if let Ok(json) = serde_json::to_string_pretty(&sanitized) {
            if let Ok(mut guard) = LAST_SAVED_CONFIG.lock() {
                *guard = Some((cfg_path.clone(), json));
            }
        }
    }

    logger::info(&format!(
        "Active settings: theme={}, hotkey={}, snip_hotkey={}, model={}, scale={:.2} (auto={}), width={:.2}, font={:.2}, motion={}, top_hint={}, follow_mon={}, collapse={:.1}s, hide={:.1}s, out_hide={:.1}s, monitor={}, startup={}, prayer_city={} ({:.4}, {:.4}), api_key={}",
        cfg.theme.label(),
        cfg.ai_hotkey.display_string(),
        cfg.snip_hotkey.display_string(),
        cfg.ai_model,
        cfg.notch_scale,
        cfg.scale_auto,
        cfg.notch_width_scale,
        cfg.font_scale,
        cfg.motion_preset.label(),
        cfg.top_edge_hint,
        cfg.follow_active_monitor,
        cfg.collapse_delay_secs,
        cfg.hide_delay_secs,
        cfg.outside_click_hide_delay_secs,
        cfg.monitor_index,
        cfg.launch_at_startup,
        cfg.prayer.city,
        cfg.prayer.latitude,
        cfg.prayer.longitude,
        redact_secret(&api_key),
    ));

    (cfg, api_key)
}

struct PendingDebouncedConfigSave {
    path: PathBuf,
    config: AppConfig,
    due: std::time::Instant,
}

static LAST_SAVED_CONFIG: std::sync::Mutex<Option<(PathBuf, String)>> = std::sync::Mutex::new(None);
static PENDING_CONFIG_SAVE: std::sync::Mutex<Option<PendingDebouncedConfigSave>> =
    std::sync::Mutex::new(None);

fn canonical_config_json(cfg: &AppConfig) -> Result<String, String> {
    let mut sanitized = cfg.clone();
    sanitized.gemini_api_key.clear();
    serde_json::to_string_pretty(&sanitized).map_err(|e| e.to_string())
}

/// Writes `path` ONLY when the canonical sanitized JSON actually differs from the last
/// saved (or currently on-disk) snapshot for `path`. Returns `Ok(true)` if written,
/// `Ok(false)` if skipped as identical.
pub fn save_config_if_dirty_to(cfg: &AppConfig, path: &Path) -> Result<bool, String> {
    let json = canonical_config_json(cfg)?;
    if path.exists() {
        let cached_match = LAST_SAVED_CONFIG
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|(p, j)| p == path && j == &json))
            .unwrap_or(false);
        if cached_match {
            return Ok(false);
        }
        if let Ok(on_disk) = fs::read_to_string(path) {
            if on_disk == json {
                if let Ok(mut guard) = LAST_SAVED_CONFIG.lock() {
                    *guard = Some((path.to_path_buf(), json));
                }
                return Ok(false);
            }
        }
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, &json).map_err(|e| {
        let msg = format!("Failed saving {}: {e}", path.display());
        logger::error(&msg);
        msg
    })?;
    if let Ok(mut guard) = LAST_SAVED_CONFIG.lock() {
        *guard = Some((path.to_path_buf(), json));
    }
    if let Ok(mut pending) = PENDING_CONFIG_SAVE.lock() {
        if pending.as_ref().is_some_and(|p| p.path == path) {
            *pending = None;
        }
    }
    logger::info(&format!(
        "Saved config to {} (theme={}, hotkey={}, city={}, monitor={}, scale={:.2}, startup={})",
        path.display(),
        cfg.theme.label(),
        cfg.ai_hotkey.display_string(),
        cfg.prayer.city,
        cfg.monitor_index,
        cfg.notch_scale,
        cfg.launch_at_startup
    ));
    Ok(true)
}

/// Writes `config.json` ONLY when the canonical sanitized JSON actually differs from the last
/// saved (or currently on-disk) snapshot for `config_file_path()`.
pub fn save_config_if_dirty(cfg: &AppConfig) -> Result<bool, String> {
    save_config_if_dirty_to(cfg, &config_file_path())
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    save_config_if_dirty(cfg).map(|_| ())
}

/// Schedules a dirty-checked config save after `delay_ms` (coalescing rapid slider/scroll updates).
pub fn request_debounced_config_save(cfg: &AppConfig, delay_ms: u64) {
    let path = config_file_path();
    let due = std::time::Instant::now() + std::time::Duration::from_millis(delay_ms.clamp(50, 5000));
    if let Ok(mut pending) = PENDING_CONFIG_SAVE.lock() {
        *pending = Some(PendingDebouncedConfigSave {
            path,
            config: cfg.clone(),
            due,
        });
    }
}

/// Flushes a pending debounced save once its debounce window has elapsed.
pub fn poll_debounced_config_save() {
    let ready = {
        let Ok(mut pending) = PENDING_CONFIG_SAVE.lock() else { return };
        if pending.as_ref().is_some_and(|p| std::time::Instant::now() >= p.due) {
            pending.take()
        } else {
            None
        }
    };
    if let Some(p) = ready {
        let _ = save_config_if_dirty(&p.config);
    }
}

/// Immediately flushes any pending debounced config save (e.g. on Save & Apply or clean exit).
pub fn flush_debounced_config_save() {
    let pending_opt = PENDING_CONFIG_SAVE.lock().ok().and_then(|mut g| g.take());
    if let Some(p) = pending_opt {
        let _ = save_config_if_dirty(&p.config);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MyNotchBackup {
    #[serde(default = "default_backup_version")]
    pub version: u32,
    #[serde(default)]
    pub exported_at_epoch: u64,
    pub config: AppConfig,
}

fn default_backup_version() -> u32 {
    1
}

pub fn sanitize_loaded_config(cfg: &mut AppConfig) {
    cfg.shape_mode = cfg.shape_mode.normalize_legacy();
    cfg.notch_scale = cfg.notch_scale.clamp(0.85, 1.50);
    cfg.notch_width_scale = cfg.notch_width_scale.clamp(0.85, 1.25);
    cfg.font_scale = cfg.font_scale.clamp(0.85, 1.25);
    cfg.collapse_delay_secs = cfg.collapse_delay_secs.clamp(0.5, 30.0);
    cfg.hide_delay_secs = cfg.hide_delay_secs.clamp(0.5, 30.0);
    cfg.outside_click_hide_delay_secs = cfg.outside_click_hide_delay_secs.clamp(0.3, 30.0);
    cfg.ambient_glow_strength = cfg.ambient_glow_strength.clamp(0.0, 1.50);
    cfg.corner_roundness = cfg.corner_roundness.clamp(0.65, 1.35);
    cfg.focus_sound_volume = cfg.focus_sound_volume.clamp(0.0, 1.0);
    for v in &mut cfg.focus_mixer_volumes {
        *v = v.clamp(0.0, 1.0);
    }
    if cfg.focus_custom_mixes.is_empty() {
        cfg.focus_custom_mixes = default_focus_custom_mixes();
    }
    for mix in &mut cfg.focus_custom_mixes {
        for v in &mut mix.volumes {
            *v = v.clamp(0.0, 1.0);
        }
    }
    cfg.mascot_peek_interval_secs = cfg.mascot_peek_interval_secs.clamp(5.0, 300.0);
    cfg.mascot_peek_duration_secs = cfg.mascot_peek_duration_secs.clamp(1.0, 15.0);
    cfg.mascot_eye_size = cfg.mascot_eye_size.clamp(0.6, 1.6);
    if !cfg.mascot_expr_enabled.iter().any(|&v| v) {
        cfg.mascot_expr_enabled[0] = true;
    }
    cfg.top_offset_px = cfg.top_offset_px.clamp(0.0, 24.0);
    cfg.visualizer_sensitivity = cfg.visualizer_sensitivity.clamp(0.3, 2.5);
    cfg.lyrics_font_scale = cfg.lyrics_font_scale.clamp(0.75, 1.50);
    cfg.float_lyrics_max_width = cfg.float_lyrics_max_width.clamp(320.0, 720.0);
    cfg.marquee_speed_px_s = if cfg.marquee_speed_px_s.is_finite() {
        cfg.marquee_speed_px_s.clamp(16.0, 64.0)
    } else {
        default_marquee_speed()
    };
    cfg.top_edge_hint_opacity = cfg.top_edge_hint_opacity.clamp(0.05, 1.0);
    cfg.hover_open_delay_ms = cfg.hover_open_delay_ms.min(800);
    cfg.hidden_trigger_width_px = cfg.hidden_trigger_width_px.clamp(36.0, 180.0);
    cfg.hidden_trigger_height_px = cfg.hidden_trigger_height_px.clamp(3.0, 10.0);
    cfg.specular_rim_intensity = cfg.specular_rim_intensity.clamp(0.0, 2.0);
    cfg.spring_speed_scale = cfg.spring_speed_scale.clamp(0.5, 2.0);
    cfg.dock_reveal_speed = cfg.dock_reveal_speed.clamp(0.5, 2.5);
    cfg.spring_damping_scale = cfg.spring_damping_scale.clamp(0.75, 1.35);
    cfg.magnetic_edge_pull_strength = cfg.magnetic_edge_pull_strength.clamp(0.0, 2.50);
    cfg.snap_break_distance_px = cfg.snap_break_distance_px.clamp(10.0, 100.0);
    cfg.droplet_ripple_intensity = cfg.droplet_ripple_intensity.clamp(0.0, 2.0);
    cfg.album_liquid_bg_intensity = cfg.album_liquid_bg_intensity.clamp(0.0, 1.5);
    cfg.ui_micro_sounds_volume = cfg.ui_micro_sounds_volume.clamp(0.0, 1.0);
    cfg.ui_sound_volume = cfg.ui_sound_volume.clamp(0.0, 1.0);
    cfg.downloads_auto_shelf_ttl_mins = cfg.downloads_auto_shelf_ttl_mins.min(1440);
    cfg.drag_detect_margin_px = cfg.drag_detect_margin_px.clamp(16, 96);
    cfg.excluded_monitors.retain(|s| !s.trim().is_empty());
    normalize_hidden_apps_list(&mut cfg.hidden_apps);
    normalize_focus_keywords(&mut cfg.focus_distraction_keywords);
    cfg.normalize_pages();
    cfg.normalize_widgets();
    if cfg.cached_ai_models.is_empty() {
        cfg.cached_ai_models = default_ai_models();
    } else {
        cfg.cached_ai_models.retain(|m| !is_deprecated_model(m));
        if cfg.cached_ai_models.is_empty() {
            cfg.cached_ai_models = default_ai_models();
        }
    }
    if is_deprecated_model(&cfg.ai_model) || cfg.ai_model.trim().is_empty() {
        cfg.ai_model = default_ai_model();
    }
    if cfg.ai_personas.is_empty() {
        cfg.ai_personas = default_ai_personas();
    }
    if cfg.ai_active_persona.trim().is_empty() {
        cfg.ai_active_persona = "default".to_string();
    }
    if cfg.phone_drop.listen_port == 0 {
        cfg.phone_drop.listen_port = default_phone_drop_port();
    }
    cfg.phone_drop.cloudflare_named_tunnel_url =
        normalize_named_tunnel_url(&cfg.phone_drop.cloudflare_named_tunnel_url)
            .unwrap_or_default();
    if cfg.phone_drop.paired_devices.is_empty() {
        if let Some(legacy_dev) = cfg.phone_drop.paired_device.clone() {
            cfg.phone_drop.paired_devices.push(legacy_dev);
            cfg.phone_drop.active_device_idx = 0;
        }
    }
    cfg.phone_drop.sync_active_device();
    cfg.gemini_api_key.clear();
}

pub fn export_config_backup(cfg: &AppConfig, path: &Path) -> Result<(), String> {
    let mut sanitized = cfg.clone();
    sanitized.gemini_api_key.clear();
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = MyNotchBackup {
        version: 1,
        exported_at_epoch: epoch,
        config: sanitized,
    };
    let json = serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| format!("Failed writing backup {}: {e}", path.display()))?;
    logger::info(&format!("[backup] exported config backup to {}", path.display()));
    Ok(())
}

pub fn import_config_backup(path: &Path, current_pair_token: &str) -> Result<AppConfig, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading backup {}: {e}", path.display()))?;
    let mut cfg = if let Ok(wrapper) = serde_json::from_str::<MyNotchBackup>(&raw) {
        wrapper.config
    } else {
        serde_json::from_str::<AppConfig>(&raw)
            .map_err(|e| format!("Invalid Nens backup JSON: {e}"))?
    };
    sanitize_loaded_config(&mut cfg);
    if cfg.phone_drop.pair_token.trim().is_empty() {
        cfg.phone_drop.pair_token = if !current_pair_token.trim().is_empty() {
            current_pair_token.to_string()
        } else {
            generate_pairing_token_256()
        };
    }
    let _ = set_startup_enabled(cfg.launch_at_startup);
    save_config(&cfg)?;
    logger::info(&format!("[backup] imported config backup from {}", path.display()));
    Ok(cfg)
}

pub const NENS_PROFILE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NensProfileBundle {
    #[serde(default = "default_profile_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub exported_at_epoch: u64,
    pub config: AppConfig,
    #[serde(default)]
    pub calendar_events: Vec<crate::widgets::calendar::CalendarEvent>,
    #[serde(default)]
    pub pinned_snippets: Vec<String>,
    #[serde(default)]
    pub notes: Option<crate::widgets::phone_drop::notes::NotesDocument>,
}

fn default_profile_schema_version() -> u32 {
    NENS_PROFILE_SCHEMA_VERSION
}

fn load_pinned_text_snippets() -> Vec<String> {
    let p = pinned_clipboard_file_path();
    let Ok(raw) = fs::read_to_string(&p) else {
        return Vec::new();
    };
    let Ok(entries) = serde_json::from_str::<Vec<crate::widgets::clipboard_history::ClipboardEntry>>(&raw) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|e| match e.payload {
            crate::widgets::clipboard_history::ClipboardPayload::Text(t) if !t.trim().is_empty() => Some(t),
            _ => None,
        })
        .collect()
}

fn restore_pinned_text_snippets(snippets: &[String]) {
    let p = pinned_clipboard_file_path();
    let existing: Vec<crate::widgets::clipboard_history::ClipboardEntry> = fs::read_to_string(&p)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let now_secs = crate::widgets::clipboard_history::now_epoch_secs();
    for (idx, text) in snippets.iter().enumerate() {
        if text.trim().is_empty() || !seen.insert(text.clone()) {
            continue;
        }
        let preview = if text.chars().count() > 140 {
            let mut s: String = text.chars().take(139).collect();
            s.push('…');
            s
        } else {
            text.clone()
        };
        out.push(crate::widgets::clipboard_history::ClipboardEntry {
            id: (idx + 1) as u64,
            payload: crate::widgets::clipboard_history::ClipboardPayload::Text(text.clone()),
            time_label: "Pinned".into(),
            preview,
            pinned: true,
            created_epoch_secs: now_secs,
            url_meta: None,
            cached_smart_kind: Default::default(),
        });
    }
    // Preserve any existing pinned image entries that aren't represented in text snippets
    for mut item in existing {
        if matches!(item.payload, crate::widgets::clipboard_history::ClipboardPayload::Image(_)) {
            item.pinned = true;
            item.id = (out.len() + 1) as u64;
            out.push(item);
        }
    }
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&out) {
        let _ = fs::write(&p, json);
    }
}

pub fn export_nens_profile_to(
    cfg: &AppConfig,
    calendar_events: &[crate::widgets::calendar::CalendarEvent],
    pinned_snippets: &[String],
    notes: Option<&crate::widgets::phone_drop::notes::NotesDocument>,
    path: &Path,
) -> Result<NensProfileBundle, String> {
    let mut sanitized = cfg.clone();
    sanitized.gemini_api_key.clear();
    sanitized.phone_drop.pair_token.clear();
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let bundle = NensProfileBundle {
        schema_version: NENS_PROFILE_SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        exported_at_epoch: epoch,
        config: sanitized,
        calendar_events: calendar_events.to_vec(),
        pinned_snippets: pinned_snippets.to_vec(),
        notes: notes.cloned(),
    };
    let json = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("nensprofile.tmp");
    if fs::write(&tmp, &json).is_ok() {
        if fs::rename(&tmp, path).is_ok() {
            logger::info(&format!("[profile] exported .nensprofile to {}", path.display()));
            return Ok(bundle);
        }
        let _ = fs::remove_file(&tmp);
    }
    fs::write(path, json).map_err(|e| format!("Failed writing profile {}: {e}", path.display()))?;
    logger::info(&format!("[profile] exported .nensprofile to {}", path.display()));
    Ok(bundle)
}

pub fn export_nens_profile(cfg: &AppConfig, path: &Path) -> Result<NensProfileBundle, String> {
    let cal = crate::widgets::calendar::CalendarStore::load();
    let snippets = load_pinned_text_snippets();
    let notes = crate::widgets::phone_drop::notes::load_notes_doc_at(&notes_file_path());
    export_nens_profile_to(cfg, &cal.events, &snippets, Some(&notes), path)
}

pub fn parse_and_validate_nens_profile(
    raw: &str,
    current_pair_token: &str,
) -> Result<NensProfileBundle, String> {
    let mut bundle = serde_json::from_str::<NensProfileBundle>(raw)
        .map_err(|e| format!("Invalid .nensprofile JSON: {e}"))?;
    if bundle.schema_version == 0 || bundle.schema_version > NENS_PROFILE_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported .nensprofile schema version: {}",
            bundle.schema_version
        ));
    }
    sanitize_loaded_config(&mut bundle.config);
    if bundle.config.phone_drop.pair_token.trim().is_empty() {
        bundle.config.phone_drop.pair_token = if !current_pair_token.trim().is_empty() {
            current_pair_token.to_string()
        } else {
            generate_pairing_token_256()
        };
    }
    Ok(bundle)
}

pub fn import_nens_profile(path: &Path, current_pair_token: &str) -> Result<NensProfileBundle, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading profile {}: {e}", path.display()))?;
    let bundle = parse_and_validate_nens_profile(&raw, current_pair_token)?;

    // Apply atomically: config, calendar local events, pinned snippets, notes, startup key
    save_config(&bundle.config)?;

    let mut cal = crate::widgets::calendar::CalendarStore::load();
    cal.events = bundle.calendar_events.clone();
    cal.save();

    restore_pinned_text_snippets(&bundle.pinned_snippets);

    if let Some(ref notes) = bundle.notes {
        let _ = crate::widgets::phone_drop::notes::save_notes_doc_at(&notes_file_path(), notes);
    }

    let _ = set_startup_enabled(bundle.config.launch_at_startup);
    logger::info(&format!(
        "[profile] imported .nensprofile from {} (events={}, snippets={})",
        path.display(),
        bundle.calendar_events.len(),
        bundle.pinned_snippets.len()
    ));
    Ok(bundle)
}

pub fn save_dpapi_key(key: &str) -> Result<(), String> {
    let trimmed = key.trim();
    let path = api_key_file_path();
    if trimmed.is_empty() {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        logger::info("Cleared DPAPI Gemini API key file");
        return Ok(());
    }

    let encrypted = dpapi_protect(trimmed.as_bytes())?;
    fs::write(&path, encrypted).map_err(|e| e.to_string())?;
    logger::info(&format!(
        "Saved DPAPI encrypted Gemini API key ({}) to {}",
        redact_secret(trimmed),
        path.display()
    ));
    Ok(())
}

pub fn load_dpapi_key() -> Option<String> {
    let path = api_key_file_path();
    let bytes = fs::read(&path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    match dpapi_unprotect(&bytes) {
        Ok(plain) => String::from_utf8(plain).ok().map(|s| s.trim().to_string()),
        Err(e) => {
            logger::error(&format!("Failed to unprotect {}: {e}", path.display()));
            None
        }
    }
}

pub fn save_dpapi_cf_tunnel_token(token: &str) -> Result<(), String> {
    let trimmed = token.trim();
    let path = cf_tunnel_key_file_path();
    if trimmed.is_empty() {
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        logger::info("Cleared DPAPI Cloudflare tunnel token");
        return Ok(());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Cloudflare tunnel token cannot contain spaces or control characters".into());
    }
    let encrypted = dpapi_protect(trimmed.as_bytes())?;
    fs::write(&path, encrypted).map_err(|e| e.to_string())?;
    logger::info(&format!(
        "Saved DPAPI encrypted Cloudflare tunnel token ({}) to {}",
        redact_secret(trimmed),
        path.display()
    ));
    Ok(())
}

pub fn load_dpapi_cf_tunnel_token() -> Option<String> {
    let path = cf_tunnel_key_file_path();
    let bytes = fs::read(&path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    match dpapi_unprotect(&bytes) {
        Ok(plain) => String::from_utf8(plain)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        Err(e) => {
            logger::error(&format!("Failed to unprotect {}: {e}", path.display()));
            None
        }
    }
}

pub fn has_dpapi_cf_tunnel_token() -> bool {
    load_dpapi_cf_tunnel_token().is_some()
}

fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = plain.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: buf.len() as u32,
        pbData: buf.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI protect failed: {e}"))?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(out_blob.pbData as _)));
        Ok(result)
    }
}

fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = cipher.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: buf.len() as u32,
        pbData: buf.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None::<*mut PWSTR>,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI unprotect failed: {e}"))?;

        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let result = slice.to_vec();
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(out_blob.pbData as _)));
        Ok(result)
    }
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "Nens";
const LEGACY_VALUE_NAME: &str = "MyNotch";

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let subkey = to_wide_null(RUN_KEY);
        let val_name = to_wide_null(VALUE_NAME);
        let leg_name = to_wide_null(LEGACY_VALUE_NAME);
        let mut hkey = Default::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            None,
            None,
            None,
        )
        .is_ok();
        if !ok {
            ok = RegQueryValueExW(
                hkey,
                PCWSTR(leg_name.as_ptr()),
                None,
                None,
                None,
                None,
            )
            .is_ok();
        }
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_startup_enabled(enable: bool) -> Result<(), String> {
    unsafe {
        let subkey = to_wide_null(RUN_KEY);
        let val_name = to_wide_null(VALUE_NAME);
        let leg_name = to_wide_null(LEGACY_VALUE_NAME);
        let mut hkey = Default::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("RegOpenKeyExW failed: {e}"))?;

        let _ = RegDeleteValueW(hkey, PCWSTR(leg_name.as_ptr()));
        let result = if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let quoted = format!("\"{}\"", exe.display());
            let wdata = to_wide_null(&quoted);
            let bytes = std::slice::from_raw_parts(wdata.as_ptr() as *const u8, wdata.len() * 2);
            RegSetValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            )
            .ok()
            .map_err(|e| format!("RegSetValueExW failed: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        if let Err(ref e) = result {
            logger::error(&format!("set_startup_enabled({enable}) error: {e}"));
        } else {
            logger::info(&format!("Registry startup key updated: enabled={enable}"));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip() {
        let secret = b"test-gemini-key-123456";
        let enc = dpapi_protect(secret).expect("dpapi protect");
        assert_ne!(enc, secret);
        let dec = dpapi_unprotect(&enc).expect("dpapi unprotect");
        assert_eq!(dec, secret);
    }

    #[test]
    fn hotkey_label_formatting() {
        let hk = HotkeySpec { modifiers: 0x0003, vk: 0x20 };
        assert_eq!(hk.display_string(), "Ctrl + Alt + Space");
    }

    #[test]
    fn deprecated_model_detection_and_defaults() {
        assert!(is_deprecated_model("gemini-4-neon"));
        assert!(is_deprecated_model("gemini-3.8-pro"));
        assert!(is_deprecated_model("gemini-2.5-flash"));
        assert!(is_deprecated_model("gemini-2.5-flash-lite"));
        assert!(is_deprecated_model("gemini-2.5-pro"));
        assert!(is_deprecated_model("gemini-1.5-pro"));
        assert!(!is_deprecated_model("gemini-3.5-flash-lite"));
        assert!(!is_deprecated_model("gemini-flash-lite-latest"));
        assert!(!is_deprecated_model("gemini-3-flash-preview"));
        assert!(!is_deprecated_model("gemini-3.8-flash"));
        let cfg = AppConfig::default();
        assert_eq!(cfg.ai_model, "gemini-3.5-flash-lite");
        assert_eq!(cfg.recorder.max_duration_secs, 0);
        assert!((cfg.outside_click_hide_delay_secs - 2.5).abs() < 0.01);
        assert_eq!(cfg.motion_preset, MotionPreset::FluidIos);
        assert_eq!(cfg.theme, ThemeKind::ClassicSolidBlack);
        assert!(cfg.launch_at_startup);
        assert!(cfg.remember_last_tab);
        assert!(cfg.daily_glance_enabled);
        assert!(cfg.follow_active_monitor);
        assert!(cfg.monitor_droplet_transition);
        assert_eq!(cfg.expanded_size_preset, ExpandedSizePreset::Compact);
        assert!((cfg.spring_speed_scale - 0.50).abs() < 0.001);
        assert!((cfg.magnetic_edge_pull_strength - 1.46).abs() < 0.001);
        assert!((cfg.snap_break_distance_px - 57.0).abs() < 0.01);
        assert!((cfg.droplet_ripple_intensity - 1.07).abs() < 0.001);
        assert!((cfg.specular_rim_intensity - 0.0).abs() < 0.001);
        assert!((cfg.corner_roundness - 1.35).abs() < 0.001);
        assert!((cfg.visualizer_sensitivity - 1.71).abs() < 0.001);
        assert!((cfg.float_lyrics_max_width - 606.0).abs() < 0.01);
        assert!((cfg.mascot_peek_interval_secs - 30.0).abs() < 0.01);
        assert_eq!(cfg.mascot_eye_tint, [255, 255, 255]);
        assert_eq!(cfg.floating_lyrics_style, FloatingLyricsStyle::KineticWavePop);
        assert_eq!(cfg.recorder.target, RecTarget::Region);
        assert_eq!(cfg.recorder.resolution, RecResolution::R1080p);
        assert_eq!(cfg.recorder.fps, RecFps::Fps60);
        assert_eq!(cfg.recorder.format, RecFormat::Mp4);
        assert_eq!(cfg.recorder.quality, RecQuality::Balanced);
        assert!(cfg.show_system_monitor);
        assert!(cfg.show_network_in_monitor);
        assert_eq!(cfg.phone_drop.listen_port, 47821);
        assert_eq!(generate_pairing_token_256().len(), 64);
        assert_eq!(MascotExpression::ALL.len(), 20);
        assert!(cfg.mascot_expr_enabled.iter().all(|&v| v));
        assert!(cfg.effective_models().iter().all(|m| !is_deprecated_model(m)));
    }

    #[test]
    fn legacy_theme_and_missing_phone_drop_migrate_cleanly() {
        let mut val = serde_json::to_value(AppConfig::default()).unwrap();
        val["theme"] = serde_json::Value::String("CrystalLiquidGlass".into());
        val["remember_last_tab"] = serde_json::Value::Bool(false);
        if let Some(obj) = val.as_object_mut() {
            obj.remove("phone_drop");
        }
        let parsed: AppConfig = serde_json::from_value(val).unwrap();
        assert_eq!(parsed.theme, ThemeKind::ClassicSolidBlack);
        assert!(!parsed.remember_last_tab); // existing user value preserved!
        assert_eq!(parsed.phone_drop.listen_port, 47821);
        assert!(parsed.phone_drop.paired_device.is_none());
        assert_eq!(parsed.shape_mode, NotchShapeMode::MacBookNotch);
        assert!(parsed.album_liquid_bg_enabled);
        assert!(parsed.ui_micro_sounds_enabled);
    }

    #[test]
    fn backup_export_and_import_roundtrip() {
        let mut cfg = AppConfig::default();
        cfg.shape_mode = NotchShapeMode::DynamicIsland;
        cfg.album_liquid_bg_intensity = 1.15;
        cfg.ui_micro_sounds_volume = 0.55;
        cfg.gemini_api_key = "should-not-leak".into();

        let tmp = std::env::temp_dir().join(format!("mynotch_test_backup_{}.json", std::process::id()));
        export_config_backup(&cfg, &tmp).expect("export backup");
        let raw = fs::read_to_string(&tmp).expect("read backup");
        assert!(!raw.contains("should-not-leak"));

        let parsed = serde_json::from_str::<MyNotchBackup>(&raw).expect("parse wrapper");
        assert_eq!(parsed.config.shape_mode, NotchShapeMode::DynamicIsland);
        assert!((parsed.config.album_liquid_bg_intensity - 1.15).abs() < 0.001);
        assert!((parsed.config.ui_micro_sounds_volume - 0.55).abs() < 0.001);
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn multi_device_phone_drop_migration_and_switching() {
        let legacy = PairedPhoneDevice {
            phone_name: "Pixel".into(),
            phone_lan_ip: "192.168.1.50".into(),
            phone_tailscale_ip: String::new(),
            phone_port: 47821,
            paired_at_epoch: 100,
        };
        let mut cfg = AppConfig::default();
        cfg.phone_drop.paired_device = Some(legacy.clone());
        sanitize_loaded_config(&mut cfg);
        assert_eq!(cfg.phone_drop.paired_devices.len(), 1);
        assert_eq!(cfg.phone_drop.active_device_idx, 0);
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Pixel");

        let dev2 = PairedPhoneDevice {
            phone_name: "Galaxy".into(),
            phone_lan_ip: "192.168.1.88".into(),
            phone_tailscale_ip: "100.64.0.9".into(),
            phone_port: 47821,
            paired_at_epoch: 200,
        };
        cfg.phone_drop.upsert_paired_device(dev2);
        assert_eq!(cfg.phone_drop.paired_devices.len(), 2);
        assert_eq!(cfg.phone_drop.active_device_idx, 1);
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Galaxy");

        assert!(cfg.phone_drop.select_active_device(0));
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Pixel");

        let removed = cfg.phone_drop.remove_paired_device(0).expect("remove first");
        assert_eq!(removed.phone_name, "Pixel");
        assert_eq!(cfg.phone_drop.paired_devices.len(), 1);
        assert_eq!(cfg.phone_drop.paired_device.as_ref().unwrap().phone_name, "Galaxy");
    }
}
