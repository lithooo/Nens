package com.mynotch.companion

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.PixelFormat
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowManager
import java.security.MessageDigest
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

object ClipboardSyncHelper {
    private const val TAG = "NensClipSync"
    private val mainHandler = Handler(Looper.getMainLooper())
    private val sendExec = Executors.newSingleThreadExecutor()
    private val overlayActive = AtomicBoolean(false)
    private var pendingRunnable: Runnable? = null

    fun sha256Bytes(bytes: ByteArray): String {
        val md = MessageDigest.getInstance("SHA-256")
        val digest = md.digest(bytes)
        return digest.joinToString("") { "%02x".format(it) }
    }

    fun sha256Hex(text: String): String = sha256Bytes(text.toByteArray(Charsets.UTF_8))

    fun looksLikeBinaryGarbage(s: String): Boolean {
        if (s.isEmpty()) return false
        if (s.contains('\u0000')) return true
        val trimmed = s.trimStart()
        if (trimmed.startsWith("\uFFFD" + "PNG") ||
            trimmed.startsWith("\u0089PNG") ||
            trimmed.startsWith("GIF87a") ||
            trimmed.startsWith("GIF89a") ||
            trimmed.startsWith("\uFFFD\uFFFD\uFFFD")
        ) {
            return true
        }
        var total = 0
        var bad = 0
        val cap = minOf(s.length, 128)
        for (i in 0 until cap) {
            val c = s[i]
            total++
            if (c == '\uFFFD' || (c.code < 0x20 && c != '\r' && c != '\n' && c != '\t')) {
                bad++
            }
        }
        return total >= 4 && bad * 8 > total
    }

    fun scheduleBackgroundSync(
        ctx: Context,
        delayMs: Long = 80L,
        allowActivityFallback: Boolean = false,
    ) {
        val appCtx = ctx.applicationContext
        mainHandler.post {
            pendingRunnable?.let { mainHandler.removeCallbacks(it) }
            val r = Runnable {
                captureAndPush(
                    ctx = appCtx,
                    force = false,
                    allowOverlay = true,
                    allowActivityFallback = allowActivityFallback,
                    onDone = null,
                )
            }
            pendingRunnable = r
            mainHandler.postDelayed(r, delayMs.coerceAtLeast(10L))
        }
    }

