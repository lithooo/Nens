package com.mynotch.companion

import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.appcompat.app.AppCompatActivity
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors

class PcFilesActivity : AppCompatActivity() {
    private val ioExec = Executors.newSingleThreadExecutor()
    private var currentRoot = "downloads"
    private var currentPath = ""
    private var currentEntries: List<PcFileEntry> = emptyList()

    private lateinit var desktopTabBtn: Button
    private lateinit var downloadsTabBtn: Button
    private lateinit var pathBannerTv: TextView
    private lateinit var upBtn: Button
    private lateinit var listContainer: LinearLayout

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val cfg = Prefs.getPairedPc(this)
        if (cfg == null) {
            Toast.makeText(this, "Pair your PC first", Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        val d = resources.displayMetrics.density
        val pad = (18 * d).toInt()
        val rootCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.BLACK)
            setPadding(pad, (16 * d).toInt(), pad, pad)
        }

        // Top Bar
        val topRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val titleCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val titleTv = TextView(this).apply {
            text = "PC Files"
            textSize = 24f
            setTextColor(Color.parseColor("#F8FAFC"))
            setTypeface(null, Typeface.BOLD)
        }
        val subTv = TextView(this).apply {
            text = "${cfg.pcName} · Desktop & Downloads"
            textSize = 12f
            setTextColor(Color.parseColor("#94A3B8"))
        }
        titleCol.addView(titleTv)
        titleCol.addView(subTv)
        val closeBtn = Button(this).apply {
            text = "Close"
            textSize = 12f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.pill_chip)
            setPadding((14 * d).toInt(), (6 * d).toInt(), (14 * d).toInt(), (6 * d).toInt())
            setOnClickListener { finish() }
        }
        topRow.addView(titleCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        topRow.addView(closeBtn)
        rootCol.addView(topRow, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            bottomMargin = (14 * d).toInt()
        })

        // Root Switcher ([Downloads | Desktop])
        val switchRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        downloadsTabBtn = Button(this).apply {
            text = "Downloads"
            textSize = 13f
            setOnClickListener { switchRoot("downloads") }
        }
        desktopTabBtn = Button(this).apply {
            text = "Desktop"
            textSize = 13f
            setOnClickListener { switchRoot("desktop") }
        }
        switchRow.addView(downloadsTabBtn, LinearLayout.LayoutParams(0, (44 * d).toInt(), 1f).apply { marginEnd = (8 * d).toInt() })
        switchRow.addView(desktopTabBtn, LinearLayout.LayoutParams(0, (44 * d).toInt(), 1f))
        rootCol.addView(switchRow, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            bottomMargin = (10 * d).toInt()
        })

        // Breadcrumb + Up Bar
        val crumbRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundResource(R.drawable.card_bg)
            setPadding((14 * d).toInt(), (10 * d).toInt(), (14 * d).toInt(), (10 * d).toInt())
        }
        pathBannerTv = TextView(this).apply {
            text = "/Downloads"
            textSize = 12.5f
            setTextColor(Color.parseColor("#CBD5E1"))
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.MIDDLE
        }
        upBtn = Button(this).apply {
            text = "↑ Up"
            textSize = 11.5f
            setTextColor(Color.parseColor("#38BDF8"))
            setBackgroundResource(R.drawable.pill_chip)
            setPadding((12 * d).toInt(), (4 * d).toInt(), (12 * d).toInt(), (4 * d).toInt())
            visibility = View.GONE
            setOnClickListener { navigateUp() }
        }
        val refBtn = Button(this).apply {
            text = "Refresh"
            textSize = 11.5f
            setTextColor(Color.WHITE)
            setBackgroundResource(R.drawable.pill_chip)
            setPadding((12 * d).toInt(), (4 * d).toInt(), (12 * d).toInt(), (4 * d).toInt())
            setOnClickListener { loadDirectory() }
        }
        crumbRow.addView(pathBannerTv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        crumbRow.addView(upBtn, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginEnd = (6 * d).toInt() })
        crumbRow.addView(refBtn)
        rootCol.addView(crumbRow, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            bottomMargin = (12 * d).toInt()
        })

        val scroll = ScrollView(this).apply {
            isFillViewport = true
        }
        listContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        scroll.addView(listContainer)
        rootCol.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        setContentView(rootCol)
        NetworkHelper.applySafeInsets(this, rootCol)
        updateTabStyles()
        loadDirectory()
    }

    override fun onDestroy() {
        ioExec.shutdown()
        super.onDestroy()
    }

    private fun switchRoot(root: String) {
        currentRoot = root
        currentPath = ""
        updateTabStyles()
        loadDirectory()
    }

    private fun navigateUp() {
        if (currentPath.isEmpty()) return
        currentPath = currentPath.substringBeforeLast('/', "")
        loadDirectory()
    }

    private fun updateTabStyles() {
        val isDown = currentRoot == "downloads"
        if (isDown) {
            downloadsTabBtn.setTextColor(Color.BLACK)
            downloadsTabBtn.setTypeface(null, Typeface.BOLD)
            downloadsTabBtn.setBackgroundResource(R.drawable.btn_primary)
            desktopTabBtn.setTextColor(Color.WHITE)
            desktopTabBtn.setTypeface(null, Typeface.NORMAL)
            desktopTabBtn.setBackgroundResource(R.drawable.btn_secondary)
        } else {
            desktopTabBtn.setTextColor(Color.BLACK)
            desktopTabBtn.setTypeface(null, Typeface.BOLD)
            desktopTabBtn.setBackgroundResource(R.drawable.btn_primary)
            downloadsTabBtn.setTextColor(Color.WHITE)
            downloadsTabBtn.setTypeface(null, Typeface.NORMAL)
            downloadsTabBtn.setBackgroundResource(R.drawable.btn_secondary)
        }
    }

    private fun loadDirectory() {
        val cfg = Prefs.getPairedPc(this) ?: return
        val rootLabel = if (currentRoot == "desktop") "Desktop" else "Downloads"
        pathBannerTv.text = if (currentPath.isEmpty()) "/$rootLabel" else "/$rootLabel/$currentPath"
        upBtn.visibility = if (currentPath.isEmpty()) View.GONE else View.VISIBLE

        listContainer.removeAllViews()
        listContainer.addView(TextView(this).apply {
            text = "Loading $rootLabel..."
            textSize = 13f
            setTextColor(Color.parseColor("#94A3B8"))
        })

        ioExec.execute {
            runCatching { HybridClient.listPcFiles(this, cfg, currentRoot, currentPath) }
                .onSuccess { (entries, route) ->
                    runOnUiThread {
                        currentEntries = entries
                        renderEntries(route)
                    }
                }
                .onFailure { err ->
                    runOnUiThread {
                        listContainer.removeAllViews()
                        listContainer.addView(TextView(this).apply {
                            text = "Failed: ${err.message}"
                            textSize = 13f
                            setTextColor(Color.parseColor("#F87171"))
                        })
                    }
                }
        }
    }

    private fun renderEntries(route: String) {
        listContainer.removeAllViews()
        val d = resources.displayMetrics.density
        if (currentEntries.isEmpty()) {
            listContainer.addView(TextView(this).apply {
                text = "Folder is empty ($route)"
                textSize = 13f
                setTextColor(Color.parseColor("#64748B"))
            })
            return
        }
        val dateFmt = SimpleDateFormat("MMM d · HH:mm", Locale.getDefault())
        for (item in currentEntries) {
            val card = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding((14 * d).toInt(), (12 * d).toInt(), (14 * d).toInt(), (12 * d).toInt())
                background = GradientDrawable().apply {
                    setColor(Color.parseColor("#121214"))
                    cornerRadius = 18 * d
                }
                setOnClickListener {
                    if (item.isDir) {
                        currentPath = item.relPath
                        loadDirectory()
                    } else {
                        downloadFile(item)
                    }
                }
            }

            val badge = TextView(this).apply {
                text = if (item.isDir) "DIR" else item.ext.uppercase().ifBlank { "FILE" }.take(4)
                textSize = 10.5f
                gravity = Gravity.CENTER
                setTypeface(null, Typeface.BOLD)
                setTextColor(Color.parseColor(if (item.isDir) "#38BDF8" else "#E2E8F0"))
                background = GradientDrawable().apply {
                    setColor(Color.parseColor(if (item.isDir) "#172554" else "#1E293B"))
                    cornerRadius = 10 * d
                }
                setPadding((8 * d).toInt(), (6 * d).toInt(), (8 * d).toInt(), (6 * d).toInt())
            }

            val infoCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            val nameTv = TextView(this).apply {
                text = item.name
                textSize = 14f
                setTextColor(Color.WHITE)
                setTypeface(null, Typeface.BOLD)
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            }
            val metaStr = if (item.isDir) {
                "Folder · ${if (item.modifiedSec > 0) dateFmt.format(Date(item.modifiedSec * 1000L)) else ""}"
            } else {
                "${NetworkHelper.formatBytes(item.size)} · ${if (item.modifiedSec > 0) dateFmt.format(Date(item.modifiedSec * 1000L)) else ""}"
            }
            val metaTv = TextView(this).apply {
                text = metaStr.trimEnd(' ', '·')
                textSize = 11.5f
                setTextColor(Color.parseColor("#94A3B8"))
                setPadding(0, (3 * d).toInt(), 0, 0)
            }
            infoCol.addView(nameTv)
            infoCol.addView(metaTv)

            val actionHint = TextView(this).apply {
                text = if (item.isDir) "›" else "↓"
                textSize = 16f
                setTextColor(Color.parseColor("#38BDF8"))
                setTypeface(null, Typeface.BOLD)
                setPadding((10 * d).toInt(), 0, (4 * d).toInt(), 0)
            }

            card.addView(badge, LinearLayout.LayoutParams((46 * d).toInt(), ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                marginEnd = (12 * d).toInt()
            })
            card.addView(infoCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            card.addView(actionHint)

            listContainer.addView(card, LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = (8 * d).toInt()
            })
        }
    }

    private fun downloadFile(item: PcFileEntry) {
        val cfg = Prefs.getPairedPc(this) ?: return
        Toast.makeText(this, "Downloading ${item.name}...", Toast.LENGTH_SHORT).show()
        ioExec.execute {
            runCatching { HybridClient.downloadPcFileToDownloads(this, cfg, currentRoot, item) }
                .onSuccess { (uri, route) ->
                    runOnUiThread {
                        Toast.makeText(this, "Saved to Download/Nens via $route ✓", Toast.LENGTH_LONG).show()
                        if (uri != null) {
                            runCatching {
                                val vi = Intent(Intent.ACTION_VIEW).apply {
                                    setDataAndType(uri, "*/*")
                                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                }
                                if (vi.resolveActivity(packageManager) != null) {
                                    // Keep available cleanly if user opens from notification/history
                                }
                            }
                        }
                    }
                }
                .onFailure { err ->
                    runOnUiThread {
                        Toast.makeText(this, "Download failed: ${err.message}", Toast.LENGTH_LONG).show()
                    }
                }
        }
    }
}
