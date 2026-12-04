package com.mynotch.companion

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Build
import android.provider.MediaStore
import android.util.Size
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream

object PhoneGalleryHelper {
    fun requiredPermission(): String =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_IMAGES
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }

    fun hasGalleryPermission(ctx: Context): Boolean =
        ContextCompat.checkSelfPermission(ctx, requiredPermission()) == PackageManager.PERMISSION_GRANTED

    fun listRecentPhotosJson(ctx: Context, limit: Int = 12): JSONObject {
        val granted = hasGalleryPermission(ctx)
        val photos = JSONArray()
        if (!granted) {
            return JSONObject()
                .put("ok", true)
                .put("permission_granted", false)
                .put("photos", photos)
        }
        val projection = arrayOf(
            MediaStore.Images.Media._ID,
            MediaStore.Images.Media.DISPLAY_NAME,
            MediaStore.Images.Media.MIME_TYPE,
            MediaStore.Images.Media.SIZE,
            MediaStore.Images.Media.DATE_MODIFIED,
        )
        val sort = "${MediaStore.Images.Media.DATE_MODIFIED} DESC"
        runCatching {
            ctx.contentResolver.query(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                projection,
                null,
                null,
                sort,
            )?.use { c ->
                val colId = c.getColumnIndexOrThrow(MediaStore.Images.Media._ID)
                val colName = c.getColumnIndex(MediaStore.Images.Media.DISPLAY_NAME)
                val colMime = c.getColumnIndex(MediaStore.Images.Media.MIME_TYPE)
                val colSize = c.getColumnIndex(MediaStore.Images.Media.SIZE)
                val colDate = c.getColumnIndex(MediaStore.Images.Media.DATE_MODIFIED)
                while (c.moveToNext() && photos.length() < limit.coerceIn(1, 24)) {
                    val id = c.getLong(colId)
                    val name = if (colName >= 0) c.getString(colName) ?: "photo_$id.jpg" else "photo_$id.jpg"
                    val mime = if (colMime >= 0) c.getString(colMime) ?: "image/jpeg" else "image/jpeg"
                    val size = if (colSize >= 0) c.getLong(colSize) else 0L
                    val date = if (colDate >= 0) c.getLong(colDate) else 0L
                    photos.put(
                        JSONObject()
                            .put("id", id)
                            .put("name", name)
                            .put("mime", mime)
                            .put("size", size)
                            .put("date", date)
                    )
                }
            }
        }
        return JSONObject()
            .put("ok", true)
            .put("permission_granted", true)
            .put("photos", photos)
    }

    fun loadThumbJpeg(ctx: Context, id: Long, maxDim: Int = 240): ByteArray? {
        if (!hasGalleryPermission(ctx)) return null
        val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id)
        val bmp: Bitmap = runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val dim = maxDim.coerceIn(96, 512)
                ctx.contentResolver.loadThumbnail(uri, Size(dim, dim), null)
            } else {
                @Suppress("DEPRECATION")
                MediaStore.Images.Thumbnails.getThumbnail(
                    ctx.contentResolver,
                    id,
                    MediaStore.Images.Thumbnails.MINI_KIND,
                    BitmapFactory.Options(),
                )
            }
        }.getOrNull() ?: return null

        return try {
            val out = ByteArrayOutputStream(32 * 1024)
            bmp.compress(Bitmap.CompressFormat.JPEG, 82, out)
            out.toByteArray()
        } finally {
            bmp.recycle()
        }
    }

    fun loadFullPhoto(ctx: Context, id: Long): Triple<String, String, ByteArray>? {
        if (!hasGalleryPermission(ctx)) return null
        val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id)
        var name = "phone_photo_$id.jpg"
        var mime = "image/jpeg"
        runCatching {
            ctx.contentResolver.query(
                uri,
                arrayOf(MediaStore.Images.Media.DISPLAY_NAME, MediaStore.Images.Media.MIME_TYPE),
                null,
                null,
                null,
            )?.use { c ->
                if (c.moveToFirst()) {
                    c.getString(0)?.takeIf { it.isNotBlank() }?.let { name = it }
                    c.getString(1)?.takeIf { it.isNotBlank() }?.let { mime = it }
                }
            }
        }
        val bytes = ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: return null
        return Triple(name, mime, bytes)
    }
}
