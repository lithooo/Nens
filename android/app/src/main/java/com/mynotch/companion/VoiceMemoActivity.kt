package com.mynotch.companion

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.media.MediaRecorder
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors

class VoiceMemoActivity : AppCompatActivity() {
    private val ioExec = Executors.newSingleThreadExecutor()
    private val handler = Handler(Looper.getMainLooper())
    private var recorder: MediaRecorder? = null
    private var outFile: File? = null
    private var recording = false
    private var startMs = 0L

    private lateinit var timerTv: TextView
    private lateinit var meterTv: TextView
    private lateinit var recordBtn: Button

    private val micLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (granted) startRecording() else Toast.makeText(this, "Microphone permission needed", Toast.LENGTH_SHORT).show()
    }

    private val tickRunnable = object : Runnable {
        override fun run() {
            if (!recording) return
            val elapsed = (System.currentTimeMillis() - startMs) / 1000L
            timerTv.text = "%02d:%02d".format(elapsed / 60, elapsed % 60)
            val amp = runCatching { recorder?.maxAmplitude ?: 0 }.getOrDefault(0)
            val bars = ((amp / 2200).coerceIn(1, 14))
            meterTv.text = "● REC  " + "▮".repeat(bars) + "▯".repeat(14 - bars)
            handler.postDelayed(this, 100L)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Prefs.getPairedPc(this) == null) {
            Toast.makeText(this, "Pair your PC first", Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        val d = resources.displayMetrics.density
        val pad = (22 * d).toInt()
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.BLACK)
            setPadding(pad, (28 * d).toInt(), pad, pad)
        }

        val hdr = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val titleTv = TextView(this).apply {
            text = "Voice Memo → PC"
            textSize = 22f
            setTextColor(Color.parseColor("#F8FAFC"))
            setTypeface(null, Typeface.BOLD)
        }
        val cancelBtn = Button(this).apply {
            text = "Close"
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                stopRecorderQuiet()
                finish()
            }
        }
        hdr.addView(titleTv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        hdr.addView(cancelBtn)
        root.addView(hdr, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            bottomMargin = (20 * d).toInt()
        })

        val infoCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (14 * d).toInt(), pad, (14 * d).toInt())
        }
        val modeLbl = TextView(this).apply {
            text = "Audio Recording → Nens Shelf"
            textSize = 14f
            setTextColor(Color.parseColor("#E0F2FE"))
            setTypeface(null, Typeface.BOLD)
        }
        val modeSub = TextView(this).apply {
            text = "Records AAC audio and transfers directly to your PC Shelf"
            textSize = 12f
            setTextColor(Color.parseColor("#94A3B8"))
            setPadding(0, (4 * d).toInt(), 0, 0)
        }
        infoCard.addView(modeLbl)
        infoCard.addView(modeSub)
        root.addView(infoCard, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            bottomMargin = (20 * d).toInt()
        })

        val centerCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (36 * d).toInt(), pad, (36 * d).toInt())
        }
        timerTv = TextView(this).apply {
            text = "00:00"
            textSize = 44f
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor("#F8FAFC"))
            setTypeface(null, Typeface.BOLD)
        }
        meterTv = TextView(this).apply {
            text = "Tap Start Recording when ready"
            textSize = 14f
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor("#38BDF8"))
            setPadding(0, (12 * d).toInt(), 0, 0)
        }
        centerCard.addView(timerTv)
        centerCard.addView(meterTv)
        root.addView(centerCard, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f).apply {
            bottomMargin = (22 * d).toInt()
        })

        recordBtn = Button(this).apply {
            text = "Start Recording"
            textSize = 16f
            setTextColor(Color.BLACK)
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_primary)
            setOnClickListener {
                if (recording) stopAndSend() else ensureMicAndStart()
            }
        }
        root.addView(recordBtn, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (58 * d).toInt()))
        setContentView(root)
        NetworkHelper.applySafeInsets(this, root)
    }

    private fun ensureMicAndStart() {
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            startRecording()
        } else {
            micLauncher.launch(Manifest.permission.RECORD_AUDIO)
        }
    }

    private fun startRecording() {
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
        val f = File(cacheDir, "VoiceMemo_$stamp.m4a")
        outFile = f
        val r = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) MediaRecorder(this) else @Suppress("DEPRECATION") MediaRecorder()
        try {
            r.setAudioSource(MediaRecorder.AudioSource.MIC)
            r.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
            r.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
            r.setAudioEncodingBitRate(96_000)
            r.setAudioSamplingRate(44_100)
            r.setOutputFile(f.absolutePath)
            r.prepare()
            r.start()
            recorder = r
            recording = true
            startMs = System.currentTimeMillis()
            recordBtn.text = "Stop & Send to PC"
            recordBtn.setTextColor(Color.WHITE)
            recordBtn.setBackgroundResource(R.drawable.btn_rose)
            meterTv.setTextColor(Color.parseColor("#FB7185"))
            handler.post(tickRunnable)
        } catch (t: Throwable) {
            runCatching { r.release() }
            Toast.makeText(this, "Mic error: ${t.message}", Toast.LENGTH_LONG).show()
        }
    }

    private fun stopRecorderQuiet() {
        recording = false
        handler.removeCallbacks(tickRunnable)
        runCatching { recorder?.stop() }
        runCatching { recorder?.release() }
        recorder = null
    }

    private fun stopAndSend() {
        stopRecorderQuiet()
        val f = outFile ?: return
        val cfg = Prefs.getPairedPc(this) ?: return
        recordBtn.isEnabled = false
        recordBtn.text = "Sending to PC Shelf..."
        ioExec.execute {
            val res = runCatching { HybridClient.uploadVoiceMemo(this, cfg, f) }
            runCatching { f.delete() }
            runOnUiThread {
                res.onSuccess {
                    Toast.makeText(this, "Voice memo saved to PC Shelf ✓", Toast.LENGTH_SHORT).show()
                    finish()
                }.onFailure { err ->
                    recordBtn.isEnabled = true
                    recordBtn.text = "Start Recording"
                    recordBtn.setTextColor(Color.BLACK)
                    recordBtn.setBackgroundResource(R.drawable.btn_primary)
                    Toast.makeText(this, "Upload failed: ${err.message}", Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    override fun onDestroy() {
        stopRecorderQuiet()
        ioExec.shutdownNow()
        super.onDestroy()
    }
}
