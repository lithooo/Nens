package com.mynotch.companion

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.provider.OpenableColumns
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URLEncoder
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import javax.net.ssl.SNIHostName
import javax.net.ssl.SSLSocket
import javax.net.ssl.SSLSocketFactory

data class HybridEndpoint(
    val host: String,
    val port: Int,
    val routeLabel: String,
    val isHttps: Boolean = false,
) {
    fun hostHeader(): String = if (isHttps && port == 443) host else "$host:$port"
}

data class MediaSessionItem(
    val sessionId: String,
    val appLabel: String,
    val title: String,
    val artist: String,
    val album: String,
    val isPlaying: Boolean,
    val isActive: Boolean,
)

data class DiscoveredPc(
    val pcName: String,
    val lanIp: String,
    val tailscaleIp: String,
    val port: Int,
    val tunnelUrl: String,
)

data class RemotePcStatus(
    val pcName: String,
    val trackTitle: String,
    val trackArtist: String,
    val isPlaying: Boolean,
    val hasMedia: Boolean,
    val volumePct: Int,
    val muted: Boolean,
    val routeLabel: String,
    val ambientRgb: IntArray = intArrayOf(56, 189, 248),
    val sessions: List<MediaSessionItem> = emptyList(),
    val tunnelUrl: String = "",
    val latencyMs: Long = 0L,
    val batteryPct: Int = 100,
    val batteryCharging: Boolean = false,
    val hasBattery: Boolean = false,
    val focusDnd: Boolean = false,
)

data class PcFileEntry(
    val name: String,
    val relPath: String,
    val size: Long,
    val modifiedSec: Long,
    val isDir: Boolean,
    val ext: String,
)

data class RemoteActionResult(
    val route: String,
    val volumePct: Int? = null,
    val muted: Boolean? = null,
)

data class MonitorInfo(
    val index: Int,
    val name: String,
    val width: Int,
    val height: Int,
    val primary: Boolean,
)

data class ScreenHealthInfo(
    val ok: Boolean,
    val backend: String,
    val monitors: Int,
    val activeStreams: Int,
)

object HybridClient {
    @Volatile
    private var cachedAppCtx: Context? = null

    private fun extractTunnelHost(tunnelUrl: String): String? {
        val raw = tunnelUrl.trim().removePrefix("https://").removePrefix("http://")
        val host = raw.substringBefore('/').substringBefore(':').trim()
        return host.takeIf { it.isNotEmpty() && it.contains('.') }
    }

    fun discoverPcOnLan(port: Int = 47821, timeoutMs: Int = 550): DiscoveredPc? {
        var sock: DatagramSocket? = null
        return try {
            sock = DatagramSocket().apply {
                broadcast = true
                soTimeout = timeoutMs.coerceIn(200, 2500)
            }
            val probe = "MYNOTCH_DISCOVER".toByteArray(Charsets.US_ASCII)
            for (bcast in NetworkHelper.lanBroadcastAddresses()) {
                runCatching { sock.send(DatagramPacket(probe, probe.size, bcast, port)) }
            }

            val rx = ByteArray(2048)
            val pkt = DatagramPacket(rx, rx.size)
            sock.receive(pkt)
            val json = String(pkt.data, pkt.offset, pkt.length, Charsets.UTF_8).trim()
            val o = JSONObject(json)
            DiscoveredPc(
                pcName = o.optString("pc_name", "PC"),
                lanIp = o.optString("lan_ip", pkt.address.hostAddress ?: ""),
                tailscaleIp = o.optString("tailscale_ip", ""),
                port = o.optInt("port", port).coerceIn(1024, 65535),
                tunnelUrl = o.optString("tunnel_url", "").trim(),
            )
        } catch (_: Throwable) {
            null
        } finally {
            runCatching { sock?.close() }
        }
    }

