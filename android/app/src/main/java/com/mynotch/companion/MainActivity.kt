package com.mynotch.companion

import android.Manifest
import android.annotation.SuppressLint
import android.app.AlertDialog
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.MediaStore
import android.provider.Settings
import android.text.TextUtils
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import java.io.File
import java.net.Socket
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt

class MainActivity : AppCompatActivity() {
    private val ioExec = Executors.newSingleThreadExecutor()
    private val tpExec = Executors.newSingleThreadExecutor()
    private val mainHandler = Handler(Looper.getMainLooper())

    private var activeTab = 0
    private val navTabs = arrayOfNulls<TextView>(4)
    private val pageContainers = arrayOfNulls<LinearLayout>(4)

    // Home Tab Views
    private lateinit var titleSubTv: TextView
    private lateinit var pairBtn: Button
    private lateinit var routeBadge: TextView
    private lateinit var pingBtn: Button
    private lateinit var pcDetailTv: TextView
    private lateinit var ipsDetailTv: TextView
    private lateinit var camShelfBtn: Button
    private lateinit var camAiBtn: Button
    private lateinit var sendBtn: Button
    private lateinit var clipPcBtn: Button
    private lateinit var voiceMemoBtn: Button
    private lateinit var openTrackpadBtn: Button
    private lateinit var pcFilesBtn: Button
    private lateinit var historyContainer: LinearLayout

    // Remote Tab Views
    private lateinit var remoteGlowBanner: View
    private lateinit var remoteHeaderSub: TextView
    private lateinit var remoteSessionsScroll: HorizontalScrollView
    private lateinit var remoteSessionsRow: LinearLayout
    private lateinit var remoteTrackTv: TextView
    private lateinit var remoteArtistTv: TextView
    private lateinit var remotePlayBtn: Button
    private lateinit var remoteVolLabelTv: TextView
    private lateinit var remoteVolSlider: AppleCapsuleSliderView
    private lateinit var remoteMuteBtn: Button
    private var selectedMediaSessionId: String = ""
    private var lastSessions: List<MediaSessionItem> = emptyList()

    // Trackpad Tab Views
    private lateinit var tpScreenToggleBtn: Button
    private lateinit var tpMonitorBtn: Button
    private lateinit var tpScreenImg: ImageView
    private lateinit var tpHintTv: TextView
    private lateinit var tpSensLabelTv: TextView
    private lateinit var tpSensSlider: AppleCapsuleSliderView
    private var tpSocket: HybridClient.TrackpadSocketClient? = null
    private var tpScreenOn = false
    private var tpMonitors: List<MonitorInfo> = listOf(MonitorInfo(0, "Display 1", 1920, 1080, true))
    private var tpMonIdx = 0
    private var tpStreamStop = AtomicBoolean(true)
    private val tpStreamGen = AtomicLong(0L)
    private val tpStreamSocketRef = AtomicReference<Socket?>(null)
    private var tpStreamThread: Thread? = null
    private var mainNetCallback: ConnectivityManager.NetworkCallback? = null
    private val mainNetGen = AtomicLong(0L)
    private val heartbeatRunnable = object : Runnable {
        override fun run() {
            pingNow(silent = true)
            if (activeTab == 1) refreshRemoteStatus()
            mainHandler.postDelayed(this, 30_000L)
        }
    }

    // Embedded Trackpad gesture state
    private var tpLastX = 0f
    private var tpLastY = 0f
    private var tpLastMidY = 0f
    private var tpDownX = 0f
    private var tpDownY = 0f
    private var tpDownMs = 0L
    private var tpLastTapUpMs = 0L
    private var tpLastTapUpX = 0f
    private var tpLastTapUpY = 0f
    private var tpDragHold = false
    private var tpMaxPointers = 0
    private var tpMoved = false
    private var tpAccDx = 0f
    private var tpAccDy = 0f
    private var tpAccScroll = 0f
    private var tpFlushPending = false
    private var tpSlop = 12f

    // Settings & Test Lab Views
    private lateinit var clipSyncStatusTv: TextView
    private lateinit var clipSyncToggleBtn: Button
    private lateinit var clipAccessBtn: Button
    private lateinit var overlayStatusTv: TextView
    private lateinit var overlayBtn: Button
    private lateinit var adbLogsStatusTv: TextView
    private lateinit var notifStatusTv: TextView
    private lateinit var notifToggleBtn: Button
    private lateinit var notifPermBtn: Button
    private lateinit var notifAppsBtn: Button
    private lateinit var galleryStatusTv: TextView
    private lateinit var galleryPermBtn: Button
    private lateinit var batteryStatusTv: TextView
    private lateinit var batteryBtn: Button
    private lateinit var autoScreenshotStatusTv: TextView
    private lateinit var autoScreenshotToggleBtn: Button
    private lateinit var pcBatteryAlertsStatusTv: TextView
    private lateinit var pcBatteryAlertsToggleBtn: Button
    private lateinit var labResultTv: TextView

    private var lastAmbientRgb = intArrayOf(56, 189, 248)

    private val tpFlushRunnable = Runnable {
        tpFlushPending = false
        val dx = tpAccDx.roundToInt()
        val dy = tpAccDy.roundToInt()
        val sc = tpAccScroll.roundToInt()
        tpAccDx -= dx
        tpAccDy -= dy
        tpAccScroll -= sc
        val sock = ensureTrackpadSocket() ?: return@Runnable
        if (dx != 0 || dy != 0) tpExec.execute { sock.sendMove(dx, dy) }
        if (sc != 0) tpExec.execute { sock.sendScroll(sc) }
    }

