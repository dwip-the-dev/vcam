package com.dwip.vcam.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import java.io.File

/** Decode a JPEG/PNG with sub-sampling to keep thumbnails/previews memory friendly. */
fun decodeSampled(bytes: ByteArray, maxDim: Int): Bitmap? {
    return try {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        var sample = 1
        while (bounds.outWidth / (sample * 2) >= maxDim || bounds.outHeight / (sample * 2) >= maxDim) sample *= 2
        val opts = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
    } catch (t: Throwable) {
        null
    }
}

fun decodeSampled(file: File?, maxDim: Int): Bitmap? {
    if (file == null || !file.exists()) return null
    return try {
        decodeSampled(file.readBytes(), maxDim)
    } catch (t: Throwable) {
        null
    }
}
