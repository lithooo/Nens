package com.mynotch.companion

import android.annotation.SuppressLint
import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

data class PairedPcConfig(
    val pcName: String,
    val pcLanIp: String,
    val pcTailscaleIp: String,
    val pcPort: Int,
    val token: String,
    val localListenPort: Int = 47821,
    val pcTunnelUrl: String = "",
)

data class TransferRecord(
    val direction: String, // "PC -> Phone" or "Phone -> PC"
    val fileName: String,
    val bytes: Long,
    val route: String,
    val timestampMs: Long,
    val uriString: String? = null,
    val mimeType: String? = null,
)

object Prefs {
    private const val PREF_NAME = "mynotch_companion_prefs"
    private const val KEY_PC_JSON = "paired_pc_json"
    private const val KEY_HISTORY = "transfer_history_json"
    private const val KEY_LAST_ROUTE = "last_route_status"
    private const val KEY_NOTIF_FORWARD = "notif_forward_enabled"
    private const val KEY_MUTED_PKGS = "muted_notif_packages"
    private const val KEY_AUTO_CLIP_SYNC = "auto_clipboard_sync_enabled"
    private const val KEY_LAST_CLIP_HASH = "last_synced_clip_hash"
    private const val KEY_LAST_PC_CLIP_HASH = "last_pc_clip_hash"
    private const val KEY_LAST_PC_CLIP_TS = "last_pc_clip_ts_ms"
    private const val KEY_LAST_PC_CLIP_IS_IMG = "last_pc_clip_is_img"
    private const val KEY_TRACKPAD_SENS = "trackpad_sensitivity"
    private const val KEY_DIRECT_TOUCH = "trackpad_direct_touch"
    private const val KEY_SCREEN_QUALITY = "live_screen_quality"
    private const val KEY_AUTO_SCREENSHOT_SYNC = "auto_screenshot_sync_enabled"
    private const val KEY_LAST_SCREENSHOT_ID = "last_synced_screenshot_id"
    private const val KEY_PC_BATTERY_ALERTS = "pc_battery_alerts_enabled"