    private val stateReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            refreshUi()
        }
    }

    private val pickFilesLauncher = registerForActivityResult(
        ActivityResultContracts.OpenMultipleDocuments()
    ) { uris ->
        if (uris.isNotEmpty()) sendUris(uris)
    }

    private val notifPermLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) {}

    private val galleryPermLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { granted ->
        refreshUi()
        val msg = if (granted) "Gallery sync enabled ✓" else "Gallery permission denied"
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        MyNotchReceiverService.ensureChannels(this)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notifPermLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        tpSlop = ViewConfiguration.get(this).scaledTouchSlop.toFloat().coerceAtLeast(10f)

        val d = resources.displayMetrics.density
        val pad = (18 * d).toInt()
        val btnH = (48 * d).toInt()

        val rootFrame = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }

        val mainScroll = ScrollView(this).apply {
            setBackgroundColor(Color.BLACK)
            isFillViewport = true
        }
        val scrollBody = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, (16 * d).toInt(), pad, (104 * d).toInt())
        }

        // Top Header (Always crisp on OLED Black)
        val headerRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val titleCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val brandTv = TextView(this).apply {
            text = "Nens Companion"
            textSize = 25f
            setTextColor(Color.parseColor("#F8FAFC"))
            setTypeface(null, Typeface.BOLD)
        }
        titleSubTv = TextView(this).apply {
            text = "Connect to PC"
            textSize = 12.5f
            setTextColor(Color.parseColor("#94A3B8"))
        }
        titleCol.addView(brandTv)
        titleCol.addView(titleSubTv)

        pairBtn = Button(this).apply {
            text = "Scan QR"
            textSize = 12f
            setTextColor(Color.parseColor("#E0F2FE"))
            setBackgroundResource(R.drawable.pill_chip)
            setPadding((14 * d).toInt(), (6 * d).toInt(), (14 * d).toInt(), (6 * d).toInt())
            setOnClickListener { startActivity(Intent(this@MainActivity, QrScanActivity::class.java)) }
        }
        headerRow.addView(titleCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        headerRow.addView(pairBtn)
        scrollBody.addView(headerRow, marginBottom((14 * d).toInt()))

        // Build 4 Tab Containers
        val homeTab = buildHomeTab(d, pad, btnH)
        val remoteTab = buildRemoteTab(d, pad)
        val trackpadTab = buildTrackpadTab(d, pad)
        val settingsTab = buildSettingsAndLabTab(d, pad)

        pageContainers[0] = homeTab
        pageContainers[1] = remoteTab
        pageContainers[2] = trackpadTab
        pageContainers[3] = settingsTab

        scrollBody.addView(homeTab)
        scrollBody.addView(remoteTab)
        scrollBody.addView(trackpadTab)
        scrollBody.addView(settingsTab)

        mainScroll.addView(scrollBody)
        rootFrame.addView(mainScroll, FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.MATCH_PARENT,
        ))

        // Floating Borderless OLED Bottom Navigation Bar
        val navShell = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            background = GradientDrawable().apply {
                setColor(Color.parseColor("#E6121214"))
                cornerRadius = 28 * d
            }
            val p = (6 * d).toInt()
            setPadding(p, p, p, p)
        }
        val tabLabels = arrayOf("Home", "Remote", "Trackpad", "Settings")
        for (i in tabLabels.indices) {
            val tv = TextView(this).apply {
                text = tabLabels[i]
                textSize = 12.5f
                gravity = Gravity.CENTER
                setTypeface(null, Typeface.BOLD)
                setPadding((8 * d).toInt(), (10 * d).toInt(), (8 * d).toInt(), (10 * d).toInt())
                setOnClickListener { selectTab(i) }
            }
            navTabs[i] = tv
            navShell.addView(tv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
        rootFrame.addView(navShell, FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
            Gravity.BOTTOM,
        ).apply {
            marginStart = (16 * d).toInt()
            marginEnd = (16 * d).toInt()
            bottomMargin = (14 * d).toInt()
        })

        setContentView(rootFrame)
        NetworkHelper.applySafeInsets(
            this,
            scrollBody,
            applyBottomPadding = true,
            floatingBottomView = navShell,
            floatingBottomBaseMargin = (14 * d).toInt(),
        )
        selectTab(0)

        if (Prefs.getPairedPc(this) != null) {
            MyNotchReceiverService.start(this)
        }
    }

    private fun buildHomeTab(d: Float, pad: Int, btnH: Int): LinearLayout {
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }

        // Status Card
        val statusCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (15 * d).toInt(), pad, (15 * d).toInt())
        }
        val statusTop = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        routeBadge = TextView(this).apply {
            text = "● Connect to PC"
            textSize = 14.5f
            setTextColor(Color.parseColor("#FBBF24"))
            setTypeface(null, Typeface.BOLD)
        }
        pingBtn = Button(this).apply {
            text = "Ping"
            textSize = 11.5f
            setTextColor(Color.parseColor("#38BDF8"))
            setBackgroundResource(R.drawable.pill_chip)
            setPadding((12 * d).toInt(), (4 * d).toInt(), (12 * d).toInt(), (4 * d).toInt())
            setOnClickListener { pingNow() }
        }
        statusTop.addView(routeBadge, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        statusTop.addView(pingBtn)

        pcDetailTv = TextView(this).apply {
            textSize = 12.5f
            setTextColor(Color.parseColor("#CBD5E1"))
            setPadding(0, (8 * d).toInt(), 0, (4 * d).toInt())
        }
        ipsDetailTv = TextView(this).apply {
            textSize = 11.5f
            setTextColor(Color.parseColor("#64748B"))
        }
        statusCard.addView(statusTop)
        statusCard.addView(pcDetailTv)
        statusCard.addView(ipsDetailTv)
        col.addView(statusCard, marginBottom((12 * d).toInt()))

        // Action Row 1: Camera -> Shelf | Camera -> Ask AI
        val camRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        camShelfBtn = Button(this).apply {
            text = "Camera → Shelf"
            textSize = 13f
            setTextColor(Color.BLACK)
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_primary)
            setOnClickListener {
                startActivity(Intent(this@MainActivity, ContinuityCameraActivity::class.java).putExtra("target_ai", false))
            }
        }
        camAiBtn = Button(this).apply {
            text = "Camera → Ask AI"
            textSize = 13f
            setTextColor(Color.parseColor("#A7F3D0"))
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_emerald)
            setOnClickListener {
                startActivity(Intent(this@MainActivity, ContinuityCameraActivity::class.java).putExtra("target_ai", true))
            }
        }
        camRow.addView(camShelfBtn, LinearLayout.LayoutParams(0, btnH, 1f).apply { marginEnd = (10 * d).toInt() })
        camRow.addView(camAiBtn, LinearLayout.LayoutParams(0, btnH, 1f))
        col.addView(camRow, marginBottom((10 * d).toInt()))

        // Action Row 2: Send Files | Push Clipboard
        val fileRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        sendBtn = Button(this).apply {
            text = "Send Files"
            textSize = 13f
            setTextColor(Color.WHITE)
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { pickFilesLauncher.launch(arrayOf("*/*")) }
        }
        clipPcBtn = Button(this).apply {
            text = "Push Clipboard"
            textSize = 13f
            setTextColor(Color.parseColor("#E0F2FE"))
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { pushClipboardNow() }
        }
        fileRow.addView(sendBtn, LinearLayout.LayoutParams(0, btnH, 1f).apply { marginEnd = (10 * d).toInt() })
        fileRow.addView(clipPcBtn, LinearLayout.LayoutParams(0, btnH, 1f))
        col.addView(fileRow, marginBottom((10 * d).toInt()))

        // Action Row 3: Voice Memo (Audio only) | Fullscreen Trackpad
        val studioRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        voiceMemoBtn = Button(this).apply {
            text = "Voice Memo"
            textSize = 13f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { startActivity(Intent(this@MainActivity, VoiceMemoActivity::class.java)) }
        }
        openTrackpadBtn = Button(this).apply {
            text = "Live Screen & Pad"
            textSize = 13f
            setTextColor(Color.parseColor("#E0F2FE"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                startActivity(Intent(this@MainActivity, TrackpadActivity::class.java))
            }
        }
        studioRow.addView(voiceMemoBtn, LinearLayout.LayoutParams(0, btnH, 1f).apply { marginEnd = (10 * d).toInt() })
        studioRow.addView(openTrackpadBtn, LinearLayout.LayoutParams(0, btnH, 1f))
        col.addView(studioRow, marginBottom((10 * d).toInt()))

        pcFilesBtn = Button(this).apply {
            text = "Browse PC Files (Desktop & Downloads)"
            textSize = 13f
            setTextColor(Color.parseColor("#E0F2FE"))
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                startActivity(Intent(this@MainActivity, PcFilesActivity::class.java))
            }
        }
        col.addView(pcFilesBtn, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, btnH).apply {
            bottomMargin = (16 * d).toInt()
        })

        val histTitle = TextView(this).apply {
            text = "Recent Transfers"
            textSize = 15.5f
            setTextColor(Color.parseColor("#F8FAFC"))
            setTypeface(null, Typeface.BOLD)
            setPadding(0, 0, 0, (10 * d).toInt())
        }
        col.addView(histTitle)

        historyContainer = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        col.addView(historyContainer)
        return col
    }

    private fun buildRemoteTab(d: Float, pad: Int): LinearLayout {
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }

        val mediaCard = FrameLayout(this).apply {
            background = GradientDrawable().apply {
                setColor(Color.parseColor("#121214"))
                cornerRadius = 20 * d
            }
            clipToOutline = true
        }
        remoteGlowBanner = View(this).apply {
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                (140 * d).toInt(),
            )
        }
        mediaCard.addView(remoteGlowBanner)

        val mediaInner = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, (16 * d).toInt(), pad, (16 * d).toInt())
        }
        val hdr = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        remoteHeaderSub = TextView(this).apply {
            text = "Now Playing · PC"
            textSize = 12f
            setTextColor(Color.parseColor("#94A3B8"))
        }
        val refBtn = Button(this).apply {
            text = "Refresh"
            textSize = 11.5f
            setTextColor(Color.parseColor("#E0F2FE"))
            setBackgroundResource(R.drawable.pill_chip)
            setPadding((10 * d).toInt(), (4 * d).toInt(), (10 * d).toInt(), (4 * d).toInt())
            setOnClickListener { refreshRemoteStatus() }
        }
        hdr.addView(remoteHeaderSub, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        hdr.addView(refBtn)
        mediaInner.addView(hdr)

        remoteSessionsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        remoteSessionsScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            visibility = View.GONE
            setPadding(0, (10 * d).toInt(), 0, (2 * d).toInt())
            addView(remoteSessionsRow)
        }
        mediaInner.addView(remoteSessionsScroll)

        remoteTrackTv = TextView(this).apply {
            text = "No Active Media"
            textSize = 18.5f
            setTextColor(Color.WHITE)
            setTypeface(null, Typeface.BOLD)
            setPadding(0, (12 * d).toInt(), 0, (4 * d).toInt())
        }
        remoteArtistTv = TextView(this).apply {
            text = "Play music or video on your PC"
            textSize = 13f
            setTextColor(Color.parseColor("#94A3B8"))
            setPadding(0, 0, 0, (16 * d).toInt())
        }
        mediaInner.addView(remoteTrackTv)
        mediaInner.addView(remoteArtistTv)

        val ctrlRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val prevBtn = Button(this).apply {
            text = "⏮ Prev"
            textSize = 13.5f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { sendRemote("prev") }
        }
        remotePlayBtn = Button(this).apply {
            text = "Play / Pause"
            textSize = 14f
            setTextColor(Color.BLACK)
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_primary)
            setOnClickListener { sendRemote("play_pause") }
        }
        val nextBtn = Button(this).apply {
            text = "Next ⏭"
            textSize = 13.5f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { sendRemote("next") }
        }
        ctrlRow.addView(prevBtn, LinearLayout.LayoutParams(0, (48 * d).toInt(), 1f).apply { marginEnd = (8 * d).toInt() })
        ctrlRow.addView(remotePlayBtn, LinearLayout.LayoutParams(0, (48 * d).toInt(), 1.4f).apply { marginEnd = (8 * d).toInt() })
        ctrlRow.addView(nextBtn, LinearLayout.LayoutParams(0, (48 * d).toInt(), 1f))
        mediaInner.addView(ctrlRow)
        mediaCard.addView(mediaInner)
        col.addView(mediaCard, marginBottom((12 * d).toInt()))

        // System Volume Capsule Card
        val volCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (14 * d).toInt(), pad, (14 * d).toInt())
        }
        val volTop = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        remoteVolLabelTv = TextView(this).apply {
            text = "System Volume · --%"
            textSize = 14f
            setTextColor(Color.WHITE)
            setTypeface(null, Typeface.BOLD)
        }
        remoteMuteBtn = Button(this).apply {
            text = "Mute"
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.pill_chip)
            setOnClickListener { sendRemote("mute") }
        }
        volTop.addView(remoteVolLabelTv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        volTop.addView(remoteMuteBtn)
        volCard.addView(volTop, marginBottom((8 * d).toInt()))

        remoteVolSlider = AppleCapsuleSliderView(this).apply {
            onProgressLive = { pct ->
                remoteVolLabelTv.text = "System Volume · $pct%"
            }
            onProgressCommit = { pct ->
                sendRemote("volume", pct)
            }
        }
        volCard.addView(remoteVolSlider, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
        ))
        col.addView(volCard, marginBottom((12 * d).toInt()))

        // Power Actions Row
        val pwrCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (14 * d).toInt(), pad, (14 * d).toInt())
        }
        val pwrTitle = TextView(this).apply {
            text = "PC Power"
            textSize = 14f
            setTextColor(Color.parseColor("#94A3B8"))
            setTypeface(null, Typeface.BOLD)
            setPadding(0, 0, 0, (10 * d).toInt())
        }
        pwrCard.addView(pwrTitle)

        val pwrRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val lockBtn = Button(this).apply {
            text = "Lock PC"
            textSize = 12.5f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { sendRemote("lock") }
        }
        val dispBtn = Button(this).apply {
            text = "Display Off"
            textSize = 12.5f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { sendRemote("monitor_off") }
        }
        val sleepBtn = Button(this).apply {
            text = "Sleep"
            textSize = 12.5f
            setTextColor(Color.parseColor("#FCA5A5"))
            setBackgroundResource(R.drawable.btn_rose)
            setOnClickListener {
                AlertDialog.Builder(this@MainActivity)
                    .setTitle("Sleep PC?")
                    .setPositiveButton("Sleep") { _, _ -> sendRemote("sleep") }
                    .setNegativeButton("Cancel", null)
                    .show()
            }
        }
        pwrRow.addView(lockBtn, LinearLayout.LayoutParams(0, (44 * d).toInt(), 1f).apply { marginEnd = (8 * d).toInt() })
        pwrRow.addView(dispBtn, LinearLayout.LayoutParams(0, (44 * d).toInt(), 1f).apply { marginEnd = (8 * d).toInt() })
        pwrRow.addView(sleepBtn, LinearLayout.LayoutParams(0, (44 * d).toInt(), 0.9f))
        pwrCard.addView(pwrRow)

        val shotBtn = Button(this).apply {
            text = "Screenshot PC (Full Resolution)"
            textSize = 13f
            setTextColor(Color.parseColor("#E0F2FE"))
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { captureAndPreviewPcScreenshot() }
        }
        pwrCard.addView(shotBtn, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            (46 * d).toInt(),
        ).apply {
            topMargin = (10 * d).toInt()
        })
        col.addView(pwrCard)

        updateAmbientGlowBackground(lastAmbientRgb)
        return col
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun buildTrackpadTab(d: Float, pad: Int): LinearLayout {
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }

        // Top Toggle Bar
        val topBar = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        tpScreenToggleBtn = Button(this).apply {
            text = "Live Screen: OFF"
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { toggleEmbeddedScreen(!tpScreenOn) }
        }
        tpMonitorBtn = Button(this).apply {
            text = "Display 1"
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { cycleEmbeddedMonitor() }
        }
        val kbBtn = Button(this).apply {
            text = "⌨ KB"
            textSize = 12f
            setTextColor(Color.parseColor("#E0F2FE"))
            setBackgroundResource(R.drawable.btn_secondary)
        }
        val fsLaunchBtn = Button(this).apply {
            text = "Full"
            textSize = 12f
            setTextColor(Color.BLACK)
            setTypeface(null, Typeface.BOLD)
            setBackgroundResource(R.drawable.btn_primary)
            setOnClickListener {
                val wasScreenOn = tpScreenOn
                toggleEmbeddedScreen(false)
                startActivity(
                    Intent(this@MainActivity, TrackpadActivity::class.java)
                        .putExtra("start_screen", wasScreenOn)
                        .putExtra("monitor_index", tpMonIdx)
                )
            }
        }
        topBar.addView(tpScreenToggleBtn, LinearLayout.LayoutParams(0, (42 * d).toInt(), 1.15f).apply { marginEnd = (6 * d).toInt() })
        topBar.addView(tpMonitorBtn, LinearLayout.LayoutParams(0, (42 * d).toInt(), 0.9f).apply { marginEnd = (6 * d).toInt() })
        topBar.addView(kbBtn, LinearLayout.LayoutParams(0, (42 * d).toInt(), 0.72f).apply { marginEnd = (6 * d).toInt() })
        topBar.addView(fsLaunchBtn, LinearLayout.LayoutParams(0, (42 * d).toInt(), 0.72f))
        col.addView(topBar, marginBottom((10 * d).toInt()))

        // Embedded Trackpad + Screen Surface
        val tpSurface = FrameLayout(this).apply {
            setBackgroundResource(R.drawable.trackpad_surface)
            clipToOutline = true
        }
        tpScreenImg = ImageView(this).apply {
            scaleType = ImageView.ScaleType.FIT_CENTER
            visibility = View.GONE
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        tpHintTv = TextView(this).apply {
            text = "Relative Trackpad\n1-Finger Move / Tap = Left Click\n2-Finger Drag = Scroll · 2-Finger Tap = Right Click\nDouble-Tap & Hold = Drag Items"
            textSize = 13f
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor("#64748B"))
            setPadding(pad, pad, pad, pad)
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
                Gravity.CENTER,
            )
        }
        tpSurface.addView(tpScreenImg)
        tpSurface.addView(tpHintTv)

        tpSurface.setOnTouchListener { view, ev ->
            val now = System.currentTimeMillis()
            val sens = Prefs.getTrackpadSensitivity(this)
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    view.parent?.requestDisallowInterceptTouchEvent(true)
                    tpLastX = ev.x
                    tpLastY = ev.y
                    tpDownX = ev.x
                    tpDownY = ev.y
                    tpDownMs = now
                    tpMaxPointers = 1
                    tpMoved = false
                    tpDragHold = false
                    if ((now - tpLastTapUpMs) < 280L && hypot((ev.x - tpLastTapUpX).toDouble(), (ev.y - tpLastTapUpY).toDouble()) < 55f * d) {
                        tpDragHold = true
                        tpMoved = true
                        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                        ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendMouseDown("left") } }
                    }
                    true
                }
                MotionEvent.ACTION_POINTER_DOWN -> {
                    tpMaxPointers = maxOf(tpMaxPointers, ev.pointerCount)
                    if (tpDragHold) {
                        tpDragHold = false
                        ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendMouseUp("left") } }
                    }
                    if (ev.pointerCount >= 2) {
                        tpLastMidY = (ev.getY(0) + ev.getY(1)) * 0.5f
                    }
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    if (ev.pointerCount >= 2) {
                        tpMaxPointers = maxOf(tpMaxPointers, ev.pointerCount)
                        val midY = (ev.getY(0) + ev.getY(1)) * 0.5f
                        val dy = midY - tpLastMidY
                        tpLastMidY = midY
                        if (abs(dy) > 1.2f) {
                            tpMoved = true
                            tpAccScroll += dy * 1.4f
                            scheduleTpFlush()
                        }
                    } else if (ev.pointerCount == 1 && tpMaxPointers == 1) {
                        val dx = (ev.x - tpLastX) * sens
                        val dy = (ev.y - tpLastY) * sens
                        tpLastX = ev.x
                        tpLastY = ev.y
                        if (!tpMoved && hypot((ev.x - tpDownX).toDouble(), (ev.y - tpDownY).toDouble()) > tpSlop) {
                            tpMoved = true
                        }
                        tpAccDx += dx
                        tpAccDy += dy
                        scheduleTpFlush()
                    }
                    true
                }
                MotionEvent.ACTION_POINTER_UP -> {
                    val elapsed = now - tpDownMs
                    if (!tpMoved && tpMaxPointers >= 2 && ev.pointerCount == 2 && elapsed < 360L) {
                        ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendClick("right") } }
                        tpMoved = true
                    }
                    true
                }
                MotionEvent.ACTION_UP -> {
                    view.parent?.requestDisallowInterceptTouchEvent(false)
                    val elapsed = now - tpDownMs
                    if (tpDragHold) {
                        tpDragHold = false
                        ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendMouseUp("left") } }
                    } else if (!tpMoved && elapsed < 280L) {
                        val btn = if (tpMaxPointers >= 2) "right" else "left"
                        ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendClick(btn) } }
                        if (tpMaxPointers == 1) {
                            tpLastTapUpMs = now
                            tpLastTapUpX = ev.x
                            tpLastTapUpY = ev.y
                        }
                    }
                    true
                }
                MotionEvent.ACTION_CANCEL -> {
                    view.parent?.requestDisallowInterceptTouchEvent(false)
                    if (tpDragHold) {
                        tpDragHold = false
                        ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendMouseUp("left") } }
                    }
                    true
                }
                else -> false
            }
        }
        col.addView(tpSurface, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            (270 * d).toInt(),
        ).apply { bottomMargin = (8 * d).toInt() })

        // Mobile Unicode Keyboard Sentinel + Scrollable OLED PC Shortcut Bar
        NetworkHelper.attachRemoteKeyboardAndShortcutBar(
            activity = this,
            parent = col,
            toggleButton = kbBtn,
            onText = { txt -> ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendText(txt) } } },
            onKey = { k -> ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendKey(k) } } },
            onCombo = { c -> ensureTrackpadSocket()?.let { s -> tpExec.execute { s.sendCombo(c) } } },
        )

        // Trackpad Sensitivity Card
        val sensCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (12 * d).toInt(), pad, (12 * d).toInt())
        }
        val curSens = Prefs.getTrackpadSensitivity(this)
        tpSensLabelTv = TextView(this).apply {
            text = "Cursor Sensitivity · ${String.format(Locale.US, "%.2fx", curSens)}"
            textSize = 13f
            setTextColor(Color.parseColor("#CBD5E1"))
        }
        tpSensSlider = AppleCapsuleSliderView(this).apply {
            progress = (((curSens - 0.6f) / 2.6f) * 100f).roundToInt().coerceIn(0, 100)
            onProgressLive = { p ->
                val s = 0.6f + (p / 100f) * 2.6f
                tpSensLabelTv.text = "Cursor Sensitivity · ${String.format(Locale.US, "%.2fx", s)}"
            }
            onProgressCommit = { p ->
                val s = 0.6f + (p / 100f) * 2.6f
                Prefs.setTrackpadSensitivity(this@MainActivity, s)
            }
        }
        sensCard.addView(tpSensLabelTv, marginBottom((6 * d).toInt()))
        sensCard.addView(tpSensSlider)
        col.addView(sensCard)

        return col
    }

    private fun buildSettingsAndLabTab(d: Float, pad: Int): LinearLayout {
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }

        // 1. Background Clipboard & Overlay Card
        val clipCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (14 * d).toInt(), pad, (14 * d).toInt())
        }
        clipCard.addView(sectionTitle("Automatic Background Clipboard Sync"))
        clipSyncStatusTv = bodyLabel("")
        clipCard.addView(clipSyncStatusTv, marginBottom((10 * d).toInt()))
        val csRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        clipSyncToggleBtn = Button(this).apply {
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                Prefs.setAutoClipSyncEnabled(this@MainActivity, !Prefs.isAutoClipSyncEnabled(this@MainActivity))
                refreshUi()
            }
        }
        clipAccessBtn = Button(this).apply {
            text = "Accessibility"
            textSize = 12f
            setTextColor(Color.parseColor("#38BDF8"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                Toast.makeText(this@MainActivity, "Enable 'Nens Auto-Sync Clipboard' under Downloaded Apps", Toast.LENGTH_LONG).show()
                startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
            }
        }
        csRow.addView(clipSyncToggleBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = (8 * d).toInt() })
        csRow.addView(clipAccessBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.15f))
        clipCard.addView(csRow, marginBottom((10 * d).toInt()))

        overlayStatusTv = bodyLabel("")
        overlayBtn = Button(this).apply {
            text = "Grant Display Over Apps"
            textSize = 12f
            setTextColor(Color.parseColor("#E0F2FE"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                val i = Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:$packageName"))
                runCatching { startActivity(i) }.onFailure {
                    startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION))
                }
            }
        }
        clipCard.addView(overlayStatusTv, marginBottom((6 * d).toInt()))
        clipCard.addView(overlayBtn, marginBottom((10 * d).toInt()))

        adbLogsStatusTv = bodyLabel("")
        val copyAdbBtn = Button(this).apply {
            text = "Copy Optional ADB READ_LOGS Command"
            textSize = 11.5f
            setTextColor(Color.parseColor("#94A3B8"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                val cmd = "adb shell pm grant $packageName android.permission.READ_LOGS"
                val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                cm?.setPrimaryClip(ClipData.newPlainText("ADB Command", cmd))
                Toast.makeText(this@MainActivity, "Copied ADB command to clipboard", Toast.LENGTH_SHORT).show()
            }
        }
        clipCard.addView(adbLogsStatusTv, marginBottom((6 * d).toInt()))
        clipCard.addView(copyAdbBtn)
        col.addView(clipCard, marginBottom((12 * d).toInt()))

        // 2. Notification, Gallery & Battery Card
        val permCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (14 * d).toInt(), pad, (14 * d).toInt())
        }
        permCard.addView(sectionTitle("Notifications, Gallery & Battery"))
        notifStatusTv = bodyLabel("")
        permCard.addView(notifStatusTv, marginBottom((8 * d).toInt()))
        val notifRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        notifToggleBtn = Button(this).apply {
            textSize = 11.5f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                Prefs.setNotifForwardEnabled(this@MainActivity, !Prefs.isNotifForwardEnabled(this@MainActivity))
                refreshUi()
            }
        }
        notifPermBtn = Button(this).apply {
            text = "Access"
            textSize = 11.5f
            setTextColor(Color.parseColor("#38BDF8"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
        }
        notifAppsBtn = Button(this).apply {
            text = "Muted (0)"
            textSize = 11.5f
            setTextColor(Color.parseColor("#CBD5E1"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { showMutedAppsDialog() }
        }
        notifRow.addView(notifToggleBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = (6 * d).toInt() })
        notifRow.addView(notifPermBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 0.9f).apply { marginEnd = (6 * d).toInt() })
        notifRow.addView(notifAppsBtn, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        permCard.addView(notifRow, marginBottom((12 * d).toInt()))

        galleryStatusTv = bodyLabel("")
        galleryPermBtn = Button(this).apply {
            text = "Allow Gallery Sync"
            textSize = 12f
            setTextColor(Color.parseColor("#38BDF8"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                val perm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    Manifest.permission.READ_MEDIA_IMAGES
                } else {
                    Manifest.permission.READ_EXTERNAL_STORAGE
                }
                galleryPermLauncher.launch(perm)
            }
        }
        permCard.addView(galleryStatusTv, marginBottom((6 * d).toInt()))
        permCard.addView(galleryPermBtn, marginBottom((12 * d).toInt()))

        batteryStatusTv = bodyLabel("")
        batteryBtn = Button(this).apply {
            text = "Allow Unrestricted Background"
            textSize = 12f
            setTextColor(Color.parseColor("#FBBF24"))
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener { requestBatteryExemption() }
        }
        permCard.addView(batteryStatusTv, marginBottom((6 * d).toInt()))
        permCard.addView(batteryBtn, marginBottom((12 * d).toInt()))

        autoScreenshotStatusTv = bodyLabel("")
        autoScreenshotToggleBtn = Button(this).apply {
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                val next = !Prefs.isAutoScreenshotSyncEnabled(this@MainActivity)
                if (next && !PhoneGalleryHelper.hasGalleryPermission(this@MainActivity)) {
                    galleryPermLauncher.launch(PhoneGalleryHelper.requiredPermission())
                }
                Prefs.setAutoScreenshotSyncEnabled(this@MainActivity, next)
                refreshUi()
            }
        }
        permCard.addView(autoScreenshotStatusTv, marginBottom((6 * d).toInt()))
        permCard.addView(autoScreenshotToggleBtn, marginBottom((12 * d).toInt()))

        pcBatteryAlertsStatusTv = bodyLabel("")
        pcBatteryAlertsToggleBtn = Button(this).apply {
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.btn_secondary)
            setOnClickListener {
                Prefs.setPcBatteryAlertsEnabled(this@MainActivity, !Prefs.isPcBatteryAlertsEnabled(this@MainActivity))
                refreshUi()
            }
        }
        permCard.addView(pcBatteryAlertsStatusTv, marginBottom((6 * d).toInt()))
        permCard.addView(pcBatteryAlertsToggleBtn)
        col.addView(permCard, marginBottom((12 * d).toInt()))

        // 3. Companion Test Lab (6 Interactive Tools)
        val labCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding(pad, (14 * d).toInt(), pad, (14 * d).toInt())
        }
        labCard.addView(sectionTitle("Companion Test Lab"))
        labResultTv = TextView(this).apply {
            text = "Tap any diagnostic tool below to test live continuity with Nens PC."
            textSize = 12f
            setTextColor(Color.parseColor("#BAE6FD"))
            setPadding(0, (4 * d).toInt(), 0, (12 * d).toInt())
        }
        labCard.addView(labResultTv)

        val labActions = listOf(
            "1. Ping & Latency" to 1,
            "2. Push Test Clip" to 2,
            "3. Vol/Mute Roundtrip" to 3,
            "4. Media Controls" to 4,
            "5. Screen Health" to 5,
            "6. Test Notif Sync" to 6,
        )
        for (i in labActions.indices step 2) {
            val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            val (l1, c1) = labActions[i]
            val b1 = Button(this).apply {
                text = l1
                textSize = 12f
                setTextColor(Color.WHITE)
                setBackgroundResource(R.drawable.btn_secondary)
                setOnClickListener { runTestLabTool(c1) }
            }
            row.addView(b1, LinearLayout.LayoutParams(0, (44 * d).toInt(), 1f).apply { marginEnd = (8 * d).toInt() })
            if (i + 1 < labActions.size) {
                val (l2, c2) = labActions[i + 1]
                val b2 = Button(this).apply {
                    text = l2
                    textSize = 12f
                    setTextColor(Color.WHITE)
                    setBackgroundResource(R.drawable.btn_secondary)
                    setOnClickListener { runTestLabTool(c2) }
                }
                row.addView(b2, LinearLayout.LayoutParams(0, (44 * d).toInt(), 1f))
            }
            labCard.addView(row, marginBottom((8 * d).toInt()))
        }
        col.addView(labCard)
        return col
    }

    private fun sectionTitle(txt: String): TextView = TextView(this).apply {
        text = txt
        textSize = 15f
        setTextColor(Color.WHITE)
        setTypeface(null, Typeface.BOLD)
        setPadding(0, 0, 0, (4 * resources.displayMetrics.density).toInt())
    }

    private fun bodyLabel(txt: String): TextView = TextView(this).apply {
        text = txt
        textSize = 12f
        setTextColor(Color.parseColor("#94A3B8"))
    }

    private fun selectTab(idx: Int) {
        activeTab = idx
        if (idx != 2 && tpScreenOn) {
            toggleEmbeddedScreen(false)
        }
        for (i in pageContainers.indices) {
            pageContainers[i]?.visibility = if (i == idx) View.VISIBLE else View.GONE
            navTabs[i]?.apply {
                if (i == idx) {
                    setTextColor(Color.WHITE)
                    setBackgroundResource(R.drawable.pill_chip)
                } else {
                    setTextColor(Color.parseColor("#64748B"))
                    background = null
                }
            }
        }
        if (idx == 1) refreshRemoteStatus()
        if (idx == 2) loadEmbeddedMonitors()
    }

    override fun onStart() {
        super.onStart()
        val filter = IntentFilter(MyNotchReceiverService.ACTION_BROADCAST_STATE)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(stateReceiver, filter, RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("DEPRECATION")
            registerReceiver(stateReceiver, filter)
        }
        refreshUi()
        pingNow(silent = true)
        refreshRemoteStatus()
        registerMainNetworkWatcher()
        mainHandler.removeCallbacks(heartbeatRunnable)
        mainHandler.postDelayed(heartbeatRunnable, 30_000L)
    }

    private fun registerMainNetworkWatcher() {
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
        if (mainNetCallback != null) return
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = scheduleMainReconnect()
            override fun onLost(network: Network) = scheduleMainReconnect()
            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) = scheduleMainReconnect()
        }
        mainNetCallback = cb
        val req = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .build()
        runCatching { cm.registerNetworkCallback(req, cb) }
    }

    private fun unregisterMainNetworkWatcher() {
        val cb = mainNetCallback ?: return
        mainNetCallback = null
        runCatching {
            val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            cm.unregisterNetworkCallback(cb)
        }
    }

    private fun scheduleMainReconnect() {
        val gen = mainNetGen.incrementAndGet()
        val delays = longArrayOf(450L, 2_000L, 5_000L)
        fun attempt(idx: Int) {
            if (idx >= delays.size || mainNetGen.get() != gen) return
            mainHandler.postDelayed({
                if (mainNetGen.get() != gen) return@postDelayed
                val cfg = Prefs.getPairedPc(this) ?: return@postDelayed
                ioExec.execute {
                    val ok = runCatching {
                        HybridClient.sendHello(this, cfg, isPair = false)
                        HybridClient.fetchPcRemoteStatus(this, cfg)
                    }.isSuccess
                    if (ok) {
                        runOnUiThread {
                            refreshUi()
                            if (activeTab == 1) refreshRemoteStatus()
                        }
                    } else {
                        attempt(idx + 1)
                    }
                }
            }, delays[idx])
        }
        attempt(0)
    }

    override fun onPause() {
        super.onPause()
        stopEmbeddedScreenStream()
    }

    override fun onResume() {
        super.onResume()
        refreshUi()
        if (activeTab == 2 && tpScreenOn) {
            startEmbeddedScreenStream()
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && Prefs.isAutoClipSyncEnabled(this)) {
            ClipboardSyncHelper.captureAndPush(
                ctx = this,
                force = false,
                allowOverlay = false,
                allowActivityFallback = false,
            )
        }
    }

    override fun onStop() {
        mainHandler.removeCallbacks(heartbeatRunnable)
        unregisterMainNetworkWatcher()
        runCatching { unregisterReceiver(stateReceiver) }
        super.onStop()
    }

    override fun onDestroy() {
        mainHandler.removeCallbacks(tpFlushRunnable)
        stopEmbeddedScreenStream()
        tpExec.execute { tpSocket?.close() }
        tpExec.shutdown()
        ioExec.shutdownNow()
        super.onDestroy()
    }

    private fun marginBottom(px: Int) = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.MATCH_PARENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { bottomMargin = px }

    private fun ensureTrackpadSocket(): HybridClient.TrackpadSocketClient? {
        val cfg = Prefs.getPairedPc(this) ?: return null
        if (tpSocket == null) {
            tpSocket = HybridClient.TrackpadSocketClient(cfg)
        }
        return tpSocket
    }

    private fun scheduleTpFlush() {
        if (tpFlushPending) return
        tpFlushPending = true
        mainHandler.postDelayed(tpFlushRunnable, 12L)
    }

    private fun loadEmbeddedMonitors() {
        val cfg = Prefs.getPairedPc(this) ?: return
        ioExec.execute {
            val mons = runCatching { HybridClient.fetchMonitors(cfg) }.getOrNull()
            if (!mons.isNullOrEmpty()) {
                runOnUiThread {
                    tpMonitors = mons
                    tpMonIdx = mons.indexOfFirst { it.primary }.takeIf { it >= 0 } ?: 0
                    val cur = tpMonitors.getOrNull(tpMonIdx)
                    tpMonitorBtn.text = if (tpMonitors.size > 1 && cur != null) "Mon ${cur.index + 1}/${tpMonitors.size}" else "Display ${tpMonIdx + 1}"
                }
            }
        }
    }

    private fun cycleEmbeddedMonitor() {
        if (tpMonitors.size <= 1) {
            loadEmbeddedMonitors()
            return
        }
        tpMonIdx = (tpMonIdx + 1) % tpMonitors.size
        val cur = tpMonitors.getOrNull(tpMonIdx)
        tpMonitorBtn.text = if (cur != null) "Mon ${cur.index + 1}/${tpMonitors.size}" else "Display ${tpMonIdx + 1}"
        if (tpScreenOn) {
            stopEmbeddedScreenStream()
            startEmbeddedScreenStream()
        }
    }

    private fun toggleEmbeddedScreen(enable: Boolean) {
        tpScreenOn = enable
        if (enable) {
            tpScreenToggleBtn.text = "Live Screen: ON"
            tpScreenToggleBtn.setTextColor(Color.parseColor("#A7F3D0"))
            tpScreenToggleBtn.setBackgroundResource(R.drawable.btn_emerald)
            tpScreenImg.visibility = View.VISIBLE
            tpHintTv.visibility = View.GONE
            startEmbeddedScreenStream()
        } else {
            tpScreenToggleBtn.text = "Live Screen: OFF"
            tpScreenToggleBtn.setTextColor(Color.WHITE)
            tpScreenToggleBtn.setBackgroundResource(R.drawable.btn_secondary)
            tpScreenImg.visibility = View.GONE
            tpHintTv.visibility = View.VISIBLE
            stopEmbeddedScreenStream()
        }
    }

    private fun startEmbeddedScreenStream() {
        val cfg = Prefs.getPairedPc(this) ?: return
        stopEmbeddedScreenStream()
        val flag = AtomicBoolean(false)
        tpStreamStop = flag
        val gen = tpStreamGen.incrementAndGet()
        val mon = tpMonIdx
        val t = Thread({
            HybridClient.streamMjpegScreen(
                cfg = cfg,
                monitorIndex = mon,
                quality = 55,
                fps = 16,
                stopFlag = flag,
                activeSocketRef = tpStreamSocketRef,
                onFrame = { bmp: Bitmap ->
                    if (!flag.get() && tpStreamGen.get() == gen) {
                        runOnUiThread {
                            if (!flag.get() && tpStreamGen.get() == gen && tpScreenOn) {
                                tpScreenImg.setImageBitmap(bmp)
                            }
                        }
                    }
                },
                onError = { err ->
                    runOnUiThread {
                        if (tpScreenOn && !flag.get() && tpStreamGen.get() == gen) {
                            Toast.makeText(this, "Stream: $err", Toast.LENGTH_SHORT).show()
                        }
                    }
                },
            )
        }, "NensInlineStream").apply {
            isDaemon = true
            start()
        }
        tpStreamThread = t
    }

    private fun stopEmbeddedScreenStream() {
        tpStreamGen.incrementAndGet()
        tpStreamStop.set(true)
        runCatching { tpStreamSocketRef.getAndSet(null)?.close() }
        tpStreamThread?.interrupt()
        tpStreamThread = null
    }

    private fun updateAmbientGlowBackground(rgb: IntArray) {
        lastAmbientRgb = rgb
        val r = rgb.getOrElse(0) { 56 }.coerceIn(0, 255)
        val g = rgb.getOrElse(1) { 189 }.coerceIn(0, 255)
        val b = rgb.getOrElse(2) { 248 }.coerceIn(0, 255)
        if (::remoteGlowBanner.isInitialized) {
            remoteGlowBanner.background = GradientDrawable(
                GradientDrawable.Orientation.TOP_BOTTOM,
                intArrayOf(Color.argb(92, r, g, b), Color.TRANSPARENT),
            )
        }
        if (::remoteVolSlider.isInitialized) {
            remoteVolSlider.accentColor = Color.rgb(
                (r + 90).coerceAtMost(255),
                (g + 90).coerceAtMost(255),
                (b + 90).coerceAtMost(255),
            )
        }
    }

    private fun pingNow(silent: Boolean = false) {
        val cfg = Prefs.getPairedPc(this) ?: return
        ioExec.execute {
            try {
                val (route, ms) = HybridClient.measurePingMs(this, cfg)
                runOnUiThread {
                    refreshUi()
                    if (!silent) Toast.makeText(this, "${cfg.pcName} · $route (${ms}ms) ✓", Toast.LENGTH_SHORT).show()
                }
            } catch (t: Throwable) {
                Prefs.setLastRouteStatus(this, "Offline")
                runOnUiThread {
                    refreshUi()
                    if (!silent) Toast.makeText(this, "PC offline: ${t.message}", Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    private fun runTestLabTool(code: Int) {
        val cfg = Prefs.getPairedPc(this)
        if (cfg == null) {
            labResultTv.text = "Pair with a Nens PC first."
            return
        }
        labResultTv.text = "Running test #$code..."
        ioExec.execute {
            val outText = runCatching {
                when (code) {
                    1 -> {
                        val (route, ms) = HybridClient.measurePingMs(this, cfg)
                        "Ping OK: ${cfg.pcName} via $route in ${ms}ms"
                    }
                    2 -> {
                        val marker = "Nens Test Lab Clipboard ✓"
                        val r = HybridClient.sendClipboardTextToPc(this, cfg, marker)
                        "Pushed test text clipboard via $r ✓"
                    }
                    3 -> {
                        val st0 = HybridClient.fetchPcRemoteStatus(this, cfg)
                        val testVol = if (st0.volumePct > 80) st0.volumePct - 5 else st0.volumePct + 5
                        val res1 = HybridClient.sendPcRemoteAction(cfg, "volume", testVol)
                        Thread.sleep(160L)
                        val res2 = HybridClient.sendPcRemoteAction(cfg, "volume", st0.volumePct)
                        "Volume Roundtrip OK via ${res1.route}: ${st0.volumePct}% → ${res1.volumePct ?: testVol}% → restored ${res2.volumePct ?: st0.volumePct}%"
                    }
                    4 -> {
                        val st = HybridClient.fetchPcRemoteStatus(this, cfg)
                        val route = HybridClient.sendPcRemoteAction(cfg, "play_pause").route
                        "Sent play_pause via $route (track='${st.trackTitle.ifBlank { "none" }}')"
                    }
                    5 -> {
                        val h = HybridClient.checkScreenHealth(cfg)
                        val mons = HybridClient.fetchMonitors(cfg)
                        "Screen Health: ok=${h.ok} · backend=${h.backend} · ${mons.size} monitor(s), ${h.activeStreams} active stream(s)"
                    }
                    else -> {
                        HybridClient.sendPhoneNotificationToPc(
                            cfg,
                            appName = "Nens Companion",
                            title = "Test Lab Notification",
                            bodyText = "Connected from ${NetworkHelper.deviceName(this)}",
                            isCall = false,
                        )
                        "Test notification sent to ${cfg.pcName} Notch ✓"
                    }
                }
            }.getOrElse { err -> "Test #$code failed: ${err.message}" }
            runOnUiThread {
                labResultTv.text = outText
                refreshRemoteStatus()
            }
        }
    }

    private fun sendUris(uris: List<Uri>) {
        val cfg = Prefs.getPairedPc(this)
        if (cfg == null) {
            Toast.makeText(this, "Pair your PC first", Toast.LENGTH_SHORT).show()
            return
        }
        Toast.makeText(this, "Sending ${uris.size} file(s) to ${cfg.pcName}...", Toast.LENGTH_SHORT).show()
        ioExec.execute {
            try {
                var lastRoute = "Wi-Fi"
                for (u in uris) {
                    val rec = HybridClient.sendUriToPc(this, cfg, u) { _, _, _ -> }
                    lastRoute = rec.route
                }
                runOnUiThread {
                    refreshUi()
                    Toast.makeText(this, "Sent via $lastRoute ✓", Toast.LENGTH_SHORT).show()
                }
            } catch (t: Throwable) {
                runOnUiThread {
                    Toast.makeText(this, "Send error: ${t.message}", Toast.LENGTH_LONG).show()
                }
            }
        }
    }

    private fun requestBatteryExemption() {
        val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
            data = Uri.parse("package:$packageName")
        }
        runCatching { startActivity(intent) }.onFailure {
            startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
        }
    }

    private fun refreshUi() {
        val cfg = Prefs.getPairedPc(this)
        val ips = NetworkHelper.detectLocalIps()
        val usbTag = if (NetworkHelper.isUsbPlugged(this)) " · USB Plugged ⚡" else ""
        ipsDetailTv.text = "${NetworkHelper.deviceName(this)} · Wi-Fi: ${ips.lanIp.ifBlank { "—" }} · Tailscale: ${ips.tailscaleIp.ifBlank { "Off" }}$usbTag"

        if (cfg == null) {
            titleSubTv.text = "Connect to PC"
            routeBadge.text = "● Ready to Pair"
            routeBadge.setTextColor(Color.parseColor("#FBBF24"))
            pcDetailTv.text = "Tap 'Scan QR' above and point at Nens Settings → Phone Drop."
            sendBtn.isEnabled = false
            camShelfBtn.isEnabled = false
            camAiBtn.isEnabled = false
            voiceMemoBtn.isEnabled = false
            openTrackpadBtn.isEnabled = false
            pcFilesBtn.isEnabled = false
            clipPcBtn.isEnabled = false
            pingBtn.isEnabled = false
            pairBtn.text = "Scan QR"
            remoteHeaderSub.text = "Remote · Not Paired"
        } else {
            val st = Prefs.getLastRouteStatus(this)
            titleSubTv.text = "${cfg.pcName} · $st"
            routeBadge.text = "● ${cfg.pcName} · $st"
            routeBadge.setTextColor(
                when {
                    st.contains("Wi-Fi") -> Color.parseColor("#34D399")
                    st.contains("Cloudflare") -> Color.parseColor("#A78BFA")
                    st.contains("Tailscale") -> Color.parseColor("#38BDF8")
                    else -> Color.parseColor("#F87171")
                }
            )
            val cfTag = if (cfg.pcTunnelUrl.isNotBlank()) " · 443 ✓" else ""
            pcDetailTv.text = "LAN: ${cfg.pcLanIp.ifBlank { "—" }}:${cfg.pcPort} · TS: ${cfg.pcTailscaleIp.ifBlank { "—" }}$cfTag"
            sendBtn.isEnabled = true
            camShelfBtn.isEnabled = true
            camAiBtn.isEnabled = true
            voiceMemoBtn.isEnabled = true
            openTrackpadBtn.isEnabled = true
            pcFilesBtn.isEnabled = true
            clipPcBtn.isEnabled = true
            pingBtn.isEnabled = true
            pairBtn.text = "Re-Pair"
            remoteHeaderSub.text = "Now Playing · ${cfg.pcName}"
        }

        // Clipboard Accessibility + Overlay + READ_LOGS status
        val clipAccessOk = ClipboardSyncAccessibilityService.isServiceEnabled(this)
        val autoClipOn = Prefs.isAutoClipSyncEnabled(this)
        clipSyncStatusTv.text = if (clipAccessOk) {
            "Accessibility Service: Active ✓ · Background Sync: ${if (autoClipOn) "ON" else "OFF"}"
        } else {
            "Enable Accessibility once so copies auto-sync to your PC clipboard."
        }
        clipSyncToggleBtn.text = if (autoClipOn) "Auto-Sync: ON" else "Auto-Sync: OFF"
        clipAccessBtn.text = if (clipAccessOk) "Accessibility ✓" else "Enable"

        val canOverlay = Build.VERSION.SDK_INT < Build.VERSION_CODES.M || Settings.canDrawOverlays(this)
        overlayStatusTv.text = if (canOverlay) {
            "Display Over Other Apps: Granted ✓ (Background clipboard read active)"
        } else {
            "Grant 'Display over other apps' for seamless Android 10+ background clipboard capture."
        }
        overlayBtn.visibility = if (canOverlay) View.GONE else View.VISIBLE

        val hasLogs = ContextCompat.checkSelfPermission(this, "android.permission.READ_LOGS") == PackageManager.PERMISSION_GRANTED
        adbLogsStatusTv.text = if (hasLogs) {
            "Optional ADB READ_LOGS: Granted ✓"
        } else {
            "Optional ADB READ_LOGS: Not granted (Overlay + Accessibility works without ADB)"
        }

        val galOk = PhoneGalleryHelper.hasGalleryPermission(this)
        if (galOk) {
            galleryStatusTv.text = "Gallery Access: Granted ✓"
            galleryPermBtn.visibility = View.GONE
        } else {
            galleryStatusTv.text = "Allow Photos permission to browse recent phone photos from Nens Shelf."
            galleryPermBtn.visibility = View.VISIBLE
        }

        val listenerOk = PhoneNotifListenerService.isGranted(this)
        val fwdOn = Prefs.isNotifForwardEnabled(this)
        val mutedCnt = Prefs.getMutedNotifPackages(this).size
        notifStatusTv.text = if (listenerOk) {
            "Notification Access: Active ✓ · Sync: ${if (fwdOn) "ON" else "OFF"}"
        } else {
            "Tap 'Access' once to forward phone notifications & inline-reply from Nens."
        }
        notifToggleBtn.text = if (fwdOn) "Sync: ON" else "Sync: OFF"
        notifAppsBtn.text = "Muted ($mutedCnt)"

        val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager
        val ignoring = pm?.isIgnoringBatteryOptimizations(packageName) == true
        if (ignoring) {
            batteryStatusTv.text = "Background Receiver: Unrestricted ✓"
            batteryBtn.visibility = View.GONE
        } else {
            batteryStatusTv.text = "Disable battery optimization so Nens receives files while locked."
            batteryBtn.visibility = View.VISIBLE
        }

        val ssOn = Prefs.isAutoScreenshotSyncEnabled(this)
        autoScreenshotStatusTv.text = if (ssOn) {
            "Auto-Sync Screenshots to PC Shelf: ON ✓"
        } else {
            "Automatically push new phone screenshots straight to PC Shelf."
        }
        autoScreenshotToggleBtn.text = if (ssOn) "Auto-Sync Screenshots: ON" else "Auto-Sync Screenshots: OFF"

        val pcBatOn = Prefs.isPcBatteryAlertsEnabled(this)
        pcBatteryAlertsStatusTv.text = if (pcBatOn) {
            "PC Battery Alerts (<15% / 100%): ON ✓"
        } else {
            "PC Battery Alerts: OFF"
        }
        pcBatteryAlertsToggleBtn.text = if (pcBatOn) "PC Battery Alerts: ON" else "PC Battery Alerts: OFF"

        historyContainer.removeAllViews()
        val items = Prefs.getHistory(this)
        val d = resources.displayMetrics.density
        if (items.isEmpty()) {
            historyContainer.addView(
                TextView(this).apply {
                    text = "No transfers yet."
                    textSize = 12.5f
                    setTextColor(Color.parseColor("#64748B"))
                }
            )
        } else {
            val fmt = SimpleDateFormat("HH:mm", Locale.getDefault())
            for (rec in items) {
                val card = LinearLayout(this).apply {
                    orientation = LinearLayout.VERTICAL
                    setBackgroundResource(R.drawable.card_bg)
                    setPadding((14 * d).toInt(), (11 * d).toInt(), (14 * d).toInt(), (11 * d).toInt())
                    setOnClickListener {
                        if (!rec.uriString.isNullOrBlank()) {
                            runCatching {
                                val vi = Intent(Intent.ACTION_VIEW).apply {
                                    setDataAndType(Uri.parse(rec.uriString), rec.mimeType ?: "*/*")
                                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                }
                                startActivity(Intent.createChooser(vi, "Open ${rec.fileName}"))
                            }
                        }
                    }
                }
                val top = TextView(this).apply {
                    text = rec.fileName
                    textSize = 14f
                    setTextColor(Color.WHITE)
                    setTypeface(null, Typeface.BOLD)
                }
                val meta = TextView(this).apply {
                    text = "${rec.direction} · ${NetworkHelper.formatBytes(rec.bytes)} · ${rec.route} · ${fmt.format(Date(rec.timestampMs))}"
                    textSize = 11.5f
                    setTextColor(Color.parseColor("#94A3B8"))
                    setPadding(0, (4 * d).toInt(), 0, 0)
                }
                card.addView(top)
                card.addView(meta)
                historyContainer.addView(card, marginBottom((8 * d).toInt()))
            }
        }
        NensAppWidgetProvider.requestUpdate(this)
    }

    private fun pushClipboardNow() {
        val cfg = Prefs.getPairedPc(this) ?: return
        ClipboardPushActivity.pushCurrentClipboard(this, cfg) { msg ->
            runOnUiThread { Toast.makeText(this, msg, Toast.LENGTH_SHORT).show() }
        }
    }

    private fun refreshRemoteStatus() {
        val cfg = Prefs.getPairedPc(this) ?: return
        ioExec.execute {
            runCatching { HybridClient.fetchPcRemoteStatus(this, cfg) }
                .onSuccess { st ->
                    runOnUiThread {
                        titleSubTv.text = "${st.pcName} · ${st.routeLabel} (${st.latencyMs}ms)"
                        remoteHeaderSub.text = "${st.pcName} · ${st.routeLabel} · ${st.latencyMs}ms"
                        updateAmbientGlowBackground(st.ambientRgb)
                        renderMediaSessions(st.sessions)
                        val activeSel = st.sessions.firstOrNull { it.sessionId.equals(selectedMediaSessionId, ignoreCase = true) }
                        if (activeSel != null) {
                            remoteTrackTv.text = activeSel.title.ifBlank { activeSel.appLabel }
                            remoteArtistTv.text = listOf(activeSel.artist, activeSel.appLabel).filter { it.isNotBlank() }.joinToString(" · ")
                            remotePlayBtn.text = if (activeSel.isPlaying) "Pause" else "Play"
                        } else if (st.hasMedia) {
                            remoteTrackTv.text = st.trackTitle.ifBlank { "Playing Media" }
                            remoteArtistTv.text = st.trackArtist.ifBlank { st.pcName }
                            remotePlayBtn.text = if (st.isPlaying) "Pause" else "Play"
                        } else {
                            remoteTrackTv.text = "No Active Media"
                            remoteArtistTv.text = "Connected via ${st.routeLabel}"
                            remotePlayBtn.text = "Play / Pause"
                        }
                        applyVolumeUi(st.volumePct, st.muted)
                        refreshUi()
                    }
                }
        }
    }

    private fun renderMediaSessions(sessions: List<MediaSessionItem>) {
        lastSessions = sessions
        if (!::remoteSessionsRow.isInitialized) return
        remoteSessionsRow.removeAllViews()
        if (sessions.isEmpty()) {
            remoteSessionsScroll.visibility = View.GONE
            selectedMediaSessionId = ""
            return
        }
        if (selectedMediaSessionId.isNotBlank() && sessions.none { it.sessionId.equals(selectedMediaSessionId, ignoreCase = true) }) {
            selectedMediaSessionId = ""
        }
        if (selectedMediaSessionId.isBlank()) {
            selectedMediaSessionId = sessions.firstOrNull { it.isActive }?.sessionId
                ?: sessions.first().sessionId
        }
        remoteSessionsScroll.visibility = View.VISIBLE
        val d = resources.displayMetrics.density
        for (item in sessions) {
            val selected = item.sessionId.equals(selectedMediaSessionId, ignoreCase = true)
            val card = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding((12 * d).toInt(), (8 * d).toInt(), (12 * d).toInt(), (8 * d).toInt())
                background = GradientDrawable().apply {
                    setColor(Color.parseColor(if (selected) "#1E293B" else "#16161A"))
                    cornerRadius = 14 * d
                    setStroke(
                        (1.2f * d).toInt().coerceAtLeast(1),
                        Color.parseColor(if (selected) "#38BDF8" else "#27272A"),
                    )
                }
                setOnClickListener {
                    selectedMediaSessionId = item.sessionId
                    renderMediaSessions(lastSessions)
                    remoteTrackTv.text = item.title.ifBlank { item.appLabel }
                    remoteArtistTv.text = listOf(item.artist, item.appLabel).filter { it.isNotBlank() }.joinToString(" · ")
                    remotePlayBtn.text = if (item.isPlaying) "Pause" else "Play"
                }
            }
            val appLine = TextView(this).apply {
                text = (if (item.isPlaying) "▶ " else "⏸ ") + item.appLabel
                textSize = 11.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.parseColor(if (selected) "#7DD3FC" else "#E2E8F0"))
                maxLines = 1
            }
            val titleLine = TextView(this).apply {
                text = item.title.ifBlank { "Idle Session" }
                textSize = 11f
                setTextColor(Color.parseColor("#94A3B8"))
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            }
            card.addView(appLine)
            card.addView(titleLine)
            remoteSessionsRow.addView(card, LinearLayout.LayoutParams((142 * d).toInt(), ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                marginEnd = (8 * d).toInt()
            })
        }
    }

    private fun captureAndPreviewPcScreenshot() {
        val cfg = Prefs.getPairedPc(this) ?: return
        Toast.makeText(this, "Capturing ${cfg.pcName} screen...", Toast.LENGTH_SHORT).show()
        ioExec.execute {
            runCatching { HybridClient.fetchPcScreenshot(this, cfg, 0) }
                .onSuccess { (jpgBytes, route) ->
                    val bmp = BitmapFactory.decodeByteArray(jpgBytes, 0, jpgBytes.size)
                    if (bmp == null) {
                        runOnUiThread { Toast.makeText(this, "Invalid screenshot image", Toast.LENGTH_SHORT).show() }
                        return@onSuccess
                    }
                    runOnUiThread {
                        showScreenshotPreviewDialog(bmp, jpgBytes, cfg.pcName, route)
                    }
                }
                .onFailure { err ->
                    runOnUiThread { Toast.makeText(this, "Screenshot failed: ${err.message}", Toast.LENGTH_LONG).show() }
                }
        }
    }

    private fun showScreenshotPreviewDialog(bmp: Bitmap, jpgBytes: ByteArray, pcName: String, route: String) {
        val d = resources.displayMetrics.density
        val wrap = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.BLACK)
            val p = (14 * d).toInt()
            setPadding(p, p, p, p)
        }
        val imgView = ImageView(this).apply {
            setImageBitmap(bmp)
            adjustViewBounds = true
            scaleType = ImageView.ScaleType.FIT_CENTER
        }
        val sub = TextView(this).apply {
            text = "$pcName · ${bmp.width}x${bmp.height} · via $route"
            textSize = 11.5f
            setTextColor(Color.parseColor("#94A3B8"))
            setPadding(0, (8 * d).toInt(), 0, 0)
        }
        wrap.addView(imgView, LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            (260 * d).toInt(),
        ))
        wrap.addView(sub)

        AlertDialog.Builder(this, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("PC Screenshot")
            .setView(wrap)
            .setPositiveButton("Save to Gallery") { _, _ ->
                saveScreenshotToGallery(jpgBytes, pcName)
            }
            .setNeutralButton("Share") { _, _ ->
                shareScreenshot(jpgBytes)
            }
            .setNegativeButton("Close", null)
            .show()
    }

    private fun saveScreenshotToGallery(jpgBytes: ByteArray, pcName: String) {
        ioExec.execute {
            runCatching {
                val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
                val fname = "Nens_${pcName}_$stamp.jpg"
                val cv = ContentValues().apply {
                    put(MediaStore.Images.Media.DISPLAY_NAME, fname)
                    put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg")
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                        put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/Nens")
                        put(MediaStore.Images.Media.IS_PENDING, 1)
                    }
                }
                val uri = contentResolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, cv)
                    ?: error("MediaStore insert failed")
                contentResolver.openOutputStream(uri)?.use { it.write(jpgBytes) }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    cv.clear()
                    cv.put(MediaStore.Images.Media.IS_PENDING, 0)
                    contentResolver.update(uri, cv, null, null)
                }
            }.onSuccess {
                runOnUiThread { Toast.makeText(this, "Saved screenshot to Pictures/Nens ✓", Toast.LENGTH_SHORT).show() }
            }.onFailure { err ->
                runOnUiThread { Toast.makeText(this, "Save failed: ${err.message}", Toast.LENGTH_SHORT).show() }
            }
        }
    }

    private fun shareScreenshot(jpgBytes: ByteArray) {
        runCatching {
            val dir = File(cacheDir, "screenshots").apply { mkdirs() }
            val out = File(dir, "nens_pc_screenshot.jpg")
            out.writeBytes(jpgBytes)
            val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", out)
            val si = Intent(Intent.ACTION_SEND).apply {
                type = "image/jpeg"
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(si, "Share PC Screenshot"))
        }.onFailure {
            Toast.makeText(this, "Share failed: ${it.message}", Toast.LENGTH_SHORT).show()
        }
    }

    private fun applyVolumeUi(volPct: Int, muted: Boolean) {
        remoteVolSlider.progress = volPct.coerceIn(0, 100)
        remoteVolLabelTv.text = if (muted) "System Volume · Muted" else "System Volume · ${volPct}%"
        if (muted) {
            remoteMuteBtn.text = "Muted"
            remoteMuteBtn.setTextColor(Color.parseColor("#FCA5A5"))
            remoteMuteBtn.setBackgroundResource(R.drawable.btn_rose)
        } else {
            remoteMuteBtn.text = "Mute"
            remoteMuteBtn.setTextColor(Color.WHITE)
            remoteMuteBtn.setBackgroundResource(R.drawable.pill_chip)
        }
    }

    private fun sendRemote(action: String, volumePct: Int? = null) {
        val cfg = Prefs.getPairedPc(this) ?: return
        val targetSid = if (action in setOf("play", "pause", "play_pause", "next", "prev")) selectedMediaSessionId else ""
        ioExec.execute {
            runCatching { HybridClient.sendPcRemoteAction(cfg, action, volumePct, sessionId = targetSid) }
                .onSuccess { res ->
                    runOnUiThread {
                        if (res.volumePct != null && res.muted != null) {
                            applyVolumeUi(res.volumePct, res.muted)
                        }
                    }
                    when (action) {
                        "lock" -> runOnUiThread { Toast.makeText(this, "PC Locked ✓", Toast.LENGTH_SHORT).show() }
                        "sleep" -> runOnUiThread { Toast.makeText(this, "Sleep sent ✓", Toast.LENGTH_SHORT).show() }
                        "monitor_off" -> runOnUiThread { Toast.makeText(this, "Display off ✓", Toast.LENGTH_SHORT).show() }
                        else -> {
                            Thread.sleep(90L)
                            refreshRemoteStatus()
                        }
                    }
                }
                .onFailure { t ->
                    runOnUiThread { Toast.makeText(this, "Remote failed: ${t.message}", Toast.LENGTH_SHORT).show() }
                }
        }
    }

    private fun showMutedAppsDialog() {
        val pm = packageManager
        val installed = pm.getInstalledApplications(0)
            .filter { (it.flags and ApplicationInfo.FLAG_SYSTEM) == 0 && it.packageName != packageName }
            .sortedBy { pm.getApplicationLabel(it).toString().lowercase() }
        val labels = installed.map { pm.getApplicationLabel(it).toString() }.toTypedArray()
        val pkgs = installed.map { it.packageName }
        val muted = Prefs.getMutedNotifPackages(this).toMutableSet()
        val checked = BooleanArray(pkgs.size) { pkgs[it] in muted }

        AlertDialog.Builder(this)
            .setTitle("Mute Notification Forwarding For:")
            .setMultiChoiceItems(labels, checked) { _, which, isChecked ->
                if (isChecked) muted.add(pkgs[which]) else muted.remove(pkgs[which])
            }
            .setPositiveButton("Save") { _, _ ->
                Prefs.setMutedNotifPackages(this, muted)
                refreshUi()
            }
            .setNegativeButton("Cancel", null)
            .show()
    }
}
