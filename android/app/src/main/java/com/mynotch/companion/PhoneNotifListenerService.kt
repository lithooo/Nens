package com.mynotch.companion

import android.app.PendingIntent
import android.app.RemoteInput
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

class PhoneNotifListenerService : NotificationListenerService() {
    data class ReplyHandle(
        val actionIntent: PendingIntent,
        val remoteInput: RemoteInput,
        val extras: Bundle?,
        val createdAtMs: Long,
    )

    companion object {
        private val replyHandles = ConcurrentHashMap<String, ReplyHandle>()

        fun isGranted(ctx: Context): Boolean {
            val cn = ComponentName(ctx, PhoneNotifListenerService::class.java)
            val flat = Settings.Secure.getString(ctx.contentResolver, "enabled_notification_listeners").orEmpty()
            return flat.split(':').any { ComponentName.unflattenFromString(it) == cn }
        }

        fun sendDirectReply(ctx: Context, replyKey: String, replyText: String): Boolean {
            val handle = replyHandles[replyKey] ?: return false
            if (replyText.isBlank()) return false
            return runCatching {
                val fillIn = Intent()
                handle.extras?.let { fillIn.putExtras(it) }
                val results = Bundle().apply {
                    putCharSequence(handle.remoteInput.resultKey, replyText)
                }
                RemoteInput.addResultsToIntent(arrayOf(handle.remoteInput), fillIn, results)
                handle.actionIntent.send(ctx, 0, fillIn)
                true
            }.getOrDefault(false)
        }
    }

    private val sendExec = Executors.newSingleThreadExecutor()
    private var lastKey = ""
    private var lastSentMs = 0L

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        val notif = sbn?.notification ?: return
        val pkg = sbn.packageName ?: return
        if (pkg == applicationContext.packageName) return
        if (!Prefs.isNotifForwardEnabled(this)) return
        val cfg = Prefs.getPairedPc(this) ?: return

        val flags = notif.flags
        val isCall = notif.category == android.app.Notification.CATEGORY_CALL
        if (!isCall && MyNotchReceiverService.pcFocusDndActive) return
        if ((flags and android.app.Notification.FLAG_GROUP_SUMMARY) != 0) return
        if (!isCall && (flags and android.app.Notification.FLAG_ONGOING_EVENT) != 0) return
        if (pkg in Prefs.getMutedNotifPackages(this)) return

        val extras = notif.extras
        val title = extras?.getCharSequence(android.app.Notification.EXTRA_TITLE)?.toString()?.trim().orEmpty()
        val body = extras?.getCharSequence(android.app.Notification.EXTRA_TEXT)?.toString()?.trim().orEmpty()
        if (title.isEmpty() && body.isEmpty() && !isCall) return

        val appName = runCatching {
            val ai = packageManager.getApplicationInfo(pkg, 0)
            packageManager.getApplicationLabel(ai).toString()
        }.getOrDefault(pkg.substringAfterLast('.'))

        var replyKey = ""
        var canReply = false
        val actions = notif.actions
        if (!isCall && actions != null) {
            outer@ for (act in actions) {
                val riList = act.remoteInputs ?: continue
                val ri = riList.firstOrNull() ?: continue
                val pi = act.actionIntent ?: continue
                replyKey = sbn.key ?: "$pkg:${System.currentTimeMillis()}"
                replyHandles[replyKey] = ReplyHandle(pi, ri, act.extras, System.currentTimeMillis())
                if (replyHandles.size > 48) {
                    val oldest = replyHandles.entries.minByOrNull { it.value.createdAtMs }?.key
                    if (oldest != null) replyHandles.remove(oldest)
                }
                canReply = true
                break@outer
            }
        }

        val dedup = "$pkg|$title|$body|$isCall"
        val now = System.currentTimeMillis()
        if (dedup == lastKey && now - lastSentMs < 1500L) return
        lastKey = dedup
        lastSentMs = now

        sendExec.execute {
            runCatching {
                HybridClient.sendPhoneNotificationToPc(cfg, appName, title, body, isCall, canReply, replyKey)
            }
        }
    }

    override fun onDestroy() {
        sendExec.shutdownNow()
        super.onDestroy()
    }
}
