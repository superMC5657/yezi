package com.yezi.mobile

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.provider.Settings
import android.system.ErrnoException
import android.system.OsConstants
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

internal const val PER_SOURCE_INSTALL_API = 26
internal fun installScope(enabled: Boolean, sdk: Int) = when {
    !enabled -> "unsupported"
    sdk < PER_SOURCE_INSTALL_API -> "global"
    else -> "source"
}

internal fun globalInstallAllowed(value: String?): Boolean = when (value) {
    "0" -> false
    "1" -> true
    else -> error("permission_unavailable")
}

// Android 7 can leave a sealed session pending after the unknown-sources dialog is dismissed.
@Suppress("DEPRECATION")
internal fun Context.installAllowed() = BuildConfig.YEZI_INSTALL && if (Build.VERSION.SDK_INT >= PER_SOURCE_INSTALL_API) {
    packageManager.canRequestPackageInstalls()
} else {
    globalInstallAllowed(Settings.Secure.getString(contentResolver, Settings.Secure.INSTALL_NON_MARKET_APPS))
}

private fun failure(error: Exception): String = when {
    error is SecurityException -> "denied"
    error is FileNotFoundException -> "file_changed"
    error is IOException && generateSequence<Throwable>(error) { it.cause }.any {
        (it as? ErrnoException)?.errno == OsConstants.ENOSPC || it.message?.contains("ENOSPC") == true
    } -> "no_space"
    else -> "failed"
}

// Only touched by DeviceInfo's serial install worker. A process restart drops
// this set, so an interrupted write can never resume itself or be committed.
private val staged = mutableSetOf<String>()

internal class InstallSessions(private val context: Context) {
    private val installer = context.packageManager.packageInstaller
    private val inbox = InstallInbox(context)

    fun create(target: InstallTarget): JSONObject {
        val result = JSONObject()
        require(target.session < 0 && inbox.read(target.install) == null)
        if (!context.installAllowed()) return result.put("error", "permission_required")
        if (!context.observePackage(target.name).matches(target.expected)) return result.put("error", "conflict")
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(target.name)
            setSize(target.size)
            if (Build.VERSION.SDK_INT >= 31) {
                setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
            }
        }
        return try {
            val session = installer.createSession(params)
            try {
                inbox.save(target.copy(session = session), "writing")
                result.put("session_id", session)
            } catch (e: Exception) {
                installer.abandonSession(session)
                throw e
            }
        } catch (e: Exception) {
            result.put("error", failure(e))
        }
    }

    private fun stage(target: InstallTarget, session: PackageInstaller.Session): Boolean {
        val file = File(context.filesDir.canonicalFile, "yezi/apk-downloads/${target.attempt}/complete.apk")
        if (file != file.canonicalFile || !file.isFile || file.length() != target.size) return false
        return file.inputStream().use { input ->
            session.openWrite("base.apk", 0, target.size).use { out ->
                val valid = copyInstall(input, out, target.size, target.sha256)
                if (valid) session.fsync(out)
                valid
            }
        }
    }

    fun stage(target: InstallTarget): JSONObject {
        require(inbox.read(target.install) == (target to "writing") && target.install !in staged)
        val status = try {
            when {
                !context.installAllowed() -> "denied"
                !installer.openSession(target.session).use { stage(target, it) } -> "file_changed"
                else -> {
                    staged.add(target.install)
                    "staged"
                }
            }
        } catch (e: Exception) {
            failure(e)
        }
        return JSONObject().put("status", status)
    }

    fun commit(target: InstallTarget): JSONObject {
        require(inbox.read(target.install) == (target to "writing") && staged.remove(target.install))
        var submitting = false
        val status = try {
            installer.openSession(target.session).use { session ->
                when {
                    !context.installAllowed() -> "denied"
                    !context.observePackage(target.name).matches(target.expected) -> "conflict"
                    else -> {
                        val callback = Intent(context, InstallReceiver::class.java).setAction(target.install)
                        val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                        val sender = PendingIntent.getBroadcast(context, target.session, callback, flags)
                        inbox.save(target, "submitted")
                        submitting = true
                        session.commit(sender.intentSender)
                        inbox.advance(target, "submitted", "committed")
                        "submitted"
                    }
                }
            }
        } catch (e: Exception) {
            // Binder may have accepted the session even if no reply arrived.
            if (submitting && e !is SecurityException) "unknown" else failure(e)
        }
        if (status != "submitted" && status != "unknown") {
            runCatching { installer.abandonSession(target.session) }
            inbox.advance(target, if (submitting) "submitted" else "writing", status)
        }
        return JSONObject().put("status", status)
    }

    fun abandon(target: InstallTarget): JSONObject {
        val binding = inbox.read(target.install)
        if (binding == null && target.session < 0) {
            // Creation interrupted between createSession and saving its id.
            if (Build.VERSION.SDK_INT >= 26) {
                val bound = inbox.boundSessions()
                for (session in installer.mySessions) {
                    if (session.appPackageName == target.name && !session.isSealed &&
                        session.sessionId !in bound
                    ) {
                        installer.abandonSession(session.sessionId)
                    }
                }
            }
        } else if (binding != null && binding.second == "writing") {
            val bound = binding.first
            val original = target.copy(expected = bound.expected)
            require(original == bound || original == bound.copy(session = -1))
            staged.remove(target.install)
            runCatching { installer.abandonSession(bound.session) }
            inbox.save(bound, "failed")
        }
        return JSONObject()
    }

    @Suppress("DEPRECATION")
    fun query(target: InstallTarget): JSONObject {
        val result = JSONObject().apply {
            put("attempt_id", target.attempt)
            put("install_id", target.install)
            put("session_id", target.session)
            put("package_name", target.name)
            put("status", "unknown")
        }
        val (bound, status) = inbox.read(target.install) ?: return result
        // Recovery may only have the original 06 identifiers. The expected
        // prior version is an authorization constraint on create/commit.
        if (bound != target.copy(expected = bound.expected)) return result
        when {
            status == "writing" -> {
                // Core excludes ongoing submissions. On this serial worker a
                // remaining write binding means commit never ran.
                abandon(target)
                return result.put("status", "failed")
            }
            awaitingCallback(status) -> {
                val info = installer.getSessionInfo(target.session)
                if (info != null && info.installerPackageName == context.packageName &&
                    info.appPackageName == target.name
                ) {
                    val sealed = if (Build.VERSION.SDK_INT >= 26) info.isSealed else null
                    val observed = liveSessionStatus(status, sealed)
                    if (observed == "failed") {
                        installer.abandonSession(target.session)
                        if (!inbox.advance(bound, status, observed)) return result
                    }
                    result.put("status", observed)
                }
            }
            else -> result.put("status", status)
        }
        val installed = runCatching {
            packageFacts(context.packageManager.getPackageInfo(target.name, signerFlags()))
        }.getOrNull()
        return result.put("installed", installed)
    }
}
