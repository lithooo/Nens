package com.mynotch.companion

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Build
import android.provider.Settings
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.net.Inet4Address
import java.net.InetAddress
import java.net.NetworkInterface

data class LocalIps(
    val lanIp: String,
    val tailscaleIp: String,
)

object NetworkHelper {
    fun deviceName(ctx: Context? = null): String {
        if (ctx != null) {
            val sysName = runCatching {
                Settings.Global.getString(ctx.contentResolver, Settings.Global.DEVICE_NAME)?.trim()
                    ?.ifBlank { Settings.Global.getString(ctx.contentResolver, "device_name")?.trim() }
            }.getOrNull()
            if (!sysName.isNullOrBlank()) return sysName
        }
        val model = Build.MODEL?.trim().orEmpty()
        val mfg = Build.MANUFACTURER?.trim().orEmpty()
        return when {
            model.isNotEmpty() && mfg.isNotEmpty() && !model.startsWith(mfg, ignoreCase = true) -> "$mfg $model"
            model.isNotEmpty() -> model
            else -> "Phone"
        }
    }

    fun batteryPercent(ctx: Context): Int? {
        val bm = ctx.getSystemService(Context.BATTERY_SERVICE) as? BatteryManager ?: return null
        val pct = bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
        return if (pct in 0..100) pct else null
    }

