package com.mynotch.companion

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import java.io.File
import java.util.concurrent.Executors

class ContinuityCameraActivity : AppCompatActivity() {
    private lateinit var previewView: PreviewView
    private lateinit var statusTv: TextView
    private lateinit var shutterBtn: Button
    private var imageCapture: ImageCapture? = null
    private var lensFacing: Int = CameraSelector.LENS_FACING_BACK
    private var targetAi: Boolean = false
    private val ioExec = Executors.newSingleThreadExecutor()

    private val camPermLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (granted) startCamera() else {
            Toast.makeText(this, "Camera permission required", Toast.LENGTH_SHORT).show()
            finish()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        targetAi = intent.getBooleanExtra("target_ai", false)

        val root = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        previewView = PreviewView(this).apply {
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        root.addView(previewView)

        val d = resources.displayMetrics.density
        val pad = (20 * d).toInt()

        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.TOP,
            )
            setBackgroundColor(Color.parseColor("#88000000"))
            setPadding(pad, (pad * 1.6f).toInt(), pad, pad)
        }
        val titleTv = TextView(this).apply {
            text = if (targetAi) "Continuity Camera -> Ask AI" else "Continuity Camera -> PC Shelf"
            textSize = 18f
            setTextColor(Color.WHITE)
            setTypeface(null, android.graphics.Typeface.BOLD)
        }
        statusTv = TextView(this).apply {
            text = "Snap a photo to send straight to MyNotch on PC"
            textSize = 13f
            setTextColor(Color.parseColor("#CBD5E1"))
            setPadding(0, (4 * d).toInt(), 0, 0)
        }
        topBar.addView(titleTv)
        topBar.addView(statusTv)
        root.addView(topBar)

        val bottomBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM,
            )
            setBackgroundColor(Color.parseColor("#99000000"))
            setPadding(pad, pad, pad, (pad * 1.8f).toInt())
        }
        val cancelBtn = Button(this).apply {
            text = "Cancel"
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { finish() }
        }
        shutterBtn = Button(this).apply {
            text = "Snap Photo"
            setTextColor(Color.BLACK)
            setTypeface(null, android.graphics.Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_primary)
            setOnClickListener { captureAndSend() }
        }
        val flipBtn = Button(this).apply {
            text = "Flip"
            setTextColor(Color.parseColor("#38BDF8"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                lensFacing = if (lensFacing == CameraSelector.LENS_FACING_BACK) {
                    CameraSelector.LENS_FACING_FRONT
                } else {
                    CameraSelector.LENS_FACING_BACK
                }
                startCamera()
            }
        }
        bottomBar.addView(cancelBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = (10 * d).toInt() })
        bottomBar.addView(shutterBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.4f).apply { marginEnd = (10 * d).toInt() })
        bottomBar.addView(flipBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 0.9f))
        root.addView(bottomBar)

        setContentView(root)
        NetworkHelper.applySafeInsets(this, topBar, applyBottomPadding = false, floatingBottomView = bottomBar, floatingBottomBaseMargin = 0)

        if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            startCamera()
        } else {
            camPermLauncher.launch(Manifest.permission.CAMERA)
        }
    }

    private fun startCamera() {
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            val provider = future.get()
            val preview = Preview.Builder().build().also {
                it.surfaceProvider = previewView.surfaceProvider
            }
            val cap = ImageCapture.Builder()
                .setCaptureMode(ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY)
                .build()
            imageCapture = cap
            val selector = CameraSelector.Builder().requireLensFacing(lensFacing).build()
            runCatching {
                provider.unbindAll()
                provider.bindToLifecycle(this, selector, preview, cap)
            }
        }, ContextCompat.getMainExecutor(this))
    }

    private fun captureAndSend() {
        val cap = imageCapture ?: return
        val cfg = Prefs.getPairedPc(this)
        if (cfg == null) {
            Toast.makeText(this, "Pair PC first", Toast.LENGTH_SHORT).show()
            finish()
            return
        }
        shutterBtn.isEnabled = false
        statusTv.text = "Capturing photo..."
        val tmpFile = File(cacheDir, "continuity_${System.currentTimeMillis()}.jpg")
        val opts = ImageCapture.OutputFileOptions.Builder(tmpFile).build()
        cap.takePicture(
            opts,
            ContextCompat.getMainExecutor(this),
            object : ImageCapture.OnImageSavedCallback {
                override fun onImageSaved(outputFileResults: ImageCapture.OutputFileResults) {
                    statusTv.text = "Streaming photo to ${cfg.pcName}..."
                    ioExec.execute {
                        try {
                            val target = if (targetAi) "ai" else "shelf"
                            val rec = tmpFile.inputStream().use { inp ->
                                HybridClient.sendStreamToPc(
                                    this@ContinuityCameraActivity,
                                    cfg,
                                    tmpFile.name,
                                    tmpFile.length(),
                                    inp,
                                    target,
                                ) { _, _, _ -> }
                            }
                            tmpFile.delete()
                            runOnUiThread {
                                val dest = if (targetAi) "Ask AI" else "Shelf"
                                Toast.makeText(
                                    this@ContinuityCameraActivity,
                                    "Photo sent to PC $dest (${rec.route}) ✓",
                                    Toast.LENGTH_SHORT
                                ).show()
                                finish()
                            }
                        } catch (t: Throwable) {
                            tmpFile.delete()
                            runOnUiThread {
                                shutterBtn.isEnabled = true
                                statusTv.text = "Failed: ${t.message}"
                            }
                        }
                    }
                }

                override fun onError(exception: ImageCaptureException) {
                    shutterBtn.isEnabled = true
                    statusTv.text = "Camera error: ${exception.message}"
                }
            },
        )
    }

    override fun onDestroy() {
        ioExec.shutdownNow()
        super.onDestroy()
    }
}
