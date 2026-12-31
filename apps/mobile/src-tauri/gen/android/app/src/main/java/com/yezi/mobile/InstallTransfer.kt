package com.yezi.mobile

import android.content.pm.PackageInstaller
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest

// Compare exactly the bytes written to Session.openWrite. Never authorize a
// second open of the file using an earlier read of the same path.
internal fun copyInstall(input: InputStream, out: OutputStream, size: Long, expected: String): Boolean {
    val digest = MessageDigest.getInstance("SHA-256")
    val buffer = ByteArray(128 * 1024)
    var left = size
    while (left > 0) {
        val n = input.read(buffer, 0, minOf(buffer.size.toLong(), left).toInt())
        if (n <= 0) return false
        out.write(buffer, 0, n)
        digest.update(buffer, 0, n)
        left -= n
    }
    return size > 0 && input.read() == -1 &&
        digest.digest().joinToString("") { "%02x".format(it) } == expected
}

internal data class InstallTarget(
    val attempt: String,
    val install: String,
    val name: String,
    val session: Int,
    val sha256: String,
    val size: Long,
    val expected: PackageIdentity? = null
) {
    init {
        val id = Regex("[0-9a-f]{32}")
        require(id.matches(attempt) && id.matches(install))
        require(name.isNotBlank() && session >= -1)
        require(sha256.matches(Regex("[0-9a-f]{64}")) && size > 0)
    }

    fun callback(
        previous: String,
        action: String?,
        sessionId: Int,
        packageName: String?,
        status: Int,
        verificationFailed: Boolean
    ): String? {
        if (!awaitingCallback(previous)) return null
        if (action != install || session != sessionId || session < 0) return null
        if (packageName != null && packageName != name) return null
        return when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> if (previous != "pending") "pending" else null
            PackageInstaller.STATUS_SUCCESS -> "success"
            PackageInstaller.STATUS_FAILURE_ABORTED -> if (verificationFailed) "denied" else "cancelled"
            PackageInstaller.STATUS_FAILURE_BLOCKED -> "denied"
            PackageInstaller.STATUS_FAILURE_CONFLICT -> "conflict"
            PackageInstaller.STATUS_FAILURE_STORAGE -> "no_space"
            PackageInstaller.STATUS_FAILURE, PackageInstaller.STATUS_FAILURE_INVALID,
            PackageInstaller.STATUS_FAILURE_INCOMPATIBLE, PackageInstaller.STATUS_FAILURE_TIMEOUT -> "failed"
            else -> null
        }
    }
}

internal fun awaitingCallback(status: String) =
    status == "submitted" || status == "committed" || status == "pending"

// The worker and manifest receiver open separate handles to the same private files.
internal abstract class InstallReceipts {
    protected companion object {
        val lock = Any()
    }

    abstract fun read(id: String): Pair<InstallTarget, String>?
    abstract fun save(target: InstallTarget, status: String)

    fun update(
        id: String, transition: (InstallTarget, String) -> String?
    ): Pair<InstallTarget, String>? = synchronized(lock) {
        val (target, previous) = read(id) ?: return null
        val next = transition(target, previous) ?: return null
        save(target, next)
        target to next
    }

    fun advance(target: InstallTarget, from: String, to: String): Boolean =
        update(target.install) { bound, previous ->
            if (bound == target && previous == from) to else null
        } != null
}

// API 24–25 cannot report sealing. Intent to submit alone proves nothing.
internal fun liveSessionStatus(receipt: String, sealed: Boolean?): String = when {
    receipt == "pending" -> "pending"
    receipt == "committed" || sealed == true -> "submitted"
    sealed == false -> "failed"
    else -> "unknown"
}