    fun captureAndPush(
        ctx: Context,
        force: Boolean = false,
        allowOverlay: Boolean = true,
        allowActivityFallback: Boolean = false,
        onDone: ((String) -> Unit)? = null,
    ) {
        val appCtx = ctx.applicationContext
        if (!force && !Prefs.isAutoClipSyncEnabled(appCtx)) return
        val cfg = Prefs.getPairedPc(appCtx)
        if (cfg == null) {
            onDone?.invoke("Pair Nens PC first")
            return
        }
        val cm = appCtx.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        if (cm == null) {
            onDone?.invoke("Clipboard unavailable")
            return
        }

        val direct = runCatching { cm.primaryClip }.getOrNull()
        if (direct != null && direct.itemCount > 0) {
            processClipData(appCtx, cfg, direct, force, onDone)
            return
        }

        // Android 10+ restricts background primaryClip reads unless we briefly hold window focus.
        // Prefer zero-permission TYPE_ACCESSIBILITY_OVERLAY when AccessibilityService is bound,
        // else focusable 1x1 TYPE_APPLICATION_OVERLAY, else silent activity fallback.
        val accSvc = ClipboardSyncAccessibilityService.activeService()
        val canSysOverlay = Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || Settings.canDrawOverlays(appCtx)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
            allowOverlay &&
            (accSvc != null || canSysOverlay) &&
            overlayActive.compareAndSet(false, true)
        ) {
            readWithFocusableOverlay(appCtx, accSvc, cfg, cm, force, allowActivityFallback, onDone)
        } else if (allowActivityFallback) {
            launchSilentActivityFallback(appCtx)
        } else if (force) {
            onDone?.invoke("Phone clipboard is empty")
        }
    }

    private fun readWithFocusableOverlay(
        appCtx: Context,
        accSvc: Context?,
        cfg: PairedPcConfig,
        cm: ClipboardManager,
        force: Boolean,
        allowActivityFallback: Boolean,
        onDone: ((String) -> Unit)?,
    ) {
        mainHandler.post {
            val useAccOverlay = accSvc != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.LOLLIPOP_MR1
            val winCtx = if (useAccOverlay) accSvc!! else appCtx
            val wm = winCtx.getSystemService(Context.WINDOW_SERVICE) as? WindowManager
            if (wm == null) {
                overlayActive.set(false)
                if (allowActivityFallback) launchSilentActivityFallback(appCtx)
                return@post
            }
            val view = View(winCtx)
            // Intentionally omit FLAG_NOT_FOCUSABLE so Android grants brief IME/clipboard window focus.
            val overlayType = if (useAccOverlay) {
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
            } else {
                @Suppress("DEPRECATION")
                WindowManager.LayoutParams.TYPE_PHONE
            }
            val params = WindowManager.LayoutParams(
                1,
                1,
                overlayType,
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                    WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH or
                    WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM,
                PixelFormat.TRANSLUCENT,
            ).apply {
                gravity = Gravity.TOP or Gravity.START
                alpha = 0f
            }

            val done = AtomicBoolean(false)
            val finishOverlay = { readNow: Boolean ->
                if (done.compareAndSet(false, true)) {
                    var foundClip: ClipData? = null
                    try {
                        if (readNow) {
                            foundClip = runCatching { cm.primaryClip }.getOrNull()
                        }
                    } finally {
                        runCatching { wm.removeViewImmediate(view) }
                        overlayActive.set(false)
                    }
                    if (foundClip != null && foundClip.itemCount > 0) {
                        Log.i(TAG, "Captured background clipboard via focusable overlay")
                        processClipData(appCtx, cfg, foundClip, force, onDone)
                    } else if (allowActivityFallback) {
                        Log.i(TAG, "Overlay primaryClip null on SDK ${Build.VERSION.SDK_INT}; using silent focus activity")
                        launchSilentActivityFallback(appCtx)
                    } else if (force) {
                        onDone?.invoke("Phone clipboard is empty")
                    }
                }
            }

            val focusListener = ViewTreeObserver.OnWindowFocusChangeListener { hasFocus ->
                if (hasFocus) {
                    mainHandler.post { finishOverlay(true) }
                }
            }
            view.viewTreeObserver.addOnWindowFocusChangeListener(focusListener)

            val added = runCatching {
                wm.addView(view, params)
                true
            }.getOrDefault(false)
            if (!added) {
                overlayActive.set(false)
                if (allowActivityFallback) launchSilentActivityFallback(appCtx)
                return@post
            }

            // Safety deadline so overlay is removed within <= 60ms even if focus callback doesn't fire
            mainHandler.postDelayed({ finishOverlay(true) }, 55L)
        }
    }

    private fun launchSilentActivityFallback(appCtx: Context) {
        runCatching {
            val intent = Intent(appCtx, ClipboardPushActivity::class.java).apply {
                putExtra("silent", true)
                addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_NO_ANIMATION or
                        Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS
                )
            }
            appCtx.startActivity(intent)
        }.onFailure {
            Log.w(TAG, "Silent ClipboardPushActivity launch failed: ${it.message}")
        }
    }

    fun processClipData(
        ctx: Context,
        cfg: PairedPcConfig,
        clip: ClipData,
        force: Boolean = false,
        onDone: ((String) -> Unit)? = null,
    ) {
        if (clip.itemCount == 0) {
            onDone?.invoke("Phone clipboard is empty")
            return
        }
        val item = clip.getItemAt(0)
        val uri = item.uri
        val descMime = clip.description?.getMimeType(0)?.lowercase().orEmpty()

        // Strict Image vs Text separation
        if (uri != null) {
            val resolvedMime = ctx.contentResolver.getType(uri)?.lowercase().orEmpty()
            val isImage = descMime.startsWith("image/") ||
                resolvedMime.startsWith("image/") ||
                (0 until (clip.description?.mimeTypeCount ?: 0)).any {
                    clip.description?.getMimeType(it)?.lowercase()?.startsWith("image/") == true
                }
            if (!isImage) {
                if (force) onDone?.invoke("Unsupported clipboard URI")
                return
            }
            sendExec.execute {
                val msg = runCatching {
                    val bytes = ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                    if (bytes == null || bytes.isEmpty()) {
                        return@runCatching "Cannot read clipboard image"
                    }
                    val h = sha256Bytes(bytes)
                    if (!force && (h == Prefs.getLastSyncedClipHash(ctx) || Prefs.isWithinPcClipCooldown(ctx, h, isImage = true))) {
                        Log.d(TAG, "Skipped duplicate/echo image clip hash=${h.take(8)}")
                        return@runCatching null
                    }
                    Prefs.setLastSyncedClipHash(ctx, h)
                    val route = HybridClient.sendClipboardImageToPc(ctx, cfg, uri)
                    Log.i(TAG, "Auto-pushed clipboard image to ${cfg.pcName} ($route)")
                    "Sent clipboard image to ${cfg.pcName} ($route) ✓"
                }.getOrElse {
                    Log.w(TAG, "Clipboard image push error: ${it.message}")
                    "Clipboard sync failed: ${it.message}"
                }
                if (msg != null) onDone?.invoke(msg)
            }
            return
        }

        val text = (item.text ?: item.htmlText ?: runCatching { item.coerceToText(ctx) }.getOrNull())
            ?.toString()
            .orEmpty()
        if (text.isBlank() || looksLikeBinaryGarbage(text)) {
            Log.i(TAG, "Ignored blank/binary clipboard text (len=${text.length})")
            if (force) onDone?.invoke("Phone clipboard has no valid text")
            return
        }
        val h = sha256Hex(text)
        if (!force && (h == Prefs.getLastSyncedClipHash(ctx) || Prefs.isWithinPcClipCooldown(ctx, h, isImage = false))) {
            Log.i(TAG, "Skipped duplicate/echo text clip (${text.length} chars, hash=${h.take(8)})")
            return
        }
        Prefs.setLastSyncedClipHash(ctx, h)
        sendExec.execute {
            val msg = runCatching {
                val route = HybridClient.sendClipboardTextToPc(ctx, cfg, text)
                Log.i(TAG, "Auto-pushed clipboard text (${text.length} chars) to ${cfg.pcName} ($route)")
                "Sent clipboard text to ${cfg.pcName} ($route) ✓"
            }.getOrElse {
                Log.w(TAG, "Clipboard text push error (${cfg.pcLanIp}:${cfg.pcPort}): ${it.message}")
                "Clipboard sync failed: ${it.message}"
            }
            onDone?.invoke(msg)
        }
    }
}
