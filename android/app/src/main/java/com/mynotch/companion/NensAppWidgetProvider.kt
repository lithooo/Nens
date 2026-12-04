package com.mynotch.companion

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.widget.RemoteViews

class NensAppWidgetProvider : AppWidgetProvider() {
    companion object {
        fun requestUpdate(ctx: Context) {
            val mgr = AppWidgetManager.getInstance(ctx)
            val ids = mgr.getAppWidgetIds(ComponentName(ctx, NensAppWidgetProvider::class.java))
            if (ids.isNotEmpty()) {
                val intent = Intent(ctx, NensAppWidgetProvider::class.java).apply {
                    action = AppWidgetManager.ACTION_APPWIDGET_UPDATE
                    putExtra(AppWidgetManager.EXTRA_APPWIDGET_IDS, ids)
                }
                ctx.sendBroadcast(intent)
            }
        }

        private fun updateOne(ctx: Context, mgr: AppWidgetManager, widgetId: Int) {
            val views = RemoteViews(ctx.packageName, R.layout.widget_nens)
            val cfg = Prefs.getPairedPc(ctx)
            val routeStatus = Prefs.getLastRouteStatus(ctx)

            if (cfg == null) {
                views.setTextViewText(R.id.widget_title, "Nens")
                views.setTextViewText(R.id.widget_status, "● Unpaired")
                views.setTextColor(R.id.widget_status, Color.parseColor("#FBBF24"))
                views.setTextViewText(R.id.widget_sub, "Open app to scan QR & pair PC")
            } else {
                views.setTextViewText(R.id.widget_title, cfg.pcName)
                val connected = !routeStatus.contains("Offline", ignoreCase = true)
                val dotColor = when {
                    routeStatus.contains("Wi-Fi", ignoreCase = true) -> "#34D399"
                    routeStatus.contains("Cloudflare", ignoreCase = true) -> "#A78BFA"
                    routeStatus.contains("Tailscale", ignoreCase = true) -> "#38BDF8"
                    connected -> "#34D399"
                    else -> "#F87171"
                }
                views.setTextViewText(R.id.widget_status, "● ${if (connected) "Online" else "Offline"}")
                views.setTextColor(R.id.widget_status, Color.parseColor(dotColor))
                views.setTextViewText(R.id.widget_sub, routeStatus)
            }

            val openPi = PendingIntent.getActivity(
                ctx,
                401,
                Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            views.setOnClickPendingIntent(R.id.widget_title, openPi)
            views.setOnClickPendingIntent(R.id.widget_status, openPi)

            val clipPi = PendingIntent.getActivity(
                ctx,
                402,
                Intent(ctx, ClipboardPushActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            views.setOnClickPendingIntent(R.id.widget_btn_clip, clipPi)

            val camPi = PendingIntent.getActivity(
                ctx,
                403,
                Intent(ctx, ContinuityCameraActivity::class.java)
                    .putExtra("target_ai", false)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            views.setOnClickPendingIntent(R.id.widget_btn_cam, camPi)

            mgr.updateAppWidget(widgetId, views)
        }
    }

    override fun onUpdate(context: Context, appWidgetManager: AppWidgetManager, appWidgetIds: IntArray) {
        for (id in appWidgetIds) {
            updateOne(context, appWidgetManager, id)
        }
    }
}
