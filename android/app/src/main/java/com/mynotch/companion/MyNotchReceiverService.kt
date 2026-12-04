package com.mynotch.companion

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.database.ContentObserver
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.provider.MediaStore
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class MyNotchReceiverService : Service() {
    companion object {
        const val ACTION_BROADCAST_STATE = "com.mynotch.companion.STATE_UPDATED"
        @Volatile
        var pcFocusDndActive: Boolean = false
        private const val CH_SERVICE = "mynotch_sync_service"
        private const val CH_TRANSFER = "mynotch_transfers"
        private const val NOTIF_SERVICE_ID = 1001

        fun start(ctx: Context) {
            val intent = Intent(ctx, MyNotchReceiverService::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                ctx.startForegroundService(intent)
            } else {
                ctx.startService(intent)
            }
        }

        fun ensureChannels(ctx: Context) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                nm.createNotificationChannel(
                    NotificationChannel(CH_SERVICE, "Nens Sync Service", NotificationManager.IMPORTANCE_MIN).apply {
                        setShowBadge(false)
                        description = "Keeps Nens ready to receive files over Wi-Fi and Tailscale"
                    }
                )
                nm.createNotificationChannel(
                    NotificationChannel(CH_TRANSFER, "File Transfers", NotificationManager.IMPORTANCE_HIGH).apply {
                        description = "Completed and active PC <-> Phone transfers"
                    }
                )
            }
        }
    }

    private val running = AtomicBoolean(false)
    private var serverSocket: ServerSocket? = null
    private val workerPool = Executors.newCachedThreadPool()
    private val scheduler: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor()
    private val mainHandler = Handler(Looper.getMainLooper())
    private var netCallback: ConnectivityManager.NetworkCallback? = null
    private var clipMgr: ClipboardManager? = null
    private var clipLogProcess: Process? = null
    private var clipLogThread: Thread? = null
    @Volatile
    private var lastPcClipInjectMs: Long = 0L
    private val bgClipListener = ClipboardManager.OnPrimaryClipChangedListener {
        if (System.currentTimeMillis() - lastPcClipInjectMs < 1_500L) return@OnPrimaryClipChangedListener
        android.util.Log.i("NensClipSync", "OnPrimaryClipChangedListener fired in receiver service")
        ClipboardSyncHelper.scheduleBackgroundSync(this, 80L, allowActivityFallback = false)
    }
    private var lastReportedPct = -1
    private var lastReportedChg: Boolean? = null
    private var lastBatteryPushMs = 0L
    private var screenshotObserver: ContentObserver? = null
    private var screenshotSyncPending: Runnable? = null
    @Volatile
    private var serviceStartSec: Long = System.currentTimeMillis() / 1000L
    private var heartbeatFuture: java.util.concurrent.ScheduledFuture<*>? = null
    private val netSyncGen = java.util.concurrent.atomic.AtomicLong(0L)
    @Volatile
    private var lastPcBatteryAlertState: Int = 0 // 0=normal, 1=low, 2=full

    private val batteryReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            val pct = when (intent?.action) {
                Intent.ACTION_BATTERY_CHANGED -> {
                    val lv = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                    val sc = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100).coerceAtLeast(1)
                    if (lv >= 0) (lv * 100) / sc else NetworkHelper.batteryPercent(this@MyNotchReceiverService) ?: -1
                }
                else -> NetworkHelper.batteryPercent(this@MyNotchReceiverService) ?: -1
            }
            if (pct < 0) return
            val chg = NetworkHelper.isCharging(this@MyNotchReceiverService)
            val now = System.currentTimeMillis()
            val chgChanged = lastReportedChg != chg
            val thresholdHit = (pct == 100 && chg && lastReportedPct != 100) || (pct <= 15 && !chg && (lastReportedPct > 15 || lastReportedPct < 0))
            val bigDelta = kotlin.math.abs(pct - lastReportedPct) >= 5 && (now - lastBatteryPushMs > 15_000L)
            if (chgChanged || thresholdHit || bigDelta) {
                lastReportedPct = pct
                lastReportedChg = chg
                lastBatteryPushMs = now
                scheduleIpSync()
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannels(this)
        val notif = buildServiceNotification("Listening for PC transfers (Wi-Fi + Tailscale)")
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_SERVICE_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_SERVICE_ID, notif)
        }
        startServerLoop()
        registerNetworkWatcher()
        registerBatteryWatcher()
        registerClipboardMonitors()
        registerScreenshotObserver()
        startPcBatteryMonitor()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (!running.get()) {
            startServerLoop()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        running.set(false)
        runCatching { serverSocket?.close() }
        runCatching { unregisterReceiver(batteryReceiver) }
        clipMgr?.let { cm -> runCatching { cm.removePrimaryClipChangedListener(bgClipListener) } }
        runCatching { clipLogProcess?.destroy() }
        clipLogThread?.interrupt()
        netCallback?.let { cb ->
            runCatching {
                val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
                cm.unregisterNetworkCallback(cb)
            }
        }
        screenshotObserver?.let { obs -> runCatching { contentResolver.unregisterContentObserver(obs) } }
        screenshotSyncPending?.let { mainHandler.removeCallbacks(it) }
        scheduler.shutdownNow()
        workerPool.shutdownNow()
        super.onDestroy()
    }

    private fun registerScreenshotObserver() {
        val obs = object : ContentObserver(mainHandler) {
            override fun onChange(selfChange: Boolean, uri: Uri?) {
                if (!Prefs.isAutoScreenshotSyncEnabled(this@MyNotchReceiverService)) return
                if (!PhoneGalleryHelper.hasGalleryPermission(this@MyNotchReceiverService)) return
                if (Prefs.getPairedPc(this@MyNotchReceiverService) == null) return
                screenshotSyncPending?.let { mainHandler.removeCallbacks(it) }
                val task = Runnable {
                    workerPool.execute { checkAndPushLatestScreenshot() }
                }
                screenshotSyncPending = task
                mainHandler.postDelayed(task, 850L)
            }
        }
        screenshotObserver = obs
        runCatching {
            contentResolver.registerContentObserver(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                true,
                obs,
            )
        }
    }

    private fun checkAndPushLatestScreenshot() {
        if (!Prefs.isAutoScreenshotSyncEnabled(this)) return
        if (!PhoneGalleryHelper.hasGalleryPermission(this)) return
        val cfg = Prefs.getPairedPc(this) ?: return
        val cols = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            arrayOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.RELATIVE_PATH,
                MediaStore.Images.Media.DATE_ADDED,
                MediaStore.Images.Media.IS_PENDING,
            )
        } else {
            arrayOf(
                MediaStore.Images.Media._ID,
                MediaStore.Images.Media.DISPLAY_NAME,
                MediaStore.Images.Media.DATE_ADDED,
            )
        }
        val minSec = (serviceStartSec - 2L).coerceAtLeast(0L)
        runCatching {
            contentResolver.query(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                cols,
                "${MediaStore.Images.Media.DATE_ADDED} >= ?",
                arrayOf(minSec.toString()),
                "${MediaStore.Images.Media.DATE_ADDED} DESC",
            )?.use { c ->
                val idCol = c.getColumnIndexOrThrow(MediaStore.Images.Media._ID)
                val nameCol = c.getColumnIndex(MediaStore.Images.Media.DISPLAY_NAME)
                val relCol = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    c.getColumnIndex(MediaStore.Images.Media.RELATIVE_PATH)
                } else -1
                val pendCol = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    c.getColumnIndex(MediaStore.Images.Media.IS_PENDING)
                } else -1

                while (c.moveToNext()) {
                    if (pendCol >= 0 && c.getInt(pendCol) != 0) continue
                    val id = c.getLong(idCol)
                    val name = if (nameCol >= 0) c.getString(nameCol).orEmpty() else ""
                    val rel = if (relCol >= 0) c.getString(relCol).orEmpty() else ""
                    val inScreenshots = rel.contains("Screenshot", ignoreCase = true) ||
                        name.startsWith("Screenshot", ignoreCase = true)
                    if (!inScreenshots) continue
                    val prevId = Prefs.getLastSyncedScreenshotId(this)
                    if (id <= prevId) return
                    Prefs.setLastSyncedScreenshotId(this, id)
                    val itemUri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id)
                    HybridClient.sendUriToPc(
                        this,
                        cfg,
                        itemUri,
                        continuityTarget = "photo_shelf",
                    ) { _, _, _ -> }
                    android.util.Log.i("NensClipSync", "Auto-synced screenshot id=$id ($name) to ${cfg.pcName} Shelf")
                    return
                }
            }
        }.onFailure {
            android.util.Log.w("NensClipSync", "Auto screenshot sync failed: ${it.message}")
        }
    }

    private fun startPcBatteryMonitor() {
        heartbeatFuture?.cancel(false)
        heartbeatFuture = scheduler.scheduleAtFixedRate({
            runCatching {
                val cfg = Prefs.getPairedPc(this) ?: return@scheduleAtFixedRate
                val st = HybridClient.fetchPcRemoteStatus(this, cfg)
                sendBroadcast(Intent(ACTION_BROADCAST_STATE).setPackage(packageName))
                if (!Prefs.isPcBatteryAlertsEnabled(this) || !st.hasBattery) return@scheduleAtFixedRate
                val openPi = PendingIntent.getActivity(
                    this,
                    502,
                    Intent(this, MainActivity::class.java),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                )
                if (!st.batteryCharging && st.batteryPct in 1..14 && lastPcBatteryAlertState != 1) {
                    lastPcBatteryAlertState = 1
                    postContinuityNotif(
                        2005,
                        "${st.pcName} Battery Low (${st.batteryPct}%)",
                        "Plug in your PC charger soon",
                        openPi,
                        false,
                    )
                } else if (st.batteryCharging && st.batteryPct >= 100 && lastPcBatteryAlertState != 2) {
                    lastPcBatteryAlertState = 2
                    postContinuityNotif(
                        2005,
                        "${st.pcName} Fully Charged (100%)",
                        "PC battery reached 100% — you can unplug the charger",
                        openPi,
                        false,
                    )
                } else if (st.batteryPct in 20..95) {
                    lastPcBatteryAlertState = 0
                }
            }
        }, 12, 30, TimeUnit.SECONDS)
    }

    private fun buildServiceNotification(sub: String): Notification {
        val pi = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val clipPi = PendingIntent.getActivity(
            this,
            101,
            Intent(this, ClipboardPushActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(this, CH_SERVICE)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle("Nens Companion Ready")
            .setContentText(sub)
            .setContentIntent(pi)
            .addAction(android.R.drawable.ic_menu_share, "Clipboard -> PC", clipPi)
            .setOngoing(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .build()
    }

    private fun registerClipboardMonitors() {
        clipMgr = (getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager)?.also {
            runCatching { it.addPrimaryClipChangedListener(bgClipListener) }
        }
        startLogcatClipboardMonitor()
    }

    private fun startLogcatClipboardMonitor() {
        if (ContextCompat.checkSelfPermission(this, "android.permission.READ_LOGS") != PackageManager.PERMISSION_GRANTED) {
            return
        }
        if (clipLogThread?.isAlive == true) return
        android.util.Log.i("NensClipSync", "Starting READ_LOGS clipboard monitor thread")
        clipLogThread = Thread({
            while (running.get() && !Thread.currentThread().isInterrupted) {
                runCatching {
                    val proc = Runtime.getRuntime().exec(arrayOf("logcat", "-v", "brief", "-T", "1"))
                    clipLogProcess = proc
                    proc.inputStream.bufferedReader().use { reader ->
                        while (running.get() && !Thread.currentThread().isInterrupted) {
                            val line = reader.readLine() ?: break
                            val isClipEvent = line.contains("ClipboardService") ||
                                line.contains("SemClipboard") ||
                                line.contains("ClipboardEx") ||
                                line.contains("setPrimaryClip") ||
                                line.contains("PrimaryClip")
                            if (isClipEvent &&
                                !line.contains("NensClipSync") &&
                                !line.contains("com.mynotch.companion")
                            ) {
                                val now = System.currentTimeMillis()
                                if (now - lastPcClipInjectMs >= 1_500L) {
                                    android.util.Log.i("NensClipSync", "READ_LOGS detected system clip event: ${line.take(96)}")
                                    ClipboardSyncHelper.scheduleBackgroundSync(
                                        this@MyNotchReceiverService,
                                        90L,
                                        allowActivityFallback = false,
                                    )
                                }
                            }
                        }
                    }
                }.onFailure {
                    android.util.Log.w("NensClipSync", "READ_LOGS monitor error: ${it.message}")
                }
                if (running.get()) {
                    runCatching { Thread.sleep(2_000L) }
                }
            }
        }, "NensClipLogWatcher").apply {
            isDaemon = true
            start()
        }
    }

    private fun registerBatteryWatcher() {
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_BATTERY_CHANGED)
            addAction(Intent.ACTION_POWER_CONNECTED)
            addAction(Intent.ACTION_POWER_DISCONNECTED)
        }
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                registerReceiver(batteryReceiver, filter, RECEIVER_NOT_EXPORTED)
            } else {
                @Suppress("DEPRECATION")
                registerReceiver(batteryReceiver, filter)
            }
        }
    }

    private fun registerNetworkWatcher() {
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = scheduleIpSync()
            override fun onLost(network: Network) = scheduleIpSync()
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) = scheduleIpSync()
            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) = scheduleIpSync()
        }
        netCallback = cb
        val req = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .build()
        runCatching { cm.registerNetworkCallback(req, cb) }
    }

    private fun scheduleIpSync() {
        val gen = netSyncGen.incrementAndGet()
        val delaysMs = longArrayOf(500L, 2_200L, 5_500L)
        fun attempt(idx: Int) {
            if (idx >= delaysMs.size || netSyncGen.get() != gen) return
            scheduler.schedule({
                if (netSyncGen.get() != gen) return@schedule
                val cfg = Prefs.getPairedPc(this) ?: return@schedule
                val ok = runCatching {
                    HybridClient.sendHello(this, cfg, isPair = false)
                    HybridClient.fetchPcRemoteStatus(this, cfg)
                    sendBroadcast(Intent(ACTION_BROADCAST_STATE).setPackage(packageName))
                }.isSuccess
                if (!ok) {
                    attempt(idx + 1)
                }
            }, delaysMs[idx], TimeUnit.MILLISECONDS)
        }
        attempt(0)
    }

    private fun startServerLoop() {
        if (!running.compareAndSet(false, true)) return
        val listenPort = Prefs.getPairedPc(this)?.localListenPort ?: 47821
        workerPool.execute {
            try {
                val ss = ServerSocket()
                ss.reuseAddress = true
                ss.bind(InetSocketAddress("0.0.0.0", listenPort))
                serverSocket = ss
                while (running.get()) {
                    val sock = try {
                        ss.accept()
                    } catch (_: Throwable) {
                        if (!running.get()) break else continue
                    }
                    workerPool.execute { handleSocket(sock) }
                }
            } catch (_: Throwable) {
                running.set(false)
            }
        }
    }

    private fun handleSocket(sock: Socket) {
        sock.use { s ->
            s.soTimeout = 45_000
            val inp = BufferedInputStream(s.getInputStream(), 65_536)
            val hdrBytes = readHeaders(inp) ?: return
            val hdrText = hdrBytes.toString(Charsets.UTF_8)
            val lines = hdrText.lines()
            val reqLine = lines.firstOrNull().orEmpty().split(" ")
            val method = reqLine.getOrNull(0).orEmpty()
            val target = reqLine.getOrNull(1).orEmpty()
            val pathOnly = target.substringBefore('?')
            val query = target.substringAfter('?', "")

            var authBearer = ""
            var contentLen = -1L
            var contentType = ""
            var hdrFileName = ""
            var hdrClipType = ""
            var expect100 = false
            for (line in lines.drop(1)) {
                val idx = line.indexOf(':')
                if (idx <= 0) continue
                val k = line.substring(0, idx).trim().lowercase()
                val v = line.substring(idx + 1).trim()
                when (k) {
                    "authorization" -> if (v.startsWith("Bearer ", ignoreCase = true)) {
                        authBearer = v.substring(7).trim()
                    }
                    "x-notch-token" -> if (authBearer.isEmpty()) {
                        authBearer = v.trim()
                    }
                    "content-length" -> contentLen = v.toLongOrNull() ?: -1L
                    "content-type" -> contentType = v.lowercase()
                    "x-file-name" -> hdrFileName = urlDecode(v)
                    "x-clipboard-type" -> hdrClipType = v.lowercase()
                    "expect" -> if (v.equals("100-continue", ignoreCase = true)) expect100 = true
                }
            }

            val cfg = Prefs.getPairedPc(this)
            val os = s.getOutputStream()
            if (cfg == null || !constantTimeEquals(authBearer, cfg.token)) {
                writeJson(os, 401, """{"ok":false,"error":"unauthorized"}""")
                return
            }

            val ips = NetworkHelper.detectLocalIps()
            val peerHost = s.inetAddress?.hostAddress.orEmpty()
            val routeLabel = if (peerHost.startsWith("100.")) "Tailscale" else "Local Wi-Fi"

            if (method == "GET" && pathOnly == "/ping") {
                val resp = JSONObject()
                    .put("ok", true)
                    .put("phone_name", NetworkHelper.deviceName())
                    .put("lan_ip", ips.lanIp)
                    .put("tailscale_ip", ips.tailscaleIp)
                    .put("port", cfg.localListenPort)
                    .put("charging", NetworkHelper.isCharging(this))
                    .put("plugged_usb", NetworkHelper.isUsbPlugged(this))
                NetworkHelper.batteryPercent(this)?.let { resp.put("battery_pct", it) }
                Prefs.setLastRouteStatus(this, "Connected · $routeLabel")
                sendBroadcast(Intent(ACTION_BROADCAST_STATE).setPackage(packageName))
                writeJson(os, 200, resp.toString())
                return
            }

            if (method == "POST" && pathOnly == "/pc-network-update") {
                val body = readBodyCapped(inp, contentLen, 16 * 1024)
                if (body == null) {
                    writeJson(os, 400, """{"ok":false,"error":"invalid network update body"}""")
                    return
                }
                val o = runCatching { JSONObject(body.toString(Charsets.UTF_8)) }.getOrNull()
                Prefs.updatePcNetworkMetadata(
                    this,
                    pcName = o?.optString("pc_name", ""),
                    lanIp = o?.optString("lan_ip", ""),
                    tailscaleIp = o?.optString("tailscale_ip", ""),
                    tunnelUrl = o?.optString("tunnel_url", ""),
                    port = o?.optInt("port", 0),
                )
                Prefs.setLastRouteStatus(this, "Connected · Updated ($routeLabel)")
                sendBroadcast(Intent(ACTION_BROADCAST_STATE).setPackage(packageName))
                writeJson(os, 200, """{"ok":true}""")
                return
            }

            if (method == "GET" && pathOnly == "/recent-photos") {
                val lim = query.split('&')
                    .firstOrNull { it.startsWith("limit=") }
                    ?.removePrefix("limit=")
                    ?.toIntOrNull() ?: 12
                val resp = PhoneGalleryHelper.listRecentPhotosJson(this, lim)
                writeJson(os, 200, resp.toString())
                return
            }

            if (method == "GET" && pathOnly == "/photo-thumb") {
                val id = query.split('&')
                    .firstOrNull { it.startsWith("id=") }
                    ?.removePrefix("id=")
                    ?.toLongOrNull() ?: -1L
                val size = query.split('&')
                    .firstOrNull { it.startsWith("size=") }
                    ?.removePrefix("size=")
                    ?.toIntOrNull() ?: 240
                val bytes = if (id >= 0L) PhoneGalleryHelper.loadThumbJpeg(this, id, size) else null
                if (bytes == null) {
                    writeJson(os, 404, """{"ok":false,"error":"thumbnail unavailable"}""")
                } else {
                    writeBytes(os, 200, "image/jpeg", bytes)
                }
                return
            }

            if (method == "GET" && pathOnly == "/photo-full") {
                val id = query.split('&')
                    .firstOrNull { it.startsWith("id=") }
                    ?.removePrefix("id=")
                    ?.toLongOrNull() ?: -1L
                val photo = if (id >= 0L) PhoneGalleryHelper.loadFullPhoto(this, id) else null
                if (photo == null) {
                    writeJson(os, 404, """{"ok":false,"error":"photo unavailable"}""")
                } else {
                    val (name, mime, bytes) = photo
                    val encName = java.net.URLEncoder.encode(name, "UTF-8").replace("+", "%20")
                    writeBytes(os, 200, mime, bytes, "X-File-Name: $encName\r\n")
                }
                return
            }

            if (method == "POST" && pathOnly == "/reply-notification") {
                val body = readBodyCapped(inp, contentLen, 64 * 1024)
                if (body == null) {
                    writeJson(os, 400, """{"ok":false,"error":"invalid reply body"}""")
                    return
                }
                val obj = runCatching { JSONObject(body.toString(Charsets.UTF_8)) }.getOrNull()
                val rKey = obj?.optString("reply_key", "").orEmpty()
                val rText = obj?.optString("text", "").orEmpty()
                val ok = PhoneNotifListenerService.sendDirectReply(this, rKey, rText)
                if (ok) {
                    writeJson(os, 200, """{"ok":true}""")
                } else {
                    writeJson(os, 400, """{"ok":false,"error":"notification reply action expired"}""")
                }
                return
            }

            if (method == "POST" && pathOnly == "/clipboard") {
                val typeQ = query.split('&').firstOrNull { it.startsWith("type=") }?.removePrefix("type=")?.lowercase().orEmpty()
                val body = readBodyCapped(inp, contentLen, 16 * 1024 * 1024)
                if (body == null) {
                    writeJson(os, 400, """{"ok":false,"error":"clipboard body invalid"}""")
                    return
                }
                val hasPngMagic = body.size >= 8 &&
                    body[0] == 0x89.toByte() && body[1] == 0x50.toByte() &&
                    body[2] == 0x4E.toByte() && body[3] == 0x47.toByte()
                val hasJpegMagic = body.size >= 3 &&
                    body[0] == 0xFF.toByte() && body[1] == 0xD8.toByte() && body[2] == 0xFF.toByte()
                val hasWebpMagic = body.size >= 12 &&
                    String(body, 0, 4, Charsets.US_ASCII) == "RIFF" &&
                    String(body, 8, 4, Charsets.US_ASCII) == "WEBP"
                val hasGifMagic = body.size >= 6 &&
                    (String(body, 0, 6, Charsets.US_ASCII) == "GIF87a" || String(body, 0, 6, Charsets.US_ASCII) == "GIF89a")
                val isImg = typeQ == "image" ||
                    hdrClipType == "image" ||
                    contentType.startsWith("image/") ||
                    hasPngMagic || hasJpegMagic || hasWebpMagic || hasGifMagic

                if (isImg) {
                    val (mime, ext) = when {
                        hasJpegMagic -> "image/jpeg" to "jpg"
                        hasWebpMagic -> "image/webp" to "webp"
                        hasGifMagic -> "image/gif" to "gif"
                        else -> "image/png" to "png"
                    }
                    val rawName = query.split('&').firstOrNull { it.startsWith("name=") }
                        ?.removePrefix("name=")?.let(::urlDecode).orEmpty()
                        .ifBlank { "pc_clipboard_${System.currentTimeMillis() / 1000}.$ext" }
                    val imgName = if (rawName.contains('.')) rawName else "$rawName.$ext"

                    val saved = MediaStoreSaver.saveStreamToDownloadsMyNotch(
                        this,
                        imgName,
                        body.size.toLong(),
                    ) { out ->
                        out.write(body)
                        body.size.toLong()
                    }

                    // Expose clean FileProvider image URI with explicit image MIME (never coerceToText plain text!)
                    val clipDir = File(cacheDir, "clipboard_images").apply { mkdirs() }
                    clipDir.listFiles()?.sortedByDescending { it.lastModified() }?.drop(5)?.forEach { runCatching { it.delete() } }
                    val cacheFile = File(clipDir, "pc_clip_${System.currentTimeMillis()}.$ext")
                    cacheFile.writeBytes(body)
                    val fpUri = runCatching {
                        FileProvider.getUriForFile(this, "${packageName}.fileprovider", cacheFile)
                    }.getOrNull() ?: saved.uri

                    val imgHash = ClipboardSyncHelper.sha256Bytes(body)
                    Prefs.recordPcClipReceived(this, imgHash, isImage = true)
                    Prefs.setLastSyncedClipHash(this, imgHash)
                    lastPcClipInjectMs = System.currentTimeMillis()

                    mainHandler.post {
                        runCatching {
                            val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            val desc = ClipDescription("PC Clipboard Image", arrayOf(mime))
                            val cd = ClipData(desc, ClipData.Item(fpUri))
                            cm.setPrimaryClip(cd)
                        }
                    }
                    val nid = (System.currentTimeMillis() and 0x7FFF_FFFF).toInt().coerceAtLeast(4000)
                    postCompletedNotif(nid, saved, routeLabel)
                    writeJson(os, 200, """{"ok":true,"kind":"image"}""")
                } else {
                    val rawStr = body.toString(Charsets.UTF_8)
                    val textVal = runCatching { JSONObject(rawStr).optString("text", rawStr) }.getOrDefault(rawStr)
                    if (textVal.isBlank() || ClipboardSyncAccessibilityService.looksLikeBinaryGarbage(textVal)) {
                        writeJson(os, 400, """{"ok":false,"error":"binary data rejected as text"}""")
                        return
                    }
                    val txtHash = ClipboardSyncHelper.sha256Hex(textVal)
                    Prefs.recordPcClipReceived(this, txtHash, isImage = false)
                    Prefs.setLastSyncedClipHash(this, txtHash)
                    lastPcClipInjectMs = System.currentTimeMillis()
                    mainHandler.post {
                        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                        cm.setPrimaryClip(ClipData.newPlainText("MyNotch PC Clipboard", textVal))
                    }
                    postContinuityNotif(
                        4102,
                        "Clipboard Synced from ${cfg.pcName}",
                        textVal.take(120),
                        null,
                        false,
                    )
                    writeJson(os, 200, """{"ok":true,"kind":"text"}""")
                }
                return
            }

            if (method == "POST" && pathOnly == "/open-url") {
                val body = readBodyCapped(inp, contentLen, 64 * 1024)
                if (body == null) {
                    writeJson(os, 400, """{"ok":false,"error":"invalid url body"}""")
                    return
                }
                val url = runCatching { JSONObject(body.toString(Charsets.UTF_8)).optString("url", "") }.getOrDefault("").trim()
                val low = url.lowercase()
                if (!(low.startsWith("http://") || low.startsWith("https://"))) {
                    writeJson(os, 400, """{"ok":false,"error":"invalid url"}""")
                    return
                }
                val viewIntent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                val pi = PendingIntent.getActivity(this, 4105, viewIntent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
                postContinuityNotif(4105, "Link from ${cfg.pcName}", url, pi, false)
                mainHandler.post { runCatching { startActivity(viewIntent) } }
                writeJson(os, 200, """{"ok":true}""")
                return
            }

            if (method == "POST" && pathOnly == "/continuity-camera") {
                val body = readBodyCapped(inp, contentLen, 16 * 1024) ?: ByteArray(0)
                val target = runCatching { JSONObject(body.toString(Charsets.UTF_8)).optString("target", "shelf") }.getOrDefault("shelf")
                val camIntent = Intent(this, ContinuityCameraActivity::class.java).apply {
                    putExtra("target_ai", target == "ai")
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                val pi = PendingIntent.getActivity(this, 4108, camIntent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
                postContinuityNotif(4108, "Continuity Camera (${cfg.pcName})", "Tap to snap a photo for PC ${if (target == "ai") "Ask AI" else "Shelf"}", pi, false)
                mainHandler.post { runCatching { startActivity(camIntent) } }
                writeJson(os, 200, """{"ok":true}""")
                return
            }

            if (method == "POST" && pathOnly == "/dnd") {
                val body = readBodyCapped(inp, contentLen, 16 * 1024) ?: ByteArray(0)
                val active = runCatching { JSONObject(body.toString(Charsets.UTF_8)).optBoolean("active", false) }.getOrDefault(false)
                pcFocusDndActive = active
                writeJson(os, 200, """{"ok":true,"focus_dnd":$active}""")
                return
            }

            if (method == "POST" && pathOnly == "/ring") {
                val ringIntent = Intent(this, FindPhoneRingActivity::class.java).apply {
                    putExtra("pc_name", cfg.pcName)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                }
                val pi = PendingIntent.getActivity(this, 4199, ringIntent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
                postContinuityNotif(4199, "Finding Your Phone", "Ringing from ${cfg.pcName} — tap to Stop", pi, true)
                mainHandler.post { runCatching { startActivity(ringIntent) } }
                writeJson(os, 200, """{"ok":true}""")
                return
            }

            if (method == "POST" && pathOnly == "/upload") {
                if (expect100) {
                    os.write("HTTP/1.1 100 Continue\r\n\r\n".toByteArray(Charsets.US_ASCII))
                    os.flush()
                }
                val qName = query.split('&')
                    .firstOrNull { it.startsWith("name=") }
                    ?.removePrefix("name=")
                    ?.let(::urlDecode)
                    .orEmpty()
                val rawName = qName.ifBlank { hdrFileName.ifBlank { "pc_file.bin" } }

                val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager
                val wl = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "MyNotch:Receive")?.apply {
                    acquire(10 * 60 * 1000L)
                }
                val notifId = (System.currentTimeMillis() and 0x7FFF_FFFF).toInt().coerceAtLeast(2000)
                try {
                    val saved = MediaStoreSaver.saveStreamToDownloadsMyNotch(
                        this,
                        rawName,
                        contentLen,
                    ) { out ->
                        MediaStoreSaver.copyFixedOrChunked(inp, out, contentLen) { done ->
                            if (contentLen > 512_000L) {
                                val pct = ((done * 100L) / contentLen).toInt().coerceIn(0, 100)
                                postProgressNotif(notifId, rawName, pct, routeLabel)
                            }
                        }
                    }
                    val rec = TransferRecord(
                        direction = "PC -> Phone",
                        fileName = saved.fileName,
                        bytes = saved.bytesWritten,
                        route = routeLabel,
                        timestampMs = System.currentTimeMillis(),
                        uriString = saved.uri.toString(),
                        mimeType = saved.mimeType,
                    )
                    Prefs.appendHistory(this, rec)
                    Prefs.setLastRouteStatus(this, "Connected · $routeLabel")
                    postCompletedNotif(notifId, saved, routeLabel)
                    sendBroadcast(Intent(ACTION_BROADCAST_STATE).setPackage(packageName))

                    val okJson = JSONObject()
                        .put("ok", true)
                        .put("saved_as", saved.fileName)
                        .put("bytes", saved.bytesWritten)
                        .toString()
                    writeJson(os, 200, okJson)
                } catch (t: Throwable) {
                    writeJson(os, 500, JSONObject().put("ok", false).put("error", t.message ?: "error").toString())
                } finally {
                    runCatching { if (wl?.isHeld == true) wl.release() }
                }
                return
            }

            writeJson(os, 404, """{"ok":false,"error":"not found"}""")
        }
    }

    private fun postProgressNotif(id: Int, name: String, pct: Int, route: String) {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val n = NotificationCompat.Builder(this, CH_TRANSFER)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle("Receiving from PC ($route)")
            .setContentText("$name · $pct%")
            .setProgress(100, pct, false)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .build()
        nm.notify(id, n)
    }

    private fun postCompletedNotif(id: Int, saved: SavedMediaResult, route: String) {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val viewIntent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(saved.uri, saved.mimeType)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        val openPi = PendingIntent.getActivity(
            this,
            id,
            Intent.createChooser(viewIntent, "Open ${saved.fileName}"),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val n = NotificationCompat.Builder(this, CH_TRANSFER)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle("Received from PC: ${saved.fileName}")
            .setContentText("${NetworkHelper.formatBytes(saved.bytesWritten)} · Saved to Downloads/MyNotch ($route)")
            .setContentIntent(openPi)
            .addAction(android.R.drawable.ic_menu_view, "Open", openPi)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        nm.notify(id, n)
    }

    private fun postContinuityNotif(
        id: Int,
        title: String,
        sub: String,
        pi: PendingIntent?,
        fullScreenAlarm: Boolean,
    ) {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val b = NotificationCompat.Builder(this, CH_TRANSFER)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(sub)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
        if (pi != null) {
            b.setContentIntent(pi)
            if (fullScreenAlarm) {
                b.setCategory(NotificationCompat.CATEGORY_ALARM)
                b.setFullScreenIntent(pi, true)
            }
        }
        nm.notify(id, b.build())
    }

    private fun readBodyCapped(inp: InputStream, contentLen: Long, maxBytes: Int): ByteArray? {
        if (contentLen < 0 || contentLen > maxBytes) return null
        val out = ByteArrayOutputStream(contentLen.toInt())
        val buf = ByteArray(16_384)
        var rem = contentLen
        while (rem > 0) {
            val n = inp.read(buf, 0, minOf(buf.size.toLong(), rem).toInt())
            if (n <= 0) return null
            out.write(buf, 0, n)
            rem -= n
        }
        return out.toByteArray()
    }

    private fun readHeaders(inp: InputStream): ByteArray? {
        val out = ByteArrayOutputStream(1024)
        var state = 0
        while (out.size() < 32_768) {
            val b = inp.read()
            if (b < 0) return null
            out.write(b)
            state = when (state) {
                0 -> if (b == '\r'.code) 1 else 0
                1 -> if (b == '\n'.code) 2 else if (b == '\r'.code) 1 else 0
                2 -> if (b == '\r'.code) 3 else 0
                3 -> if (b == '\n'.code) return out.toByteArray() else 0
                else -> 0
            }
        }
        return null
    }

    private fun writeJson(os: java.io.OutputStream, status: Int, json: String) {
        val reason = when (status) {
            200 -> "OK"
            400 -> "Bad Request"
            401 -> "Unauthorized"
            404 -> "Not Found"
            else -> "Error"
        }
        val b = json.toByteArray(Charsets.UTF_8)
        val raw = "HTTP/1.1 $status $reason\r\nContent-Type: application/json\r\nContent-Length: ${b.size}\r\nConnection: close\r\n\r\n"
        os.write(raw.toByteArray(Charsets.US_ASCII))
        os.write(b)
        os.flush()
    }

    private fun writeBytes(
        os: java.io.OutputStream,
        status: Int,
        contentType: String,
        bytes: ByteArray,
        extraHeaders: String = "",
    ) {
        val raw = "HTTP/1.1 $status OK\r\nContent-Type: $contentType\r\nContent-Length: ${bytes.size}\r\n${extraHeaders}Connection: close\r\n\r\n"
        os.write(raw.toByteArray(Charsets.US_ASCII))
        os.write(bytes)
        os.flush()
    }

    private fun urlDecode(s: String): String = runCatching { URLDecoder.decode(s, "UTF-8") }.getOrDefault(s)

    private fun constantTimeEquals(a: String, b: String): Boolean {
        if (a.isEmpty() || a.length != b.length) return false
        var diff = 0
        for (i in a.indices) diff = diff or (a[i].code xor b[i].code)
        return diff == 0
    }
}
