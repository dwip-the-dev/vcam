package com.dwip.vcam.data

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import com.dwip.vcam.engine.NativeEngine
import java.io.File

sealed class ImportOutcome {
    data class Success(val preset: Preset, val message: String) : ImportOutcome()
    data class LmcDetected(val message: String) : ImportOutcome()
    data class Failure(val message: String) : ImportOutcome()
}

/**
 * Loads, saves, imports and exports vcam XML presets and .cube LUTs.
 *
 * Storage layout:
 *  - app-private: filesDir/presets/*.xml (active working set), filesDir/luts/*.cube
 *  - user-visible export: /sdcard/DCIM/vcam/presets/*.xml via MediaStore
 *  - adb-friendly drop folder: /sdcard/Android/data/com.dwip.vcam/files/presets/
 */
class XmlPresetRepository(private val context: Context) {

    val presetsDir: File = File(context.filesDir, "presets").apply { mkdirs() }
    val lutsDir: File = File(context.filesDir, "luts").apply { mkdirs() }
    private val prefs = context.getSharedPreferences("vcam_prefs", Context.MODE_PRIVATE)

    val builtinIds: List<String> = listOf("day_4995", "night_147", "foliage_159", "natural_clean", "iphone14_ultra_pixel")

    fun lutDirPath(): String = lutsDir.absolutePath

    /** Copy bundled starter presets and LUTs from assets into app storage. */
    fun seedFromAssets() {
        try {
            context.assets.list("presets")?.forEach { name ->
                if (name.endsWith(".xml")) {
                    context.assets.open("presets/$name").use { input ->
                        File(presetsDir, name).outputStream().use { out -> input.copyTo(out) }
                    }
                }
            }
        } catch (_: Throwable) {
        }
        try {
            context.assets.list("luts")?.forEach { name ->
                if (name.endsWith(".cube")) {
                    val target = File(lutsDir, name)
                    if (!target.exists()) {
                        context.assets.open("luts/$name").use { input ->
                            target.outputStream().use { out -> input.copyTo(out) }
                        }
                    }
                }
            }
        } catch (_: Throwable) {
        }
        if (builtinIds.none { File(presetsDir, "$it.xml").exists() }) {
            File(presetsDir, "natural_clean.xml").writeText(Preset().toXml())
        }
    }

    fun loadAll(): List<Preset> {
        seedFromAssets()
        val files = presetsDir.listFiles { f -> f.isFile && f.name.endsWith(".xml") }?.toList().orEmpty()
        val presets = files.mapNotNull { file ->
            runCatching { Preset.parse(file.readText()) }.getOrNull()
        }.associateBy { it.id }
        val ordered = mutableListOf<Preset>()
        for (id in builtinIds) presets[id]?.let { ordered.add(it) }
        presets.values.filter { it.id !in builtinIds }.sortedBy { it.name.lowercase() }.forEach { ordered.add(it) }
        return ordered.ifEmpty { listOf(Preset()) }
    }

    fun getActive(): Preset {
        val all = loadAll()
        val activeId = prefs.getString("active_preset_id", null)
        return all.firstOrNull { it.id == activeId }
            ?: all.firstOrNull { it.id == "day_4995" }
            ?: all.first()
    }

    fun getById(id: String): Preset? = loadAll().firstOrNull { it.id == id }

    fun setActive(id: String) {
        prefs.edit().putString("active_preset_id", id).apply()
    }

    fun isBuiltin(id: String): Boolean = id in builtinIds

    /** Save a preset to app storage (+ user-visible DCIM export) and optionally activate it. */
    fun save(preset: Preset, activate: Boolean = true, exportToDcim: Boolean = true): Preset {
        val safeId = preset.id.lowercase().replace(Regex("[^a-z0-9_\\-]"), "_").ifBlank { "custom" }
        val clean = preset.copy(id = safeId).clamped()
        val canonical = NativeEngine.validatePreset(clean.toXml()) ?: clean.toXml()
        File(presetsDir, "$safeId.xml").writeText(canonical)
        if (activate) setActive(safeId)
        if (exportToDcim) exportPresetToDcim(clean, canonical)
        return Preset.parse(canonical) ?: clean
    }

