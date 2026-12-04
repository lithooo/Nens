package com.mynotch.companion

import android.Manifest
import android.app.AlertDialog
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.text.InputType
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import org.json.JSONObject
import java.util.EnumMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

class QrScanActivity : AppCompatActivity() {
    private lateinit var previewView: PreviewView
    private lateinit var statusLabel: TextView
    private var camera: Camera? = null
    private var torchOn = false
    private val handlingScan = AtomicBoolean(false)
    private val camExecutor = Executors.newSingleThreadExecutor()
    private val qrReader = QRCodeReader()

    private val camPermLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        if (granted) startCamera() else {
            statusLabel.text = "Camera permission needed to scan QR (or use Manual Entry below)"
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val root = FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
        }
        previewView = PreviewView(this).apply {
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        root.addView(previewView)

        // Sleek dark viewfinder frame
        val frame = FrameLayout(this).apply {
            val sz = (resources.displayMetrics.density * 240).toInt()
            layoutParams = FrameLayout.LayoutParams(sz, sz, Gravity.CENTER)
            background = GradientDrawable().apply {
                setColor(Color.TRANSPARENT)
                setStroke((resources.displayMetrics.density * 2.5f).toInt(), Color.parseColor("#38BDF8"))
                cornerRadius = resources.displayMetrics.density * 22f
            }
        }
        root.addView(frame)

        // Header + bottom controls
        val overlay = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
            val pad = (resources.displayMetrics.density * 22).toInt()
            setPadding(pad, pad * 2, pad, pad * 2)
        }
        val title = TextView(this).apply {
            text = "Pair with Nens PC"
            textSize = 22f
            setTextColor(Color.WHITE)
            setTypeface(null, android.graphics.Typeface.BOLD)
        }
        statusLabel = TextView(this).apply {
            text = "Point camera at the QR in Nens Settings -> Phone Drop"
            textSize = 14f
            setTextColor(Color.parseColor("#CBD5E1"))
            setPadding(0, 12, 0, 0)
        }
        val spacer = LinearLayout(this).apply {
            layoutParams = LinearLayout.LayoutParams(1, 0, 1f)
        }
        val btnRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
        }
        val torchBtn = Button(this).apply {
            text = "Flashlight"
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                torchOn = !torchOn
                camera?.cameraControl?.enableTorch(torchOn)
            }
        }
        val manualBtn = Button(this).apply {
            text = "Manual Pair / Paste JSON"
            setTextColor(Color.BLACK)
            setBackgroundResource(R.drawable.btn_primary)
            setOnClickListener { showManualPairDialog() }
        }
        val lp = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
            marginEnd = 16
        }
        val rp = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.3f)
        btnRow.addView(torchBtn, lp)
        btnRow.addView(manualBtn, rp)

        overlay.addView(title)
        overlay.addView(statusLabel)
        overlay.addView(spacer)
        overlay.addView(btnRow)
        root.addView(overlay)
        setContentView(root)
        NetworkHelper.applySafeInsets(this, overlay)

        if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            startCamera()
        } else {
            camPermLauncher.launch(Manifest.permission.CAMERA)
        }
    }

    override fun onDestroy() {
        camExecutor.shutdownNow()
        super.onDestroy()
    }

    private fun startCamera() {
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            val provider = future.get()
            val preview = Preview.Builder().build().also {
                it.surfaceProvider = previewView.surfaceProvider
            }
            val analysis = ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
            analysis.setAnalyzer(camExecutor) { image ->
                analyzeFrame(image)
            }
            provider.unbindAll()
            camera = provider.bindToLifecycle(this, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
        }, ContextCompat.getMainExecutor(this))
    }

    private fun analyzeFrame(image: ImageProxy) {
        if (handlingScan.get()) {
            image.close()
            return
        }
        try {
            val plane = image.planes.firstOrNull() ?: return
            val buf = plane.buffer
            val bytes = ByteArray(buf.remaining())
            buf.get(bytes)
            val w = image.width
            val h = image.height
            val src = PlanarYUVLuminanceSource(bytes, plane.rowStride, h, 0, 0, w, h, false)
            val hints = EnumMap<DecodeHintType, Any>(DecodeHintType::class.java).apply {
                put(DecodeHintType.TRY_HARDER, true)
            }
            val decoded = runCatching { qrReader.decode(BinaryBitmap(HybridBinarizer(src)), hints) }.getOrNull()
                ?: runCatching { qrReader.decode(BinaryBitmap(HybridBinarizer(src.invert())), hints) }.getOrNull()
            if (decoded != null && decoded.text.isNotBlank()) {
                val txt = decoded.text.trim()
                if (txt.startsWith("{") && handlingScan.compareAndSet(false, true)) {
                    runOnUiThread { handlePairingJson(txt) }
                }
            }
        } finally {
            image.close()
        }
    }

    private fun showManualPairDialog() {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = (resources.displayMetrics.density * 18).toInt()
            setPadding(pad, pad, pad, pad)
        }
        val jsonInput = EditText(this).apply {
            hint = "Paste Pairing JSON from PC (or fill fields below)"
            setTextColor(Color.WHITE)
            setHintTextColor(Color.GRAY)
        }
        val lanInput = EditText(this).apply {
            hint = "PC Local Wi-Fi IP (e.g. 192.168.1.10)"
            setTextColor(Color.WHITE)
            setHintTextColor(Color.GRAY)
        }
        val tsInput = EditText(this).apply {
            hint = "PC Tailscale IP (optional, e.g. 100.x.y.z)"
            setTextColor(Color.WHITE)
            setHintTextColor(Color.GRAY)
        }
        val portInput = EditText(this).apply {
            hint = "Port"
            setText("47821")
            inputType = InputType.TYPE_CLASS_NUMBER
            setTextColor(Color.WHITE)
            setHintTextColor(Color.GRAY)
        }
        val tokInput = EditText(this).apply {
            hint = "256-bit Token"
            setTextColor(Color.WHITE)
            setHintTextColor(Color.GRAY)
        }
        box.addView(jsonInput)
        box.addView(lanInput)
        box.addView(tsInput)
        box.addView(portInput)
        box.addView(tokInput)

        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Manual Pairing")
            .setView(box)
            .setPositiveButton("Pair Now") { _, _ ->
                val raw = jsonInput.text.toString().trim()
                val json = if (raw.startsWith("{")) {
                    raw
                } else {
                    JSONObject()
                        .put("pc_name", "PC")
                        .put("lan_ip", lanInput.text.toString().trim())
                        .put("tailscale_ip", tsInput.text.toString().trim())
                        .put("port", portInput.text.toString().toIntOrNull() ?: 47821)
                        .put("token", tokInput.text.toString().trim())
                        .toString()
                }
                handlePairingJson(json)
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun handlePairingJson(rawJson: String) {
        val parsed = runCatching {
            val o = JSONObject(rawJson)
            val token = o.getString("token").trim()
            require(token.length >= 16)
            PairedPcConfig(
                pcName = o.optString("pc_name", "PC").ifBlank { "PC" },
                pcLanIp = o.optString("lan_ip", ""),
                pcTailscaleIp = o.optString("tailscale_ip", ""),
                pcPort = o.optInt("port", 47821).coerceIn(1024, 65535),
                token = token,
                localListenPort = 47821,
                pcTunnelUrl = o.optString("tunnel_url", "").trim(),
            )
        }.getOrNull()

        if (parsed == null) {
            handlingScan.set(false)
            Toast.makeText(this, "Invalid Nens pairing QR", Toast.LENGTH_SHORT).show()
            return
        }

        statusLabel.text = "Connecting to ${parsed.pcName}..."
        camExecutor.execute {
            try {
                val route = HybridClient.sendHello(this, parsed, isPair = true)
                Prefs.savePairedPc(this, parsed)
                MyNotchReceiverService.start(this)
                runOnUiThread {
                    Toast.makeText(this, "Paired with ${parsed.pcName} ($route) ✓", Toast.LENGTH_LONG).show()
                    finish()
                }
            } catch (t: Throwable) {
                handlingScan.set(false)
                runOnUiThread {
                    statusLabel.text = "Pairing failed: ${t.message}"
                    Toast.makeText(this, "Could not reach PC: ${t.message}", Toast.LENGTH_LONG).show()
                }
            }
        }
    }
}
