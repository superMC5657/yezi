package com.yezi.mobile

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import org.json.JSONObject
import java.io.File

internal fun JSONObject.installTarget() = InstallTarget(
    getString("attemptId"), getString("installId"), getString("packageName"),
    optInt("sessionId", -1), getString("sha256"), getLong("size")
)

// A manifest receiver may run before the WebView or even the Rust runtime.
// Each operation keeps its own receipt so reads need no destructive drain.
internal class InstallInbox(context: Context) {
    private val dir = File(context.filesDir, "yezi/install-inbox")
    private val legacy by lazy { context.getSharedPreferences("install-inbox", Context.MODE_PRIVATE) }

    private companion object {
        val lock = Any()
        val validId = Regex("[0-9a-f]{32}")
    }

    fun read(id: String): Pair<InstallTarget, String>? = synchronized(lock) {
        if (!validId.matches(id)) return null
        val file = File(dir, "$id.json")
        val json = JSONObject(if (file.exists()) file.readText() else legacy.getString(id, null) ?: return null)
        val target = json.installTarget()
        require(target.install == id)
        target to json.getString("status")
    }

    fun boundSessions(): Set<Int> = synchronized(lock) {
        val ids = dir.listFiles().orEmpty().filter { it.extension == "json" }.map { it.nameWithoutExtension }
        (legacy.all.keys + ids).mapNotNull { read(it)?.first?.session }.toSet()
    }

    // The receiver and install worker can race the return from commit().
    fun advance(target: InstallTarget, from: String, to: String): Boolean = synchronized(lock) {
        if (read(target.install) != (target to from)) return false
        save(target, to)
        true
    }

    fun save(target: InstallTarget, status: String) = synchronized(lock) {
        val json = JSONObject().apply {
            put("attemptId", target.attempt)
            put("installId", target.install)
            put("packageName", target.name)
            put("sessionId", target.session)
            put("sha256", target.sha256)
            put("size", target.size)
            put("status", status)
        }
        check(dir.mkdirs() || dir.isDirectory)
        val tmp = File(dir, "${target.install}.tmp")
        try {
            tmp.outputStream().use {
                it.write(json.toString().toByteArray())
                it.fd.sync()
            }
            check(tmp.renameTo(File(dir, "${target.install}.json")))
        } finally {
            tmp.delete()
        }
    }
}

class InstallReceiver : BroadcastReceiver() {
    @Suppress("DEPRECATION")
    override fun onReceive(context: Context, intent: Intent) {
        if (!BuildConfig.YEZI_INSTALL) return
        val id = intent.action ?: return
        // The non-exported, explicit PendingIntent has a fixed action. Android
        // supplies the extras, including the session id, on every delivery.
        val inbox = InstallInbox(context)
        val (target, previous) = runCatching { inbox.read(id) }.getOrNull() ?: return
        val status = target.callback(
            previous, id, intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1),
            intent.getStringExtra(PackageInstaller.EXTRA_PACKAGE_NAME),
            intent.getIntExtra(PackageInstaller.EXTRA_STATUS, Int.MIN_VALUE),
            intent.hasExtra("android.content.pm.extra.DEVELOPER_VERIFICATION_FAILURE_REASON")
        ) ?: return
        if (status != "pending") {
            runCatching { inbox.advance(target, previous, status) }
            return
        }
        val confirm = if (Build.VERSION.SDK_INT >= 33) {
            intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
        } else {
            intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
        }
        if (confirm == null ||
            confirm.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, target.session) != target.session
        ) return
        try {
            if (!inbox.advance(target, previous, status)) return
            checkNotNull(MainActivity.resumed).startActivity(confirm)
        } catch (_: Exception) {
            // No background launch and no automatic re-prompt on resume.
            runCatching {
                context.packageManager.packageInstaller.abandonSession(target.session)
                inbox.advance(target, "pending", "cancelled")
            }
        }
    }
}