    private fun openTlsSocket(host: String, port: Int, timeoutMs: Int): Socket {
        val factory = SSLSocketFactory.getDefault() as SSLSocketFactory
        val rawSock = Socket()
        rawSock.connect(InetSocketAddress(host, port), timeoutMs)
        rawSock.soTimeout = 45_000
        val sslSock = factory.createSocket(rawSock, host, port, true) as SSLSocket
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            val params = sslSock.sslParameters
            params.serverNames = listOf(SNIHostName(host))
            sslSock.sslParameters = params
        }
        sslSock.startHandshake()
        return sslSock
    }

    fun connectToPc(cfg: PairedPcConfig, ctx: Context? = null): Pair<Socket, HybridEndpoint> {
        if (ctx != null) cachedAppCtx = ctx.applicationContext
        val effectiveCtx = ctx ?: cachedAppCtx
        val cellularOnly = NetworkHelper.isCellularOnly(effectiveCtx)

        val candidates = mutableListOf<Triple<HybridEndpoint, Int, Boolean>>()
        val lanIp = cfg.pcLanIp.trim()
        if (lanIp.isNotEmpty() && !cellularOnly) {
            candidates.add(Triple(HybridEndpoint(lanIp, cfg.pcPort, "Local Wi-Fi", false), 450, false))
        }
        val tunnelHost = extractTunnelHost(cfg.pcTunnelUrl)
        if (tunnelHost != null) {
            candidates.add(Triple(HybridEndpoint(tunnelHost, 443, "Cloudflare 443", true), 3500, true))
        }
        if (cfg.pcTailscaleIp.isNotBlank()) {
            candidates.add(Triple(HybridEndpoint(cfg.pcTailscaleIp.trim(), cfg.pcPort, "Tailscale", false), 7000, false))
        }

        var lastErr: Throwable? = null
        var triedLanDiscovery = false

        // 1) Try Local Wi-Fi IP first (skip immediately on cellular-only connections)
        if (lanIp.isNotEmpty() && !cellularOnly) {
            val sock = Socket()
            try {
                sock.connect(InetSocketAddress(lanIp, cfg.pcPort), 450)
                sock.soTimeout = 45_000
                return sock to HybridEndpoint(lanIp, cfg.pcPort, "Local Wi-Fi", false)
            } catch (t: Throwable) {
                lastErr = t
                runCatching { sock.close() }
            }
        }

        // 2) Auto-discover updated PC LAN IP on Wi-Fi if saved LAN failed/missing
        val localIps = NetworkHelper.detectLocalIps()
        if (!cellularOnly && localIps.lanIp.isNotBlank()) {
            triedLanDiscovery = true
            val found = discoverPcOnLan(cfg.pcPort, 550)
            if (found != null && found.lanIp.isNotBlank() && found.lanIp != lanIp) {
                if (effectiveCtx != null) {
                    Prefs.updatePcNetworkMetadata(
                        effectiveCtx,
                        pcName = found.pcName,
                        lanIp = found.lanIp,
                        tailscaleIp = found.tailscaleIp,
                        tunnelUrl = found.tunnelUrl,
                    )
                }
                val sock = Socket()
                try {
                    sock.connect(InetSocketAddress(found.lanIp, found.port), 600)
                    sock.soTimeout = 45_000
                    return sock to HybridEndpoint(found.lanIp, found.port, "Local Wi-Fi", false)
                } catch (t: Throwable) {
                    lastErr = t
                    runCatching { sock.close() }
                }
            }
        }

        // 3) Failover to Cloudflare 443 (HTTPS) and Tailscale (7000ms)
        for ((ep, timeoutMs, isTls) in candidates) {
            if (!isTls && ep.routeLabel == "Local Wi-Fi") continue
            var s: Socket? = null
            try {
                s = if (isTls) {
                    openTlsSocket(ep.host, ep.port, timeoutMs)
                } else {
                    Socket().apply {
                        connect(InetSocketAddress(ep.host, ep.port), timeoutMs)
                        soTimeout = 45_000
                    }
                }
                return s to ep
            } catch (t: Throwable) {
                lastErr = t
                runCatching { s?.close() }
            }
        }
        val hint = if (triedLanDiscovery) "Wi-Fi/Discovery, Cloudflare 443, and Tailscale" else "Wi-Fi, Cloudflare 443, and Tailscale"
        throw IllegalStateException("PC unreachable via $hint: ${lastErr?.message ?: "no route"}")
    }

    fun sendHello(ctx: Context, cfg: PairedPcConfig, isPair: Boolean): String {
        val ips = NetworkHelper.detectLocalIps()
        val payload = JSONObject()
            .put("token", cfg.token)
            .put("phone_name", NetworkHelper.deviceName(ctx))
            .put("lan_ip", ips.lanIp)
            .put("tailscale_ip", ips.tailscaleIp)
            .put("port", cfg.localListenPort)
            .put("charging", NetworkHelper.isCharging(ctx))
            .put("plugged_usb", NetworkHelper.isUsbPlugged(ctx))
        NetworkHelper.batteryPercent(ctx)?.let { payload.put("battery_pct", it) }

        val path = if (isPair) "/pair" else "/ping"
        val body = payload.toString().toByteArray(Charsets.UTF_8)
        val (sock, ep) = connectToPc(cfg, ctx)
        sock.use { s ->
            val hdr = buildString {
                append("POST $path HTTP/1.1\r\n")
                append("Host: ${ep.hostHeader()}\r\n")
                append("Authorization: Bearer ${cfg.token}\r\n")
                append("Content-Type: application/json\r\n")
                append("Content-Length: ${body.size}\r\n")
                append("Connection: close\r\n\r\n")
            }.toByteArray(Charsets.UTF_8)
            val os = BufferedOutputStream(s.getOutputStream(), 16_384)
            os.write(hdr)
            os.write(body)
            os.flush()
            val resp = s.getInputStream().bufferedReader().readText()
            val statusLine = resp.lineSequence().firstOrNull().orEmpty()
            if (!statusLine.contains(" 200 ")) {
                error("PC rejected $path: $statusLine")
            }
            val respBody = resp.substringAfter("\r\n\r\n", "")
            runCatching {
                val o = JSONObject(respBody)
                Prefs.updatePcNetworkMetadata(
                    ctx,
                    pcName = o.optString("pc_name", ""),
                    lanIp = o.optString("lan_ip", ""),
                    tailscaleIp = o.optString("tailscale_ip", ""),
                    tunnelUrl = o.optString("tunnel_url", ""),
                )
            }
            val label = "Connected · ${ep.routeLabel}"
            Prefs.setLastRouteStatus(ctx, label)
            return ep.routeLabel
        }
    }

    fun resolveUriMeta(ctx: Context, uri: Uri): Pair<String, Long> {
        var name = "shared_file"
        var size = -1L
        runCatching {
            ctx.contentResolver.query(uri, null, null, null, null)?.use { c ->
                val nameCol = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sizeCol = c.getColumnIndex(OpenableColumns.SIZE)
                if (c.moveToFirst()) {
                    if (nameCol >= 0) name = c.getString(nameCol) ?: name
                    if (sizeCol >= 0 && !c.isNull(sizeCol)) size = c.getLong(sizeCol)
                }
            }
        }
        return name to size
    }

    fun sendUriToPc(
        ctx: Context,
        cfg: PairedPcConfig,
        uri: Uri,
        continuityTarget: String? = null,
        onProgress: (Long, Long, String) -> Unit,
    ): TransferRecord {
        val (rawName, probedSize) = resolveUriMeta(ctx, uri)
        val totalBytes = if (probedSize >= 0L) probedSize else run {
            ctx.contentResolver.openAssetFileDescriptor(uri, "r")?.use { it.length } ?: -1L
        }
        val input: InputStream = ctx.contentResolver.openInputStream(uri)
            ?: error("Cannot open selected item for reading")
        return input.use { inp ->
            sendStreamToPc(ctx, cfg, rawName, totalBytes, inp, continuityTarget, onProgress)
        }
    }

    fun sendStreamToPc(
        ctx: Context,
        cfg: PairedPcConfig,
        fileName: String,
        knownSize: Long,
        input: InputStream,
        continuityTarget: String? = null,
        onProgress: (Long, Long, String) -> Unit,
    ): TransferRecord {
        val encName = URLEncoder.encode(fileName, "UTF-8").replace("+", "%20")
        val encPhone = URLEncoder.encode(NetworkHelper.deviceName(ctx), "UTF-8").replace("+", "%20")
        val bat = NetworkHelper.batteryPercent(ctx)
        val chg = NetworkHelper.isCharging(ctx)
        val targetQ = if (!continuityTarget.isNullOrBlank()) "&continuity_target=$continuityTarget" else ""

        val (sock, ep) = connectToPc(cfg, ctx)
        sock.use { s ->
            val os = BufferedOutputStream(s.getOutputStream(), 65_536)
            val useChunked = knownSize < 0L
            val hdr = buildString {
                append("POST /upload?name=$encName$targetQ HTTP/1.1\r\n")
                append("Host: ${ep.hostHeader()}\r\n")
                append("Authorization: Bearer ${cfg.token}\r\n")
                append("X-File-Name: $encName\r\n")
                append("X-Phone-Name: $encPhone\r\n")
                if (bat != null) append("X-Battery-Pct: $bat\r\n")
                append("X-Battery-Charging: $chg\r\n")
                if (!continuityTarget.isNullOrBlank()) append("X-Continuity-Target: $continuityTarget\r\n")
                append("Content-Type: application/octet-stream\r\n")
                if (useChunked) {
                    append("Transfer-Encoding: chunked\r\n")
                } else {
                    append("Content-Length: $knownSize\r\n")
                }
                append("Connection: close\r\n\r\n")
            }
            os.write(hdr.toByteArray(Charsets.UTF_8))

            val buf = ByteArray(65_536)
            var sent = 0L
            var lastUi = 0L
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                if (useChunked) {
                    os.write("${n.toString(16)}\r\n".toByteArray(Charsets.US_ASCII))
                    os.write(buf, 0, n)
                    os.write("\r\n".toByteArray(Charsets.US_ASCII))
                } else {
                    os.write(buf, 0, n)
                }
                sent += n
                val now = System.currentTimeMillis()
                if (now - lastUi >= 90L) {
                    lastUi = now
                    onProgress(sent, knownSize.coerceAtLeast(sent), ep.routeLabel)
                }
            }
            if (useChunked) {
                os.write("0\r\n\r\n".toByteArray(Charsets.US_ASCII))
            }
            os.flush()
            onProgress(sent, knownSize.coerceAtLeast(sent), ep.routeLabel)

            val resp = s.getInputStream().bufferedReader().readText()
            val statusLine = resp.lineSequence().firstOrNull().orEmpty()
            if (!statusLine.contains(" 200 ")) {
                error("PC rejected upload: $statusLine")
            }
            val rec = TransferRecord(
                direction = "Phone -> PC",
                fileName = fileName,
                bytes = sent,
                route = ep.routeLabel,
                timestampMs = System.currentTimeMillis(),
            )
            Prefs.appendHistory(ctx, rec)
            Prefs.setLastRouteStatus(ctx, "Connected · ${ep.routeLabel}")
            return rec
        }
    }

    private fun sendHttpRequest(
        cfg: PairedPcConfig,
        method: String,
        pathAndQuery: String,
        contentType: String,
        body: ByteArray,
        extraHeaders: String = "",
        ctx: Context? = null,
    ): Pair<String, String> {
        val (sock, ep) = connectToPc(cfg, ctx)
        sock.use { s ->
            val hdr = buildString {
                append("$method $pathAndQuery HTTP/1.1\r\n")
                append("Host: ${ep.hostHeader()}\r\n")
                append("Authorization: Bearer ${cfg.token}\r\n")
                append("Content-Type: $contentType\r\n")
                append("Content-Length: ${body.size}\r\n")
                if (extraHeaders.isNotEmpty()) append(extraHeaders)
                append("Connection: close\r\n\r\n")
            }.toByteArray(Charsets.UTF_8)
            val os = BufferedOutputStream(s.getOutputStream(), 16_384)
            os.write(hdr)
            if (body.isNotEmpty()) os.write(body)
            os.flush()
            val raw = s.getInputStream().bufferedReader().readText()
            val statusLine = raw.lineSequence().firstOrNull().orEmpty()
            if (!statusLine.contains(" 200 ")) {
                error("PC HTTP error on $pathAndQuery: $statusLine")
            }
            val respBody = raw.substringAfter("\r\n\r\n", "")
            return respBody to ep.routeLabel
        }
    }

    fun sendClipboardTextToPc(ctx: Context, cfg: PairedPcConfig, text: String): String {
        val body = JSONObject()
            .put("text", text)
            .put("phone_name", NetworkHelper.deviceName())
            .toString()
            .toByteArray(Charsets.UTF_8)
        val (_, route) = sendHttpRequest(cfg, "POST", "/clipboard", "application/json", body)
        Prefs.setLastRouteStatus(ctx, "Connected · $route")
        return route
    }

    fun sendClipboardImageToPc(ctx: Context, cfg: PairedPcConfig, uri: Uri): String {
        val (name, _) = resolveUriMeta(ctx, uri)
        val bytes = ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            ?: error("Cannot read clipboard image")
        if (bytes.isEmpty()) error("Empty clipboard image")
        val mime = when {
            bytes.size >= 3 && bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte() -> "image/jpeg"
            bytes.size >= 12 && String(bytes, 0, 4, Charsets.US_ASCII) == "RIFF" && String(bytes, 8, 4, Charsets.US_ASCII) == "WEBP" -> "image/webp"
            else -> "image/png"
        }
        val encName = URLEncoder.encode(name, "UTF-8").replace("+", "%20")
        val encPhone = URLEncoder.encode(NetworkHelper.deviceName(ctx), "UTF-8").replace("+", "%20")
        val (_, route) = sendHttpRequest(
            cfg,
            "POST",
            "/clipboard?type=image&name=$encName",
            mime,
            bytes,
            "X-Phone-Name: $encPhone\r\nX-Clipboard-Type: image\r\n",
        )
        Prefs.setLastRouteStatus(ctx, "Connected · $route")
        return route
    }

    fun sendOpenUrlToPc(ctx: Context, cfg: PairedPcConfig, url: String): String {
        val body = JSONObject()
            .put("url", url)
            .put("phone_name", NetworkHelper.deviceName(ctx))
            .toString()
            .toByteArray(Charsets.UTF_8)
        val (_, route) = sendHttpRequest(cfg, "POST", "/open-url", "application/json", body)
        Prefs.setLastRouteStatus(ctx, "Connected · $route")
        return route
    }

    fun sendPhoneNotificationToPc(
        cfg: PairedPcConfig,
        appName: String,
        title: String,
        bodyText: String,
        isCall: Boolean,
        canReply: Boolean = false,
        replyKey: String = "",
    ) {
        val body = JSONObject()
            .put("phone_name", NetworkHelper.deviceName())
            .put("app_name", appName)
            .put("title", title)
            .put("body", bodyText)
            .put("is_call", isCall)
            .put("can_reply", canReply)
            .put("reply_key", replyKey)
            .toString()
            .toByteArray(Charsets.UTF_8)
        sendHttpRequest(cfg, "POST", "/phone-notification", "application/json", body)
    }

    fun uploadVoiceMemo(
        ctx: Context,
        cfg: PairedPcConfig,
        file: java.io.File,
        onProgress: (Long, Long, String) -> Unit = { _, _, _ -> },
    ): TransferRecord {
        return file.inputStream().use { inp ->
            sendStreamToPc(ctx, cfg, file.name, file.length(), inp, "voice_shelf", onProgress)
        }
    }

    class TrackpadSocketClient(private val cfg: PairedPcConfig) {
        private val lock = Any()
        private var sock: Socket? = null
        private var endpoint: HybridEndpoint? = null
        private var out: BufferedOutputStream? = null
        private var inp: InputStream? = null

        private fun ensureConnected(): Pair<BufferedOutputStream, HybridEndpoint> {
            val curOut = out
            val curEp = endpoint
            val curSock = sock
            if (curOut != null && curEp != null && curSock != null && !curSock.isClosed) {
                return curOut to curEp
            }
            val (s, ep) = connectToPc(cfg)
            s.tcpNoDelay = true
            s.soTimeout = 4_000
            val bos = BufferedOutputStream(s.getOutputStream(), 8_192)
            sock = s
            endpoint = ep
            out = bos
            inp = s.getInputStream()
            return bos to ep
        }

        private fun sendInputJson(json: JSONObject): Boolean {
            synchronized(lock) {
                val body = json.toString().toByteArray(Charsets.UTF_8)
                for (attempt in 0..1) {
                    try {
                        val (bos, ep) = ensureConnected()
                        val hdr = buildString {
                            append("POST /remote/input HTTP/1.1\r\n")
                            append("Host: ${ep.hostHeader()}\r\n")
                            append("Authorization: Bearer ${cfg.token}\r\n")
                            append("Content-Type: application/json\r\n")
                            append("Content-Length: ${body.size}\r\n")
                            append("Connection: keep-alive\r\n\r\n")
                        }.toByteArray(Charsets.UTF_8)
                        bos.write(hdr)
                        bos.write(body)
                        bos.flush()
                        drainHttpResponse(inp!!)
                        return true
                    } catch (_: Throwable) {
                        closeLocked()
                        if (attempt == 1) return false
                    }
                }
                return false
            }
        }

        private fun drainHttpResponse(stream: InputStream) {
            val hdrBuf = java.io.ByteArrayOutputStream(256)
            var state = 0
            while (hdrBuf.size() < 8_192) {
                val b = stream.read()
                if (b < 0) error("EOF")
                hdrBuf.write(b)
                state = when (state) {
                    0 -> if (b == '\r'.code) 1 else 0
                    1 -> if (b == '\n'.code) 2 else if (b == '\r'.code) 1 else 0
                    2 -> if (b == '\r'.code) 3 else 0
                    3 -> if (b == '\n'.code) break else 0
                    else -> 0
                }
            }
            val hdr = hdrBuf.toString(Charsets.UTF_8)
            var cl = 0
            for (l in hdr.lines()) {
                val idx = l.indexOf(':')
                if (idx > 0 && l.substring(0, idx).trim().equals("content-length", ignoreCase = true)) {
                    cl = l.substring(idx + 1).trim().toIntOrNull() ?: 0
                }
            }
            var rem = cl
            val discard = ByteArray(256)
            while (rem > 0) {
                val n = stream.read(discard, 0, minOf(rem, discard.size))
                if (n <= 0) error("EOF body")
                rem -= n
            }
        }

        fun sendMove(dx: Int, dy: Int): Boolean =
            sendInputJson(JSONObject().put("type", "move").put("dx", dx).put("dy", dy))

        fun sendClick(button: String): Boolean =
            sendInputJson(JSONObject().put("type", "click").put("button", button))

        fun sendMouseDown(button: String = "left"): Boolean =
            sendInputJson(JSONObject().put("type", "mouse_down").put("button", button))

        fun sendMouseUp(button: String = "left"): Boolean =
            sendInputJson(JSONObject().put("type", "mouse_up").put("button", button))

        fun sendAbsTouch(kind: String, nx: Float, ny: Float, monitor: Int = 0): Boolean {
            val u = nx.coerceIn(0f, 1f).toDouble()
            val v = ny.coerceIn(0f, 1f).toDouble()
            return sendInputJson(
                JSONObject()
                    .put("type", kind)
                    .put("nx", u)
                    .put("ny", v)
                    .put("x", u)
                    .put("y", v)
                    .put("monitor", monitor)
            )
        }

        fun sendScroll(dy: Int): Boolean =
            sendInputJson(JSONObject().put("type", "scroll").put("dy", dy))

        fun sendKey(key: String): Boolean =
            sendInputJson(JSONObject().put("type", "key").put("key", key))

        fun sendCombo(combo: String): Boolean =
            sendInputJson(JSONObject().put("type", "combo").put("combo", combo))

        fun sendText(text: String): Boolean =
            sendInputJson(JSONObject().put("type", "text").put("text", text))

        private fun closeLocked() {
            runCatching { sock?.close() }
            sock = null
            out = null
            inp = null
            endpoint = null
        }

        fun close() {
            synchronized(lock) { closeLocked() }
        }
    }

    fun measurePingMs(ctx: Context, cfg: PairedPcConfig): Pair<String, Long> {
        val t0 = SystemClock.elapsedRealtime()
        val route = sendHello(ctx, cfg, isPair = false)
        val dt = (SystemClock.elapsedRealtime() - t0).coerceAtLeast(1L)
        return route to dt
    }

    fun fetchPcRemoteStatus(ctx: Context, cfg: PairedPcConfig): RemotePcStatus {
        val t0 = SystemClock.elapsedRealtime()
        val (respBody, route) = sendHttpRequest(cfg, "GET", "/remote/status", "application/json", ByteArray(0), ctx = ctx)
        val latencyMs = (SystemClock.elapsedRealtime() - t0).coerceAtLeast(1L)
        Prefs.setLastRouteStatus(ctx, "Connected · $route (${latencyMs}ms)")
        val o = JSONObject(respBody)
        val pcName = o.optString("pc_name", cfg.pcName).ifBlank { cfg.pcName }
        val tunnelUrl = o.optString("tunnel_url", "").trim()
        val lanIp = o.optString("lan_ip", "").trim()
        val tailscaleIp = o.optString("tailscale_ip", "").trim()
        val port = o.optInt("port", 0)
        Prefs.updatePcNetworkMetadata(
            ctx,
            pcName = pcName,
            lanIp = lanIp,
            tailscaleIp = tailscaleIp,
            tunnelUrl = tunnelUrl,
            port = port,
        )
        val arr = o.optJSONArray("ambient_rgb")
        val rgb = if (arr != null && arr.length() >= 3) {
            intArrayOf(
                arr.optInt(0, 56).coerceIn(0, 255),
                arr.optInt(1, 189).coerceIn(0, 255),
                arr.optInt(2, 248).coerceIn(0, 255),
            )
        } else {
            intArrayOf(56, 189, 248)
        }
        val sessionsArr = o.optJSONArray("sessions")
        val sessionsList = mutableListOf<MediaSessionItem>()
        if (sessionsArr != null) {
            for (i in 0 until sessionsArr.length()) {
                val s = sessionsArr.optJSONObject(i) ?: continue
                sessionsList.add(
                    MediaSessionItem(
                        sessionId = s.optString("session_id", ""),
                        appLabel = s.optString("app_label", "Player"),
                        title = s.optString("title", ""),
                        artist = s.optString("artist", ""),
                        album = s.optString("album", ""),
                        isPlaying = s.optBoolean("is_playing", false),
                        isActive = s.optBoolean("is_active", false),
                    )
                )
            }
        }
        val focusDnd = o.optBoolean("focus_dnd", false)
        MyNotchReceiverService.pcFocusDndActive = focusDnd
        return RemotePcStatus(
            pcName = pcName,
            trackTitle = o.optString("track_title", ""),
            trackArtist = o.optString("track_artist", ""),
            isPlaying = o.optBoolean("is_playing", false),
            hasMedia = o.optBoolean("has_media", false),
            volumePct = o.optInt("volume_pct", 50).coerceIn(0, 100),
            muted = o.optBoolean("muted", false),
            routeLabel = route,
            ambientRgb = rgb,
            sessions = sessionsList,
            tunnelUrl = tunnelUrl,
            latencyMs = latencyMs,
            batteryPct = o.optInt("battery_pct", 100).coerceIn(0, 100),
            batteryCharging = o.optBoolean("battery_charging", false),
            hasBattery = o.optBoolean("has_battery", false),
            focusDnd = focusDnd,
        )
    }

    fun listPcFiles(
        ctx: Context,
        cfg: PairedPcConfig,
        root: String,
        relPath: String = "",
    ): Pair<List<PcFileEntry>, String> {
        val encRoot = URLEncoder.encode(root, "UTF-8")
        val encPath = URLEncoder.encode(relPath, "UTF-8").replace("+", "%20")
        val (respBody, route) = sendHttpRequest(
            cfg,
            "GET",
            "/remote/files?root=$encRoot&path=$encPath",
            "application/json",
            ByteArray(0),
            ctx = ctx,
        )
        val o = JSONObject(respBody)
        if (!o.optBoolean("ok", false)) {
            error(o.optString("error", "Failed listing PC folder"))
        }
        val arr = o.optJSONArray("entries") ?: JSONArray()
        val out = ArrayList<PcFileEntry>(arr.length())
        for (i in 0 until arr.length()) {
            val e = arr.optJSONObject(i) ?: continue
            out.add(
                PcFileEntry(
                    name = e.optString("name", ""),
                    relPath = e.optString("rel_path", ""),
                    size = e.optLong("size", 0L),
                    modifiedSec = e.optLong("modified", 0L),
                    isDir = e.optBoolean("is_dir", false),
                    ext = e.optString("ext", ""),
                )
            )
        }
        return out to route
    }

    fun downloadPcFileToDownloads(
        ctx: Context,
        cfg: PairedPcConfig,
        root: String,
        entry: PcFileEntry,
        onProgress: (Long, Long) -> Unit = { _, _ -> },
    ): Pair<Uri?, String> {
        val encRoot = URLEncoder.encode(root, "UTF-8")
        val encPath = URLEncoder.encode(entry.relPath, "UTF-8").replace("+", "%20")
        val (sock, ep) = connectToPc(cfg, ctx)
        sock.use { s ->
            s.soTimeout = 60_000
            val hdr = buildString {
                append("GET /remote/file?root=$encRoot&path=$encPath HTTP/1.1\r\n")
                append("Host: ${ep.hostHeader()}\r\n")
                append("Authorization: Bearer ${cfg.token}\r\n")
                append("Connection: close\r\n\r\n")
            }.toByteArray(Charsets.UTF_8)
            val os = BufferedOutputStream(s.getOutputStream(), 8_192)
            os.write(hdr)
            os.flush()

            val inp = s.getInputStream().buffered(65_536)
            val initHdr = readHeaderBlock(inp) ?: error("No file response headers")
            val statusLine = initHdr.lineSequence().firstOrNull().orEmpty()
            if (!statusLine.contains(" 200 ")) {
                error("PC file download rejected: $statusLine")
            }
            var contentLen = entry.size
            for (line in initHdr.lines()) {
                val col = line.indexOf(':')
                if (col > 0 && line.substring(0, col).trim().equals("content-length", ignoreCase = true)) {
                    contentLen = line.substring(col + 1).trim().toLongOrNull() ?: entry.size
                }
            }

            val savedUri: Uri?
            val destStream = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val cv = android.content.ContentValues().apply {
                    put(android.provider.MediaStore.Downloads.DISPLAY_NAME, entry.name)
                    put(android.provider.MediaStore.Downloads.RELATIVE_PATH, android.os.Environment.DIRECTORY_DOWNLOADS + "/Nens")
                    put(android.provider.MediaStore.Downloads.IS_PENDING, 1)
                }
                val u = ctx.contentResolver.insert(android.provider.MediaStore.Downloads.EXTERNAL_CONTENT_URI, cv)
                    ?: error("Cannot create Download entry")
                savedUri = u
                ctx.contentResolver.openOutputStream(u) ?: error("Cannot open Download stream")
            } else {
                val dir = java.io.File(
                    android.os.Environment.getExternalStoragePublicDirectory(android.os.Environment.DIRECTORY_DOWNLOADS),
                    "Nens",
                ).apply { mkdirs() }
                val f = java.io.File(dir, entry.name)
                savedUri = Uri.fromFile(f)
                f.outputStream()
            }

            var received = 0L
            destStream.use { out ->
                val buf = ByteArray(65_536)
                var lastUi = 0L
                while (true) {
                    val n = inp.read(buf)
                    if (n <= 0) break
                    out.write(buf, 0, n)
                    received += n
                    val now = SystemClock.elapsedRealtime()
                    if (now - lastUi >= 90L) {
                        lastUi = now
                        onProgress(received, contentLen.coerceAtLeast(received))
                    }
                }
                out.flush()
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && savedUri != null) {
                val doneCv = android.content.ContentValues().apply {
                    put(android.provider.MediaStore.Downloads.IS_PENDING, 0)
                }
                ctx.contentResolver.update(savedUri, doneCv, null, null)
            }
            onProgress(received, contentLen.coerceAtLeast(received))
            val rec = TransferRecord(
                direction = "PC -> Phone",
                fileName = entry.name,
                bytes = received,
                route = ep.routeLabel,
                timestampMs = System.currentTimeMillis(),
                uriString = savedUri?.toString(),
            )
            Prefs.appendHistory(ctx, rec)
            return savedUri to ep.routeLabel
        }
    }

    fun sendPcRemoteAction(
        cfg: PairedPcConfig,
        action: String,
        volumePct: Int? = null,
        sessionId: String = "",
        seekMs: Long = 0L,
    ): RemoteActionResult {
        val o = JSONObject().put("action", action)
        if (volumePct != null) o.put("volume", volumePct.coerceIn(0, 100))
        if (sessionId.isNotBlank()) o.put("session_id", sessionId.trim())
        if (seekMs > 0L) o.put("seek_ms", seekMs)
        val (respBody, route) = sendHttpRequest(
            cfg,
            "POST",
            "/remote/action",
            "application/json",
            o.toString().toByteArray(Charsets.UTF_8),
        )
        val r = runCatching { JSONObject(respBody) }.getOrNull()
        val vPct = if (r != null && r.has("volume_pct") && !r.isNull("volume_pct")) {
            r.optInt("volume_pct", -1).takeIf { it in 0..100 }
        } else null
        val mutedVal = if (r != null && r.has("muted") && !r.isNull("muted")) {
            r.optBoolean("muted")
        } else null
        return RemoteActionResult(route = route, volumePct = vPct, muted = mutedVal)
    }

    fun fetchPcScreenshot(
        ctx: Context,
        cfg: PairedPcConfig,
        monitorIndex: Int = 0,
    ): Pair<ByteArray, String> {
        val (sock, ep) = connectToPc(cfg, ctx)
        sock.use { s ->
            s.soTimeout = 15_000
            val path = "/remote/screenshot?monitor=$monitorIndex&q=88&w=1920"
            val hdr = buildString {
                append("GET $path HTTP/1.1\r\n")
                append("Host: ${ep.hostHeader()}\r\n")
                append("Authorization: Bearer ${cfg.token}\r\n")
                append("Connection: close\r\n\r\n")
            }.toByteArray(Charsets.UTF_8)
            val os = BufferedOutputStream(s.getOutputStream(), 8_192)
            os.write(hdr)
            os.flush()

            val inp = s.getInputStream().buffered(65_536)
            val initHdr = readHeaderBlock(inp) ?: error("No screenshot response headers")
            val statusLine = initHdr.lineSequence().firstOrNull().orEmpty()
            if (!statusLine.contains(" 200 ")) {
                error("PC screenshot failed: $statusLine")
            }
            var contentLen = -1
            for (line in initHdr.lines()) {
                val col = line.indexOf(':')
                if (col > 0 && line.substring(0, col).trim().equals("content-length", ignoreCase = true)) {
                    contentLen = line.substring(col + 1).trim().toIntOrNull() ?: -1
                }
            }
            val out = ByteArrayOutputStream(if (contentLen > 0) contentLen else 131_072)
            val buf = ByteArray(16_384)
            if (contentLen > 0) {
                var rem = contentLen
                while (rem > 0) {
                    val n = inp.read(buf, 0, minOf(buf.size, rem))
                    if (n <= 0) break
                    out.write(buf, 0, n)
                    rem -= n
                }
            } else {
                while (true) {
                    val n = inp.read(buf)
                    if (n <= 0) break
                    out.write(buf, 0, n)
                }
            }
            val bytes = out.toByteArray()
            if (bytes.isEmpty()) error("Empty screenshot returned by PC")
            return bytes to ep.routeLabel
        }
    }

    fun fetchMonitors(cfg: PairedPcConfig): List<MonitorInfo> {
        val (respBody, _) = sendHttpRequest(cfg, "GET", "/remote/monitors", "application/json", ByteArray(0))
        val o = JSONObject(respBody)
        val arr: JSONArray = o.optJSONArray("monitors") ?: return emptyList()
        val out = ArrayList<MonitorInfo>(arr.length())
        for (i in 0 until arr.length()) {
            val m = arr.getJSONObject(i)
            out.add(
                MonitorInfo(
                    index = m.optInt("index", i),
                    name = m.optString("name", "Display ${i + 1}"),
                    width = m.optInt("width", 1920),
                    height = m.optInt("height", 1080),
                    primary = m.optBoolean("primary", i == 0),
                )
            )
        }
        return out
    }

    fun checkScreenHealth(cfg: PairedPcConfig): ScreenHealthInfo {
        val (respBody, _) = sendHttpRequest(cfg, "GET", "/remote/screen/health", "application/json", ByteArray(0))
        val o = JSONObject(respBody)
        return ScreenHealthInfo(
            ok = o.optBoolean("ok", false),
            backend = o.optString("backend", "Unknown"),
            monitors = o.optInt("monitors", 1),
            activeStreams = o.optInt("active_streams", 0),
        )
    }

    fun streamMjpegScreen(
        cfg: PairedPcConfig,
        monitorIndex: Int,
        quality: Int,
        fps: Int,
        stopFlag: AtomicBoolean,
        activeSocketRef: AtomicReference<Socket?>? = null,
        onFrame: (Bitmap) -> Unit,
        onError: (String) -> Unit,
    ) {
        var sock: Socket? = null
        try {
            val (s, ep) = connectToPc(cfg)
            sock = s
            activeSocketRef?.set(s)
            if (stopFlag.get()) {
                runCatching { s.close() }
                return
            }
            s.soTimeout = 10_000
            val path = "/remote/screen?monitor=$monitorIndex&quality=${quality.coerceIn(25, 90)}&fps=${fps.coerceIn(5, 30)}"
            val hdr = buildString {
                append("GET $path HTTP/1.1\r\n")
                append("Host: ${ep.hostHeader()}\r\n")
                append("Authorization: Bearer ${cfg.token}\r\n")
                append("Connection: close\r\n\r\n")
            }.toByteArray(Charsets.UTF_8)
            val os = s.getOutputStream()
            os.write(hdr)
            os.flush()

            val inp = s.getInputStream().buffered(65_536)
            // Skip HTTP status + response headers
            val initHdr = readHeaderBlock(inp) ?: error("No stream response")
            if (!initHdr.lineSequence().firstOrNull().orEmpty().contains(" 200 ")) {
                error("Stream rejected: ${initHdr.lineSequence().firstOrNull().orEmpty()}")
            }
            val jpegBuf = ByteArrayOutputStream(131_072)
            while (!stopFlag.get()) {
                val partHdr = readHeaderBlock(inp) ?: break
                var len = 0
                for (line in partHdr.lines()) {
                    val col = line.indexOf(':')
                    if (col > 0 && line.substring(0, col).trim().equals("content-length", ignoreCase = true)) {
                        len = line.substring(col + 1).trim().toIntOrNull() ?: 0
                    }
                }
                if (len <= 0 || len > 8_000_000) continue
                jpegBuf.reset()
                val tmp = ByteArray(16_384)
                var rem = len
                while (rem > 0 && !stopFlag.get()) {
                    val n = inp.read(tmp, 0, minOf(tmp.size, rem))
                    if (n <= 0) {
                        rem = -1
                        break
                    }
                    jpegBuf.write(tmp, 0, n)
                    rem -= n
                }
                if (rem != 0) break
                val raw = jpegBuf.toByteArray()
                val bmp = BitmapFactory.decodeByteArray(raw, 0, raw.size)
                if (bmp != null) {
                    onFrame(bmp)
                }
            }
        } catch (t: Throwable) {
            if (!stopFlag.get()) {
                onError(t.message ?: "Screen stream closed")
            }
        } finally {
            activeSocketRef?.compareAndSet(sock, null)
            runCatching { sock?.close() }
        }
    }

    private fun readHeaderBlock(inp: InputStream): String? {
        val buf = ByteArrayOutputStream(256)
        var state = 0
        while (buf.size() < 16_384) {
            val b = inp.read()
            if (b < 0) return null
            buf.write(b)
            state = when (state) {
                0 -> if (b == '\r'.code) 1 else 0
                1 -> if (b == '\n'.code) 2 else if (b == '\r'.code) 1 else 0
                2 -> if (b == '\r'.code) 3 else 0
                3 -> if (b == '\n'.code) return buf.toString(Charsets.UTF_8.name()) else 0
                else -> 0
            }
        }
        return null
    }
}