    fun isCharging(ctx: Context): Boolean {
        val i = ctx.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return false
        val status = i.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
        val plugged = i.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0)
        return status == BatteryManager.BATTERY_STATUS_CHARGING ||
            status == BatteryManager.BATTERY_STATUS_FULL ||
            plugged != 0
    }

    fun isUsbPlugged(ctx: Context): Boolean {
        val i = ctx.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return false
        val plugged = i.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0)
        return (plugged and BatteryManager.BATTERY_PLUGGED_USB) != 0
    }

    fun extractHttpUrl(text: String): String? {
        val tokens = text.trim().split(Regex("""\s+"""))
        for (raw in tokens) {
            val cleaned = raw.trim('(', ')', '[', ']', '<', '>', '"', '\'', ',', ';')
            val low = cleaned.lowercase()
            if ((low.startsWith("http://") || low.startsWith("https://")) && cleaned.length in 10..2048) {
                return cleaned
            }
        }
        return null
    }

    fun isTailscaleIpv4(ip: Inet4Address): Boolean {
        val b = ip.address
        val b0 = b[0].toInt() and 0xFF
        val b1 = b[1].toInt() and 0xFF
        return b0 == 100 && b1 in 64..127
    }

    fun detectLocalIps(): LocalIps {
        var bestLan = ""
        var bestLanScore = Int.MIN_VALUE
        var bestTs = ""

        runCatching {
            val ifaces = NetworkInterface.getNetworkInterfaces() ?: return@runCatching
            while (ifaces.hasMoreElements()) {
                val iface = ifaces.nextElement()
                if (!iface.isUp || iface.isLoopback) continue
                val name = iface.name.lowercase()
                val addrs = iface.inetAddresses
                while (addrs.hasMoreElements()) {
                    val addr = addrs.nextElement()
                    if (addr !is Inet4Address || addr.isLoopbackAddress || addr.isLinkLocalAddress) continue
                    val host = addr.hostAddress ?: continue
                    if (isTailscaleIpv4(addr)) {
                        if (bestTs.isEmpty() || name.contains("tun") || name.contains("tailscale")) {
                            bestTs = host
                        }
                    } else if (!name.contains("tun") && !name.contains("rmnet") && !name.contains("dummy")) {
                        var score = 0
                        if (name.startsWith("wlan")) score += 60
                        if (name.startsWith("eth")) score += 45
                        if (host.startsWith("192.168.")) score += 40
                        else if (host.startsWith("10.")) score += 25
                        else if (addr.isSiteLocalAddress) score += 15
                        if (score > bestLanScore) {
                            bestLanScore = score
                            bestLan = host
                        }
                    }
                }
            }
        }
        return LocalIps(bestLan, bestTs)
    }

    fun isCellularOnly(ctx: Context?): Boolean {
        val cm = ctx?.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return false
        val net = cm.activeNetwork ?: return false
        val caps = cm.getNetworkCapabilities(net) ?: return false
        val hasLocal = caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
        return !hasLocal && caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)
    }

    fun lanBroadcastAddresses(): List<InetAddress> {
        val out = LinkedHashSet<InetAddress>()
        runCatching {
            val ifaces = NetworkInterface.getNetworkInterfaces() ?: return@runCatching
            while (ifaces.hasMoreElements()) {
                val iface = ifaces.nextElement()
                if (!iface.isUp || iface.isLoopback) continue
                val name = iface.name.lowercase()
                if (name.contains("tun") || name.contains("rmnet") || name.contains("dummy")) continue
                for (ia in iface.interfaceAddresses) {
                    if (ia.address !is Inet4Address) continue
                    ia.broadcast?.let { out.add(it) }
                }
            }
        }
        runCatching { out.add(InetAddress.getByName("255.255.255.255")) }
        return out.toList()
    }

    fun formatBytes(b: Long): String {
        return when {
            b >= 1_073_741_824L -> String.format("%.2f GB", b / 1_073_741_824.0)
            b >= 1_048_576L -> String.format("%.1f MB", b / 1_048_576.0)
            b >= 1024L -> String.format("%.1f KB", b / 1024.0)
            else -> "$b B"
        }
    }

    /** Configures crisp black edge-to-edge bars and keeps header/footer clear of system WindowInsets. */
    fun applySafeInsets(
        activity: Activity,
        rootInsetTarget: View,
        applyBottomPadding: Boolean = true,
        floatingBottomView: View? = null,
        floatingBottomBaseMargin: Int = 0,
    ) {
        val win = activity.window
        WindowCompat.setDecorFitsSystemWindows(win, false)
        @Suppress("DEPRECATION")
        win.statusBarColor = Color.BLACK
        @Suppress("DEPRECATION")
        win.navigationBarColor = Color.BLACK
        WindowInsetsControllerCompat(win, win.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }

        val baseL = rootInsetTarget.paddingLeft
        val baseT = rootInsetTarget.paddingTop
        val baseR = rootInsetTarget.paddingRight
        val baseB = rootInsetTarget.paddingBottom

        ViewCompat.setOnApplyWindowInsetsListener(rootInsetTarget) { v, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.statusBars() or
                    WindowInsetsCompat.Type.navigationBars() or
                    WindowInsetsCompat.Type.displayCutout() or
                    WindowInsetsCompat.Type.ime()
            )
            v.setPadding(
                baseL + bars.left,
                baseT + bars.top,
                baseR + bars.right,
                if (applyBottomPadding) baseB + bars.bottom else baseB,
            )
            if (floatingBottomView != null) {
                val lp = floatingBottomView.layoutParams as? ViewGroup.MarginLayoutParams
                if (lp != null) {
                    lp.bottomMargin = floatingBottomBaseMargin + bars.bottom
                    floatingBottomView.layoutParams = lp
                }
            }
            insets
        }
        ViewCompat.requestApplyInsets(rootInsetTarget)
    }

    /**
     * Reusable Mobile Keyboard Sentinel EditText + Pure #000000 OLED PC Shortcut Bar.
     * Diffs UTF-16/codepoint edits so Arabic, English, swipe IMEs, Backspace, and Enter work natively.
     */
    fun attachRemoteKeyboardAndShortcutBar(
        activity: Activity,
        parent: LinearLayout,
        toggleButton: View,
        onText: (String) -> Unit,
        onKey: (String) -> Unit,
        onCombo: (String) -> Unit,
    ): EditText {
        val d = activity.resources.displayMetrics.density
        val sentinel = "\u200B"
        var prevText = sentinel
        var internalEdit = false

        val barWrap = HorizontalScrollView(activity).apply {
            isHorizontalScrollBarEnabled = false
            setBackgroundColor(Color.BLACK)
        }
        val row = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding((2 * d).toInt(), (4 * d).toInt(), (2 * d).toInt(), (4 * d).toInt())
        }
        val shortcuts = listOf(
            "Esc" to (false to "esc"),
            "Tab" to (false to "tab"),
            "Alt+Tab" to (true to "alt+tab"),
            "Ctrl+C" to (true to "ctrl+c"),
            "Ctrl+V" to (true to "ctrl+v"),
            "Ctrl+Z" to (true to "ctrl+z"),
            "Ctrl+A" to (true to "ctrl+a"),
            "Win" to (false to "win"),
            "↑" to (false to "up"),
            "↓" to (false to "down"),
            "←" to (false to "left"),
            "→" to (false to "right"),
        )
        for ((label, action) in shortcuts) {
            val (isCombo, payload) = action
            val chip = TextView(activity).apply {
                text = label
                textSize = 11.5f
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.parseColor("#E2E8F0"))
                gravity = Gravity.CENTER
                background = GradientDrawable().apply {
                    setColor(Color.parseColor("#141418"))
                    cornerRadius = 12 * d
                }
                setPadding((11 * d).toInt(), (7 * d).toInt(), (11 * d).toInt(), (7 * d).toInt())
                setOnClickListener {
                    it.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                    if (isCombo) onCombo(payload) else onKey(payload)
                }
            }
            row.addView(
                chip,
                LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply { marginEnd = (6 * d).toInt() },
            )
        }
        barWrap.addView(row)

        val hiddenInput = EditText(activity).apply {
            setText(sentinel)
            setSelection(sentinel.length)
            setBackgroundColor(Color.TRANSPARENT)
            setTextColor(Color.TRANSPARENT)
            isCursorVisible = false
            alpha = 0.01f
            inputType = InputType.TYPE_CLASS_TEXT
            imeOptions = EditorInfo.IME_ACTION_SEND or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            setOnEditorActionListener { _, actionId, event ->
                if (actionId == EditorInfo.IME_ACTION_SEND ||
                    actionId == EditorInfo.IME_ACTION_DONE ||
                    (event != null && event.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN)
                ) {
                    onKey("enter")
                    true
                } else {
                    false
                }
            }
            setOnKeyListener { _, keyCode, event ->
                if (event.action == KeyEvent.ACTION_DOWN) {
                    when (keyCode) {
                        KeyEvent.KEYCODE_DEL -> {
                            onKey("backspace")
                            internalEdit = true
                            setText(sentinel)
                            setSelection(sentinel.length)
                            prevText = sentinel
                            internalEdit = false
                            true
                        }
                        KeyEvent.KEYCODE_ENTER -> {
                            onKey("enter")
                            true
                        }
                        else -> false
                    }
                } else {
                    false
                }
            }
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    if (internalEdit) return
                    val cur = s?.toString().orEmpty()
                    if (cur == prevText) return
                    internalEdit = true
                    if (cur.isEmpty() || !cur.startsWith(sentinel)) {
                        if (cur.isEmpty()) {
                            onKey("backspace")
                        } else {
                            val clean = cur.replace(sentinel, "").replace("\n", "")
                            if (clean.isNotEmpty()) onText(clean)
                            if (cur.contains('\n')) onKey("enter")
                        }
                        setText(sentinel)
                        setSelection(sentinel.length)
                        prevText = sentinel
                        internalEdit = false
                        return
                    }
                    var prefix = 0
                    val maxP = minOf(prevText.length, cur.length)
                    while (prefix < maxP && prevText[prefix] == cur[prefix]) {
                        prefix++
                    }
                    // Keep surrogate pairs aligned
                    if (prefix > 0 && Character.isHighSurrogate(prevText[prefix - 1])) {
                        prefix--
                    }
                    val removedLen = if (prefix < prevText.length) {
                        Character.codePointCount(prevText, prefix, prevText.length)
                    } else 0
                    for (i in 0 until removedLen) {
                        onKey("backspace")
                    }
                    val added = cur.substring(prefix)
                    if (added.isNotEmpty()) {
                        val clean = added.replace("\n", "")
                        if (clean.isNotEmpty()) onText(clean)
                        if (added.contains('\n')) onKey("enter")
                    }
                    if (cur.length > 64) {
                        setText(sentinel)
                        setSelection(sentinel.length)
                        prevText = sentinel
                    } else {
                        prevText = cur
                    }
                    internalEdit = false
                }
            })
        }

        val imm = activity.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        var kbOpen = false
        toggleButton.setOnClickListener {
            toggleButton.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
            kbOpen = !kbOpen
            if (kbOpen) {
                hiddenInput.requestFocus()
                hiddenInput.post {
                    imm?.showSoftInput(hiddenInput, InputMethodManager.SHOW_IMPLICIT)
                }
            } else {
                imm?.hideSoftInputFromWindow(hiddenInput.windowToken, 0)
                hiddenInput.clearFocus()
            }
        }

        val container = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        container.addView(hiddenInput, LinearLayout.LayoutParams(1, 1))
        container.addView(barWrap, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        parent.addView(
            container,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = (6 * d).toInt() },
        )
        return hiddenInput
    }
}
