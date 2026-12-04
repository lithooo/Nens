package com.mynotch.companion

import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.NotificationCompat
import java.io.ByteArrayInputStream
import java.util.concurrent.Executors

class ShareSendActivity : AppCompatActivity() {
    private val exec = Executors.newSingleThreadExecutor()
    private lateinit var titleTv: TextView
    private lateinit var subTv: TextView
    private lateinit var progressBar: ProgressBar

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        MyNotchReceiverService.ensureChannels(this)

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            val p = (resources.displayMetrics.density * 28).toInt()
            setPadding(p, p, p, p)
        }
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            val p = (resources.displayMetrics.density * 22).toInt()
            setPadding(p, p, p, p)
        }
        titleTv = TextView(this).apply {
            text = "Sending to Nens..."
            textSize = 18f
            setTextColor(Color.WHITE)
            setTypeface(null, android.graphics.Typeface.BOLD)
        }
        subTv = TextView(this).apply {
            text = "Selecting fastest route (Wi-Fi -> Tailscale)"
            textSize = 13f
            setTextColor(Color.parseColor("#94A3B8"))
            setPadding(0, 10, 0, 18)
        }
        progressBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            progress = 0
        }
        card.addView(titleTv)
        card.addView(subTv)
        card.addView(progressBar)
        root.addView(card)
        setContentView(root)
        NetworkHelper.applySafeInsets(this, root)

        val cfg = Prefs.getPairedPc(this)
        if (cfg == null) {
            Toast.makeText(this, "Pair Nens PC first inside the app", Toast.LENGTH_LONG).show()
            startActivity(Intent(this, MainActivity::class.java))
            finish()
            return
        }
        MyNotchReceiverService.start(this)

        val uris = extractSharedUris(intent)
        val sharedText = intent.getStringExtra(Intent.EXTRA_TEXT)

        exec.execute {
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            val notifId = (System.currentTimeMillis() and 0x7FFF_FFFF).toInt().coerceAtLeast(3000)
            try {
                if (uris.isNotEmpty()) {
                    var lastRoute = "Wi-Fi"
                    for ((idx, uri) in uris.withIndex()) {
                        val rec = HybridClient.sendUriToPc(this, cfg, uri) { done, total, route ->
                            lastRoute = route
                            val pct = if (total > 0) ((done * 100L) / total).toInt().coerceIn(0, 100) else 50
                            runOnUiThread {
                                titleTv.text = if (uris.size > 1) {
                                    "Sending ${idx + 1}/${uris.size} · $pct%"
                                } else {
                                    "Sending to ${cfg.pcName} · $pct%"
                                }
                                subTv.text = "Route: $route · ${NetworkHelper.formatBytes(done)}"
                                progressBar.progress = pct
                            }
                            nm.notify(
                                notifId,
                                NotificationCompat.Builder(this, "mynotch_transfers")
                                    .setSmallIcon(android.R.drawable.stat_sys_upload)
                                    .setContentTitle("Sending to ${cfg.pcName} ($route)")
                                    .setContentText("File ${idx + 1}/${uris.size} · $pct%")
                                    .setProgress(100, pct, false)
                                    .setOnlyAlertOnce(true)
                                    .build()
                            )
                        }
                        lastRoute = rec.route
                    }
                    nm.notify(
                        notifId,
                        NotificationCompat.Builder(this, "mynotch_transfers")
                            .setSmallIcon(android.R.drawable.stat_sys_upload_done)
                            .setContentTitle("Sent ${uris.size} item(s) to ${cfg.pcName} ✓")
                            .setContentText("Delivered cleanly via $lastRoute")
                            .setAutoCancel(true)
                            .build()
                    )
                    runOnUiThread {
                        Toast.makeText(this, "Sent to ${cfg.pcName} via $lastRoute ✓", Toast.LENGTH_SHORT).show()
                        finish()
                    }
                } else if (!sharedText.isNullOrBlank()) {
                    val detectedUrl = NetworkHelper.extractHttpUrl(sharedText)
                    if (detectedUrl != null) {
                        val route = HybridClient.sendOpenUrlToPc(this, cfg, detectedUrl)
                        runOnUiThread {
                            Toast.makeText(this, "Opened link on ${cfg.pcName} ($route) ✓", Toast.LENGTH_SHORT).show()
                            finish()
                        }
                    } else {
                        val bytes = sharedText.toByteArray(Charsets.UTF_8)
                        val rec = HybridClient.sendStreamToPc(
                            this,
                            cfg,
                            "shared_note_${System.currentTimeMillis() / 1000}.txt",
                            bytes.size.toLong(),
                            ByteArrayInputStream(bytes),
                        ) { _, _, _ -> }
                        runOnUiThread {
                            Toast.makeText(this, "Sent text note via ${rec.route} ✓", Toast.LENGTH_SHORT).show()
                            finish()
                        }
                    }
                } else {
                    runOnUiThread { finish() }
                }
            } catch (t: Throwable) {
                nm.cancel(notifId)
                runOnUiThread {
                    Toast.makeText(this, "Send failed: ${t.message}", Toast.LENGTH_LONG).show()
                    finish()
                }
            }
        }
    }

    override fun onDestroy() {
        exec.shutdownNow()
        super.onDestroy()
    }

    @Suppress("DEPRECATION")
    private fun extractSharedUris(intent: Intent?): List<Uri> {
        if (intent == null) return emptyList()
        return when (intent.action) {
            Intent.ACTION_SEND -> {
                val u = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM)
                }
                listOfNotNull(u)
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                val list = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
                }
                list ?: emptyList()
            }
            else -> emptyList()
        }
    }
}
