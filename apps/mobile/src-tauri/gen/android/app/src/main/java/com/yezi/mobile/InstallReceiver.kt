package com.yezi.mobile

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import org.json.JSONObject

internal fun JSONObject.installTarget() = InstallTarget(
    getString("attemptId"), getString("installId"), getString("packageName"),
    optInt("sessionId", -1), getString("sha256"), getLong("size")
)

// A manifest receiver may run before the WebView or even the Rust runtime.
// Each operation keeps its own receipt so reads need no destructive drain.
internal class InstallInbox(context: Context) {
    private val prefs = context.getSharedPreferences("install-inbox", Context.MODE_PRIVATE)

    fun read(id: String): Pair<InstallTarget, String>? {
        val json = JSONObject(prefs.getString(id, null) ?: return null)
        val target = json.installTarget()
        require(target.install == id)
        return target to json.getString("status")
    }

    fun boundSessions(): Set<Int> = prefs.all.keys.mapNotNull { read(it)?.first?.session }.toSet()

    fun save(target: InstallTarget, status: String) {
        val json = JSONObject().apply {
            put("attemptId", target.attempt)
            put("installId", target.install)
            put("packageName", target.name)
            put("sessionId", target.session)
            put("sha256", target.sha256)
            put("size", target.size)
            put("status", status)
        }
        check(prefs.edit().putString(target.install, json.toString()).commit())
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
        val (target, previous) = inbox.read(id) ?: return
        val status = target.callback(
            previous, id, intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1),
            intent.getStringExtra(PackageInstaller.EXTRA_PACKAGE_NAME),
            intent.getIntExtra(PackageInstaller.EXTRA_STATUS, Int.MIN_VALUE),
            intent.hasExtra("android.content.pm.extra.DEVELOPER_VERIFICATION_FAILURE_REASON")
        ) ?: return
        if (status != "pending") {
            runCatching { inbox.save(target, status) }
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
            inbox.save(target, status)
            checkNotNull(MainActivity.resumed).startActivity(confirm)
        } catch (_: Exception) {
            // No background launch and no automatic re-prompt on resume.
            runCatching {
                context.packageManager.packageInstaller.abandonSession(target.session)
                inbox.save(target, "cancelled")
            }
        }
    }
}
