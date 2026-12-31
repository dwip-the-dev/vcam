package com.dwip.vcam.data

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Saves captures into app storage (for instant gallery preview) and MediaStore. */
object MediaStoreSaver {

    data class Saved(val uri: Uri?, val localFile: File, val displayName: String, val mime: String)

    fun capturesDir(context: Context): File = File(context.filesDir, "captures").apply { mkdirs() }

    fun latestCapture(context: Context): File? =
        capturesDir(context).listFiles { f ->
            f.isFile && (f.name.endsWith(".jpg") || f.name.endsWith(".png") || f.name.endsWith(".dng"))
        }?.maxByOrNull { it.lastModified() }

    fun save(context: Context, bytes: ByteArray, format: String): Saved {
        val fmt = format.lowercase()
        val (ext, mime) = when (fmt) {
            "png16", "png" -> "png" to "image/png"
            "dng" -> "dng" to "image/x-adobe-dng"
            else -> "jpg" to "image/jpeg"
        }
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss_SSS", Locale.US).format(Date())
        val display = "VCAM_$stamp.$ext"
        val local = File(capturesDir(context), display)
        local.writeBytes(bytes)

        var uri: Uri? = null
        runCatching {
            val resolver = context.contentResolver
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, display)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
                if (ext == "dng") {
                    put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_DCIM}/vcam")
                } else {
                    put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_PICTURES}/vcam")
                }
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val collection = if (ext == "dng") {
                MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            } else {
                MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            }
            val insertUri = resolver.insert(collection, values)
            if (insertUri != null) {
                resolver.openOutputStream(insertUri)?.use { it.write(bytes) }
                val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                resolver.update(insertUri, done, null, null)
                uri = insertUri
            }
        }
        return Saved(uri, local, display, mime)
    }
}
