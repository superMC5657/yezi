package com.yezi.mobile

import android.content.ActivityNotFoundException
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.OsConstants
import androidx.activity.result.contract.ActivityResultContracts
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

private val exports = Executors.newSingleThreadExecutor()

internal class ExportCancelled : Exception()

/** The user picked a document that already has content. Opening it for writing would empty it first. */
internal class ExportOccupied : Exception()

internal fun requireEmpty(existingSize: Long?) {
    if (existingSize != null && existingSize > 0) throw ExportOccupied()
}

/** [save] is the core's number for this one save, so stopping it never stops a later one. */
internal data class ExportTarget(val attempt: String, val name: String, val size: Long, val save: Long) {
    init {
        require(attempt.matches(Regex("[0-9a-f]{32}")))
        require(name.isNotBlank() && '/' !in name && '\\' !in name && size > 0)
    }
}

/** Writes exactly [size] bytes and returns the digest of what was written. */
internal fun copyExport(input: InputStream, out: OutputStream, size: Long, cancelled: () -> Boolean): String {
    val digest = MessageDigest.getInstance("SHA-256")
    val buffer = ByteArray(128 * 1024)
    var left = size
    while (left > 0) {
        if (cancelled()) throw ExportCancelled()
        val n = input.read(buffer, 0, minOf(buffer.size.toLong(), left).toInt())
        check(n > 0)
        out.write(buffer, 0, n)
        digest.update(buffer, 0, n)
        left -= n
    }
    check(input.read() == -1)
    return digest.digest().joinToString("") { "%02x".format(it) }
}

internal fun exportFailure(error: Throwable): String = when {
    error is ExportCancelled -> "cancelled"
    error is ExportOccupied -> "occupied"
    generateSequence(error) { it.cause }.take(8)
        .any { it is ErrnoException && it.errno == OsConstants.ENOSPC } -> "no_space"
    else -> "unwritable"
}

/**
 * A document that had content is never written, so it is never removed either. When the provider tells
 * neither size nor content, only what this save has started to write may go.
 */
internal fun shouldDiscard(started: Boolean, existingSize: Long?) =
    if (existingSize == null) started else existingSize == 0L

/** Saves the user stopped. The request may arrive before, while or after the bridge handles that save. */
internal class StoppedSaves {
    private val keys = ConcurrentHashMap.newKeySet<Pair<String, Long>>()
    fun stop(attempt: String, save: Long) { keys.add(attempt to save) }
    fun has(target: ExportTarget) = (target.attempt to target.save) in keys
    fun forget(target: ExportTarget) { keys.remove(target.attempt to target.save) }
}

// The picker grants write access to one document. Neither its URI nor a path reaches the WebView.
internal class FileExports(private val activity: MainActivity) {
    private val resolver get() = activity.contentResolver
    private var pending: Pair<Invoke, ExportTarget>? = null
    private val stopped = StoppedSaves()

    private val picker = activity.registerForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream")
    ) { uri ->
        val request = pending
        pending = null
        when {
            // The activity that asked is gone. Do not leave the empty document it created.
            request == null -> uri?.let { exports.execute { if (shouldDiscard(false, size(it))) discard(it) } }
            uri == null -> finish(request, "cancelled")
            uri.scheme != "content" || uri.authority.isNullOrEmpty() -> finish(request, "unwritable")
            else -> exports.execute { write(request.first, request.second, uri) }
        }
    }

    private fun finish(request: Pair<Invoke, ExportTarget>, outcome: String) {
        stopped.forget(request.second)
        request.first.resolve(JSObject().apply { put("outcome", outcome) })
    }

    fun save(invoke: Invoke) {
        val target = try {
            val args = invoke.getArgs()
            ExportTarget(args.getString("attemptId"), args.getString("fileName"), args.getLong("bytes"), args.getLong("save"))
        } catch (_: Exception) {
            return invoke.reject("invalid_request")
        }
        activity.runOnUiThread {
            val request = invoke to target
            if (stopped.has(target)) return@runOnUiThread finish(request, "cancelled")
            if (pending != null || activity !== MainActivity.resumed) {
                return@runOnUiThread finish(request, "unavailable")
            }
            pending = request
            try {
                picker.launch(target.name)
            } catch (_: ActivityNotFoundException) {
                pending = null
                finish(request, "unavailable")
            }
        }
    }

    fun cancel(invoke: Invoke) {
        val args = invoke.getArgs()
        stopped.stop(args.optString("attemptId"), args.optLong("save"))
        invoke.resolve(JSObject())
    }

    /** The result belongs to this activity instance, so an unanswered request can no longer finish. */
    fun abandon() {
        pending?.first?.reject("picker_closed")
        pending = null
    }

    private fun write(invoke: Invoke, target: ExportTarget, uri: Uri) {
        val existing = size(uri)
        var started = false
        try {
            if (stopped.has(target)) throw ExportCancelled()
            requireEmpty(existing)
            val source = File(activity.filesDir, "yezi/file-exports/${target.attempt}/ready.bin")
            val sha256 = source.inputStream().use { input ->
                checkNotNull(resolver.openOutputStream(uri, "wt")).use { out ->
                    started = true
                    copyExport(input, out, target.size) { stopped.has(target) }.also { out.flush() }
                }
            }
            stopped.forget(target)
            invoke.resolve(JSObject().apply {
                put("outcome", "saved")
                put("bytes", target.size)
                put("sha256", sha256)
            })
        } catch (error: Exception) {
            if (shouldDiscard(started, existing)) discard(uri)
            finish(invoke to target, exportFailure(error))
        }
    }

    private fun size(uri: Uri): Long? = try {
        resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use {
            if (it.moveToFirst() && !it.isNull(0)) it.getLong(0) else null
        }
    } catch (_: Exception) {
        null
    } ?: try {
        // Some providers leave the size out. One byte is enough to know that the document is not new.
        resolver.openInputStream(uri)?.use { if (it.read() == -1) 0L else 1L }
    } catch (_: Exception) {
        null
    }

    private fun discard(uri: Uri) {
        try {
            DocumentsContract.deleteDocument(resolver, uri)
        } catch (_: Exception) {
            // The provider may refuse deletion. The task still reports that nothing was saved.
        }
    }
}