    fun exportPresetToDcim(preset: Preset, xml: String = preset.toXml()): Uri? {
        return runCatching {
            val resolver = context.contentResolver
            val collection = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            val relPath = "${Environment.DIRECTORY_DCIM}/vcam/presets/"
            // overwrite existing file with the same id
            runCatching {
                resolver.delete(
                    collection,
                    "${MediaStore.MediaColumns.DISPLAY_NAME}=? AND ${MediaStore.MediaColumns.RELATIVE_PATH}=?",
                    arrayOf("${preset.id}.xml", relPath)
                )
            }
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, "${preset.id}.xml")
                put(MediaStore.MediaColumns.MIME_TYPE, "application/xml")
                put(MediaStore.MediaColumns.RELATIVE_PATH, relPath)
            }
            val uri = resolver.insert(collection, values) ?: return null
            resolver.openOutputStream(uri)?.use { it.write(xml.toByteArray(Charsets.UTF_8)) }
            uri
        }.getOrNull()
    }

    private fun displayName(uri: Uri): String {
        return runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/') ?: "import"
    }

    fun importPresetFromUri(uri: Uri): ImportOutcome {
        return try {
            val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                ?: return ImportOutcome.Failure("Cannot read file")
            if (bytes.size > 2_000_000) return ImportOutcome.Failure("File too large for a preset")
            val text = String(bytes, Charsets.UTF_8)
            if (text.contains("<map") && text.contains("pref_")) {
                return ImportOutcome.LmcDetected(
                    "This is an LMC XML. Run scripts/lmc_to_vcam.py to convert it, or use the bundled iPhone 14 Ultra Pixel port."
                )
            }
            val canonical = NativeEngine.validatePreset(text)
                ?: return ImportOutcome.Failure("Not a valid vcam_preset v1 XML")
            val parsed = Preset.parse(canonical) ?: return ImportOutcome.Failure("Could not parse preset")
            val fileName = displayName(uri).substringBeforeLast('.').ifBlank { parsed.id }
            var id = parsed.id.ifBlank { "imported_${fileName.lowercase().replace(Regex("[^a-z0-9_]"), "_")}" }
            if (isBuiltin(id)) id = "user_$id"
            if (File(presetsDir, "$id.xml").exists() && parsed.id != fileName) {
                // imported file already exists: suffix a counter
                var n = 2
                while (File(presetsDir, "$id.xml").exists()) {
                    id = "${parsed.id}_$n"
                    n++
                }
            }
            val toSave = parsed.copy(id = id)
            val saved = save(toSave, activate = true)
            ImportOutcome.Success(saved, "Imported preset '${saved.name}'")
        } catch (t: Throwable) {
            ImportOutcome.Failure("Import failed: ${t.message ?: "unknown error"}")
        }
    }

    fun importLutFromUri(uri: Uri): ImportOutcome {
        return try {
            val name = displayName(uri).let { if (it.endsWith(".cube", true)) it else "$it.cube" }
                .replace(Regex("[^A-Za-z0-9_.\\-]"), "_")
            val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                ?: return ImportOutcome.Failure("Cannot read LUT")
            if (bytes.size > 8_000_000) return ImportOutcome.Failure("LUT too large")
            val text = String(bytes, Charsets.UTF_8)
            if (!text.contains("LUT_3D_SIZE")) return ImportOutcome.Failure("Not a 3D .cube LUT")
            File(lutsDir, name).writeBytes(bytes)
            ImportOutcome.Success(Preset(), "LUT '$name' imported")
        } catch (t: Throwable) {
            ImportOutcome.Failure("LUT import failed: ${t.message ?: "unknown"}")
        }
    }

    fun listLuts(): List<String> =
        lutsDir.listFiles { f -> f.isFile && f.name.endsWith(".cube", true) }?.map { it.name }?.sorted().orEmpty()

    fun deletePreset(id: String): Boolean {
        if (isBuiltin(id)) return false
        val ok = File(presetsDir, "$id.xml").delete()
        if (prefs.getString("active_preset_id", null) == id) setActive("day_4995")
        return ok
    }
}
