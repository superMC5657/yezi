package com.yezi.mobile

import android.content.Intent
import android.net.Uri
import android.os.ParcelFileDescriptor
import androidx.activity.result.contract.ActivityResultContracts
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.util.concurrent.Executors

private const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION
private val documents = Executors.newFixedThreadPool(3)
private val grants = Executors.newSingleThreadExecutor()

// The document URI stays in Android. The catalog only needs a stable key for its snapshot.
internal fun catalogDocumentKey(uri: String): String =
    "document:" + MessageDigest.getInstance("SHA-256").digest(uri.toByteArray())
        .joinToString("") { "%02x".format(it) }

internal fun copyDocument(input: InputStream, output: OutputStream, limit: Int = 16 * 1024 * 1024) {
    val buffer = ByteArray(64 * 1024)
    var available = limit
    while (true) {
        val count = input.read(buffer, 0, minOf(buffer.size, available + 1))
        if (count < 0) return
        require(count in 1..available)
        output.write(buffer, 0, count)
        available -= count
    }
}

internal class CatalogDocuments(private val activity: MainActivity) {
    private val resolver get() = activity.contentResolver
    private val picked = linkedMapOf<String, Uri>()
    private var pending: Invoke? = null
    private val picker = activity.registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val invoke = pending ?: return@registerForActivityResult
        pending = null
        if (uri == null) {
            invoke.resolve(JSObject())
        } else if (uri.scheme != "content" || uri.authority.isNullOrEmpty()) {
            invoke.reject("document_unavailable")
        } else {
            val key = catalogDocumentKey(uri.toString())
            synchronized(picked) {
                picked[key] = uri
                if (picked.size > 32) picked.remove(picked.keys.first())
            }
            invoke.resolve(JSObject().apply { put("key", key) })
        }
    }

    fun pick(invoke: Invoke) {
        activity.runOnUiThread {
            if (pending != null || activity !== MainActivity.resumed) {
                invoke.reject("picker_unavailable")
                return@runOnUiThread
            }
            pending = invoke
            try {
                picker.launch(arrayOf("application/json", "text/plain", "application/octet-stream"))
            } catch (_: Exception) {
                pending = null
                invoke.reject("picker_unavailable")
            }
        }
    }

    private fun persisted(key: String) = resolver.persistedUriPermissions
        .firstOrNull { it.isReadPermission && catalogDocumentKey(it.uri.toString()) == key }?.uri

    private fun grant(invoke: Invoke, action: (String) -> Unit) {
        grants.execute {
            try {
                action(invoke.getArgs().getString("key"))
                invoke.resolve(JSObject())
            } catch (_: Exception) {
                invoke.reject("document_unavailable")
            }
        }
    }

    fun retain(invoke: Invoke) = grant(invoke) { key ->
        if (persisted(key) == null) {
            val uri = synchronized(picked) { checkNotNull(picked[key]) }
            resolver.takePersistableUriPermission(uri, READ)
            check(persisted(key) == uri)
        }
    }

    fun release(invoke: Invoke) = grant(invoke) { key ->
        persisted(key)?.let { resolver.releasePersistableUriPermission(it, READ) }
        synchronized(picked) { picked.remove(key) }
    }

    fun read(invoke: Invoke) {
        documents.execute {
            try {
                val args = invoke.getArgs()
                val key = args.getString("key")
                val receipt = args.getString("receipt")
                require(receipt.matches(Regex("[0-9]+-[0-9]+")))
                val uri = checkNotNull(persisted(key))
                // Rust owns the temporary file. Opening without MODE_CREATE prevents a
                // delayed provider response from recreating a cancelled request.
                val scratch = File(activity.cacheDir, "catalog-$receipt.tmp")
                checkNotNull(resolver.openInputStream(uri)).use { input ->
                    val file = ParcelFileDescriptor.open(scratch, ParcelFileDescriptor.MODE_WRITE_ONLY)
                    ParcelFileDescriptor.AutoCloseOutputStream(file).use { copyDocument(input, it) }
                }
                invoke.resolve(JSObject())
            } catch (_: Exception) {
                invoke.reject("document_unavailable")
            }
        }
    }
}
