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
import java.util.concurrent.Executors

private val exports = Executors.newSingleThreadExecutor()

internal class ExportCancelled : Exception()

internal data class ExportTarget(val attempt: String, val name: String, val size: Long) {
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
    generateSequence(error) { it.cause }.take(8)
        .any { it is ErrnoException && it.errno == OsConstants.ENOSPC } -> "no_space"
    else -> "unwritable"
}

/** A document the user already had is kept when it could not even be opened. */
internal fun shouldDiscard(started: Boolean, existingSize: Long?) = started || (existingSize ?: 0L) == 0L

// The picker grants write access to one document. Neither its URI nor a path reaches the WebView.
internal class FileExports(private val activity: MainActivity) {
    private val resolver get() = activity.contentResolver
    private var pending: Pair<Invoke, ExportTarget>? = null
    @Volatile private var cancelled: String? = null

    private val picker = activity.registerForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream")
    ) { uri ->
        val request = pending
        pending = null
        when {
            // The activity that asked is gone. Do not leave the empty document it created.
            request == null -> uri?.let { exports.execute { discard(it) } }
            uri == null -> finish(request.first, "cancelled")
            uri.scheme != "content" || uri.authority.isNullOrEmpty() -> finish(request.first, "unwritable")
            else -> exports.execute { write(request.first, request.second, uri) }
        }
    }

    private fun finish(invoke: Invoke, outcome: String) =
        invoke.resolve(JSObject().apply { put("outcome", outcome) })

    fun save(invoke: Invoke) {
        val target = try {
            val args = invoke.getArgs()
            ExportTarget(args.getString("attemptId"), args.getString("fileName"), args.getLong("bytes"))
        } catch (_: Exception) {
            return invoke.reject("invalid_request")
        }
        activity.runOnUiThread {
            if (pending != null || activity !== MainActivity.resumed) {
                return@runOnUiThread finish(invoke, "unavailable")
            }
            pending = invoke to target
            cancelled = null
            try {
                picker.launch(target.name)
            } catch (_: ActivityNotFoundException) {
                pending = null
                finish(invoke, "unavailable")
            }
        }
    }

    fun cancel(invoke: Invoke) {
        cancelled = invoke.getArgs().optString("attemptId")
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
            val source = File(activity.filesDir, "yezi/file-exports/${target.attempt}/ready.bin")
            val sha256 = source.inputStream().use { input ->
                checkNotNull(resolver.openOutputStream(uri, "wt")).use { out ->
                    started = true
                    copyExport(input, out, target.size) { cancelled == target.attempt }.also { out.flush() }
                }
            }
            invoke.resolve(JSObject().apply {
                put("outcome", "saved")
                put("bytes", target.size)
                put("sha256", sha256)
            })
        } catch (error: Exception) {
            if (shouldDiscard(started, existing)) discard(uri)
            finish(invoke, exportFailure(error))
        }
    }

    private fun size(uri: Uri): Long? = try {
        resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use {
            if (it.moveToFirst() && !it.isNull(0)) it.getLong(0) else null
        }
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
