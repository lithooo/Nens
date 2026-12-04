package com.mynotch.companion

import android.content.Context
import android.os.Bundle
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity

class ClipboardPushActivity : AppCompatActivity() {
    companion object {
        fun pushCurrentClipboard(
            ctx: Context,
            cfg: PairedPcConfig,
            onDone: (String) -> Unit,
        ) {
            val _cfg = cfg
            ClipboardSyncHelper.captureAndPush(
                ctx = ctx,
                force = true,
                allowOverlay = false,
                allowActivityFallback = false,
                onDone = onDone,
            )
        }
    }

    private var dispatched = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || dispatched) return
        dispatched = true
        val silent = intent?.getBooleanExtra("silent", false) == true
        val cfg = Prefs.getPairedPc(this)
        if (cfg == null) {
            if (!silent) {
                Toast.makeText(this, "Pair Nens PC first", Toast.LENGTH_SHORT).show()
            }
            finish()
            return
        }
        if (silent) {
            ClipboardSyncHelper.captureAndPush(
                ctx = this,
                force = false,
                allowOverlay = false,
                allowActivityFallback = false,
            ) {
                runOnUiThread {
                    finish()
                    @Suppress("DEPRECATION")
                    overridePendingTransition(0, 0)
                }
            }
            window.decorView.postDelayed({
                if (!isFinishing) {
                    finish()
                    @Suppress("DEPRECATION")
                    overridePendingTransition(0, 0)
                }
            }, 350L)
        } else {
            pushCurrentClipboard(this, cfg) { msg ->
                runOnUiThread {
                    Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
                    finish()
                }
            }
        }
    }
}
