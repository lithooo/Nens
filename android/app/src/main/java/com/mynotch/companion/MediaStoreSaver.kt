package com.mynotch.companion

import android.content.ContentValues
import android.content.Context
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream

data class SavedMediaResult(
    val uri: Uri,
    val fileName: String,
    val mimeType: String,
    val bytesWritten: Long,
)

object MediaStoreSaver {
    fun mimeTypeFor(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        val guessed = if (ext.isNotEmpty()) {
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
        } else null
        return guessed ?: "application/octet-stream"
    }

    fun sanitizeName(raw: String): String {
        val base = raw.substringAfterLast('/').substringAfterLast('\\').trim()
        val clean = base.replace(Regex("""[:*?"<>|\u0000]"""), "_")
        return clean.ifBlank { "received_${System.currentTimeMillis()}.bin" }
    }

    fun saveStreamToDownloadsMyNotch(
        ctx: Context,
        rawName: String,
        expectedBytes: Long,
        streamCopy: (java.io.OutputStream) -> Long,
    ): SavedMediaResult {
        val fileName = sanitizeName(rawName)
        val mime = mimeTypeFor(fileName)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val resolver = ctx.contentResolver
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, fileName)
                put(MediaStore.Downloads.MIME_TYPE, mime)
                put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/MyNotch")
                put(MediaStore.Downloads.IS_PENDING, 1)
                if (expectedBytes > 0) {
                    put(MediaStore.Downloads.SIZE, expectedBytes)
                }
            }
            val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: error("Failed creating MediaStore Download entry")
            var written = 0L
            try {
                resolver.openOutputStream(uri)?.use { os ->
                    written = streamCopy(os)
                    os.flush()
                } ?: error("Failed opening MediaStore output stream")
                values.clear()
                values.put(MediaStore.Downloads.IS_PENDING, 0)
                resolver.update(uri, values, null, null)
            } catch (t: Throwable) {
                runCatching { resolver.delete(uri, null, null) }
                throw t
            }

            // Trigger MediaScanner on underlying path so images/videos appear in Samsung Gallery immediately
            runCatching {
                resolver.query(uri, arrayOf(MediaStore.MediaColumns.DATA), null, null, null)?.use { c ->
                    if (c.moveToFirst()) {
                        val realPath = c.getString(0)
                        if (!realPath.isNullOrBlank()) {
                            MediaScannerConnection.scanFile(ctx, arrayOf(realPath), arrayOf(mime), null)
                        }
                    }
                }
            }
            return SavedMediaResult(uri, fileName, mime, written)
        } else {
            @Suppress("DEPRECATION")
            val dir = File(
                Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
                "MyNotch"
            )
            dir.mkdirs()
            var target = File(dir, fileName)
            if (target.exists()) {
                val dot = fileName.lastIndexOf('.')
                val stem = if (dot > 0) fileName.substring(0, dot) else fileName
                val ext = if (dot > 0) fileName.substring(dot) else ""
                var idx = 1
                while (target.exists() && idx < 999) {
                    target = File(dir, "$stem ($idx)$ext")
                    idx++
                }
            }
            var written = 0L
            FileOutputStream(target).use { os ->
                written = streamCopy(os)
                os.flush()
            }
            MediaScannerConnection.scanFile(ctx, arrayOf(target.absolutePath), arrayOf(mime), null)
            return SavedMediaResult(Uri.fromFile(target), target.name, mime, written)
        }
    }

    fun copyFixedOrChunked(
        input: InputStream,
        output: java.io.OutputStream,
        contentLength: Long,
        onProgress: (Long) -> Unit,
    ): Long {
        val buf = ByteArray(65_536)
        var total = 0L
        var lastReport = 0L
        while (contentLength < 0 || total < contentLength) {
            val want = if (contentLength < 0) buf.size else minOf(buf.size.toLong(), contentLength - total).toInt()
            val n = input.read(buf, 0, want)
            if (n <= 0) break
            output.write(buf, 0, n)
            total += n
            val now = System.currentTimeMillis()
            if (now - lastReport >= 120L) {
                lastReport = now
                onProgress(total)
            }
        }
        if (contentLength > 0 && total < contentLength) {
            error("Unexpected EOF at $total/$contentLength bytes")
        }
        onProgress(total)
        return total
    }
}