    @SuppressLint("ApplySharedPref")
    fun savePairedPc(ctx: Context, cfg: PairedPcConfig) {
        val obj = JSONObject()
            .put("pc_name", cfg.pcName)
            .put("lan_ip", cfg.pcLanIp)
            .put("tailscale_ip", cfg.pcTailscaleIp)
            .put("port", cfg.pcPort)
            .put("token", cfg.token)
            .put("local_listen_port", cfg.localListenPort)
            .put("tunnel_url", cfg.pcTunnelUrl)
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_PC_JSON, obj.toString())
            .commit()
    }

    fun getPairedPc(ctx: Context): PairedPcConfig? {
        val raw = ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getString(KEY_PC_JSON, null) ?: return null
        return runCatching {
            val o = JSONObject(raw)
            val tok = o.optString("token", "")
            if (tok.isBlank()) return null
            PairedPcConfig(
                pcName = o.optString("pc_name", "PC").ifBlank { "PC" },
                pcLanIp = o.optString("lan_ip", ""),
                pcTailscaleIp = o.optString("tailscale_ip", ""),
                pcPort = o.optInt("port", 47821).coerceIn(1024, 65535),
                token = tok,
                localListenPort = o.optInt("local_listen_port", 47821).coerceIn(1024, 65535),
                pcTunnelUrl = o.optString("tunnel_url", ""),
            )
        }.getOrNull()
    }

    @SuppressLint("ApplySharedPref")
    fun clearPairedPc(ctx: Context) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .remove(KEY_PC_JSON)
            .remove(KEY_LAST_ROUTE)
            .commit()
    }

    fun setLastRouteStatus(ctx: Context, label: String) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LAST_ROUTE, label)
            .apply()
    }

    fun getLastRouteStatus(ctx: Context): String {
        return ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getString(KEY_LAST_ROUTE, "Checking...") ?: "Checking..."
    }

    fun appendHistory(ctx: Context, rec: TransferRecord) {
        val list = getHistory(ctx).toMutableList()
        list.add(0, rec)
        while (list.size > 40) list.removeAt(list.lastIndex)
        val arr = JSONArray()
        for (it in list) {
            arr.put(
                JSONObject()
                    .put("dir", it.direction)
                    .put("name", it.fileName)
                    .put("bytes", it.bytes)
                    .put("route", it.route)
                    .put("ts", it.timestampMs)
                    .put("uri", it.uriString ?: "")
                    .put("mime", it.mimeType ?: "")
            )
        }
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_HISTORY, arr.toString())
            .apply()
    }

    fun getHistory(ctx: Context): List<TransferRecord> {
        val raw = ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getString(KEY_HISTORY, null) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(raw)
            val out = ArrayList<TransferRecord>(arr.length())
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                out.add(
                    TransferRecord(
                        direction = o.optString("dir", ""),
                        fileName = o.optString("name", "file"),
                        bytes = o.optLong("bytes", 0L),
                        route = o.optString("route", ""),
                        timestampMs = o.optLong("ts", 0L),
                        uriString = o.optString("uri", "").ifBlank { null },
                        mimeType = o.optString("mime", "").ifBlank { null },
                    )
                )
            }
            out
        }.getOrDefault(emptyList())
    }

    fun isNotifForwardEnabled(ctx: Context): Boolean =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_NOTIF_FORWARD, true)

    fun setNotifForwardEnabled(ctx: Context, enabled: Boolean) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_NOTIF_FORWARD, enabled)
            .apply()
    }

    fun getMutedNotifPackages(ctx: Context): Set<String> =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getStringSet(KEY_MUTED_PKGS, emptySet())
            ?.toSet() ?: emptySet()

    fun setMutedNotifPackages(ctx: Context, pkgs: Set<String>) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putStringSet(KEY_MUTED_PKGS, pkgs.toSet())
            .apply()
    }

    fun isAutoClipSyncEnabled(ctx: Context): Boolean =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_AUTO_CLIP_SYNC, true)

    fun setAutoClipSyncEnabled(ctx: Context, enabled: Boolean) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_AUTO_CLIP_SYNC, enabled)
            .apply()
    }

    fun isAutoScreenshotSyncEnabled(ctx: Context): Boolean =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_AUTO_SCREENSHOT_SYNC, false)

    fun setAutoScreenshotSyncEnabled(ctx: Context, enabled: Boolean) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_AUTO_SCREENSHOT_SYNC, enabled)
            .apply()
    }

    fun getLastSyncedScreenshotId(ctx: Context): Long =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getLong(KEY_LAST_SCREENSHOT_ID, -1L)

    fun setLastSyncedScreenshotId(ctx: Context, id: Long) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putLong(KEY_LAST_SCREENSHOT_ID, id)
            .apply()
    }

    fun isPcBatteryAlertsEnabled(ctx: Context): Boolean =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_PC_BATTERY_ALERTS, true)

    fun setPcBatteryAlertsEnabled(ctx: Context, enabled: Boolean) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_PC_BATTERY_ALERTS, enabled)
            .apply()
    }

    fun getLastSyncedClipHash(ctx: Context): String =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getString(KEY_LAST_CLIP_HASH, "") ?: ""

    fun setLastSyncedClipHash(ctx: Context, h: String) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LAST_CLIP_HASH, h)
            .apply()
    }

    fun getLastPcClipHash(ctx: Context): String =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getString(KEY_LAST_PC_CLIP_HASH, "") ?: ""

    fun setLastPcClipHash(ctx: Context, h: String) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LAST_PC_CLIP_HASH, h)
            .apply()
    }

    fun recordPcClipReceived(ctx: Context, hash: String, isImage: Boolean) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_LAST_PC_CLIP_HASH, hash)
            .putLong(KEY_LAST_PC_CLIP_TS, System.currentTimeMillis())
            .putBoolean(KEY_LAST_PC_CLIP_IS_IMG, isImage)
            .apply()
    }

    fun isWithinPcClipCooldown(
        ctx: Context,
        hash: String,
        isImage: Boolean,
        windowMs: Long = 5_000L,
    ): Boolean {
        val sp = ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
        val lastHash = sp.getString(KEY_LAST_PC_CLIP_HASH, "").orEmpty()
        val ts = sp.getLong(KEY_LAST_PC_CLIP_TS, 0L)
        val lastImg = sp.getBoolean(KEY_LAST_PC_CLIP_IS_IMG, false)
        if (hash.isNotEmpty() && hash == lastHash) return true
        val elapsed = System.currentTimeMillis() - ts
        if (elapsed in 0..windowMs && isImage && lastImg) return true
        return false
    }

    fun updatePcName(ctx: Context, newName: String) {
        updatePcNetworkMetadata(ctx, pcName = newName)
    }

    fun updatePcNetworkMetadata(
        ctx: Context,
        pcName: String? = null,
        lanIp: String? = null,
        tailscaleIp: String? = null,
        tunnelUrl: String? = null,
        port: Int? = null,
    ): PairedPcConfig? {
        val cur = getPairedPc(ctx) ?: return null
        val nextName = pcName?.trim()?.takeIf { it.isNotEmpty() } ?: cur.pcName
        val nextLan = lanIp?.trim()?.takeIf { it.isNotEmpty() } ?: cur.pcLanIp
        val nextTs = tailscaleIp?.trim()?.takeIf { it.isNotEmpty() } ?: cur.pcTailscaleIp
        val nextTun = tunnelUrl?.trim()?.takeIf { it.startsWith("https://") } ?: cur.pcTunnelUrl
        val nextPort = port?.takeIf { it in 1024..65535 } ?: cur.pcPort
        val updated = cur.copy(
            pcName = nextName,
            pcLanIp = nextLan,
            pcTailscaleIp = nextTs,
            pcTunnelUrl = nextTun,
            pcPort = nextPort,
        )
        if (updated != cur) {
            savePairedPc(ctx, updated)
        }
        return updated
    }

    fun getTrackpadSensitivity(ctx: Context): Float =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getFloat(KEY_TRACKPAD_SENS, 1.65f)
            .coerceIn(0.6f, 3.2f)

    fun setTrackpadSensitivity(ctx: Context, sens: Float) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putFloat(KEY_TRACKPAD_SENS, sens.coerceIn(0.6f, 3.2f))
            .apply()
    }

    fun isDirectTouchMode(ctx: Context): Boolean =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_DIRECT_TOUCH, false)

    fun setDirectTouchMode(ctx: Context, direct: Boolean) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(KEY_DIRECT_TOUCH, direct)
            .apply()
    }

    fun getLiveScreenQuality(ctx: Context): Int =
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .getInt(KEY_SCREEN_QUALITY, 60)
            .coerceIn(25, 90)

    fun setLiveScreenQuality(ctx: Context, q: Int) {
        ctx.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
            .edit()
            .putInt(KEY_SCREEN_QUALITY, q.coerceIn(25, 90))
            .apply()
    }
}
