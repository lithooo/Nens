package com.mynotch.companion

import android.accessibilityservice.AccessibilityService
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.provider.Settings
import android.view.accessibility.AccessibilityEvent
import java.lang.ref.WeakReference

class ClipboardSyncAccessibilityService : AccessibilityService() {
    companion object {
        @Volatile
        private var instanceRef: WeakReference<AccessibilityService>? = null

        fun activeService(): AccessibilityService? = instanceRef?.get()

        fun isServiceEnabled(ctx: Context): Boolean {
            val expected = ComponentName(ctx, ClipboardSyncAccessibilityService::class.java)
            val enabled = Settings.Secure.getString(
                ctx.contentResolver,
                Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
            ).orEmpty()
            return enabled.split(':').any { ComponentName.unflattenFromString(it) == expected }
        }

        fun sha256Bytes(bytes: ByteArray): String = ClipboardSyncHelper.sha256Bytes(bytes)

        fun sha256Hex(text: String): String = ClipboardSyncHelper.sha256Hex(text)

        fun looksLikeBinaryGarbage(s: String): Boolean = ClipboardSyncHelper.looksLikeBinaryGarbage(s)
    }

    private var clipMgr: ClipboardManager? = null

    private val clipListener = ClipboardManager.OnPrimaryClipChangedListener {
        ClipboardSyncHelper.scheduleBackgroundSync(this, 100L, allowActivityFallback = false)
    }

    override fun onServiceConnected() {
        super.onServiceConnected()
        instanceRef = WeakReference(this)
        clipMgr = (getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager)?.also {
            runCatching { it.addPrimaryClipChangedListener(clipListener) }
        }
    }

    private fun isCopyClickEvent(event: AccessibilityEvent): Boolean {
        val parts = ArrayList<String>(4)
        event.contentDescription?.toString()?.trim()?.takeIf { it.isNotEmpty() }?.let { parts.add(it) }
        for (cs in event.text) {
            cs?.toString()?.trim()?.takeIf { it.isNotEmpty() }?.let { parts.add(it) }
        }
        if (parts.isEmpty()) return false
        val joined = parts.joinToString(" ").lowercase()
        return joined == "copy" ||
            joined == "cut" ||
            joined == "نسخ" ||
            joined == "قص" ||
            joined.startsWith("copy ") ||
            joined.endsWith(" copy") ||
            joined.contains("copy link") ||
            joined.contains("copy text") ||
            joined.contains("copy url") ||
            joined.contains("copy message") ||
            joined.contains("نسخ ") ||
            joined.contains("تم النسخ")
    }

    private fun isCopyConfirmationEvent(event: AccessibilityEvent): Boolean {
        val parts = ArrayList<String>(4)
        event.contentDescription?.toString()?.trim()?.takeIf { it.isNotEmpty() }?.let { parts.add(it) }
        for (cs in event.text) {
            cs?.toString()?.trim()?.takeIf { it.isNotEmpty() }?.let { parts.add(it) }
        }
        if (parts.isEmpty()) return false
        val joined = parts.joinToString(" ").lowercase()
        return joined.contains("copied") ||
            joined.contains("clipboard") ||
            joined.contains("تم النسخ") ||
            joined.contains("الحافظة")
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event == null) return
        if (!Prefs.isAutoClipSyncEnabled(this)) return
        if (Prefs.getPairedPc(this) == null) return
        @Suppress("DEPRECATION")
        val delay = when (event.eventType) {
            AccessibilityEvent.TYPE_VIEW_CLICKED -> {
                if (isCopyClickEvent(event)) 150L else return
            }
            AccessibilityEvent.TYPE_NOTIFICATION_STATE_CHANGED,
            AccessibilityEvent.TYPE_ANNOUNCEMENT -> {
                if (isCopyConfirmationEvent(event)) 120L else return
            }
            else -> return
        }
        ClipboardSyncHelper.scheduleBackgroundSync(this, delay, allowActivityFallback = false)
    }

    override fun onInterrupt() {}

    override fun onDestroy() {
        instanceRef = null
        clipMgr?.let { cm -> runCatching { cm.removePrimaryClipChangedListener(clipListener) } }
        super.onDestroy()
    }
}
