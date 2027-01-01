package com.yezi.mobile

import android.content.pm.PackageInstaller
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.OutputStream
import java.security.MessageDigest
import org.junit.Assert.*
import org.junit.Test

class InstallTransferTest {
    @Test
    fun globalPermissionRequiresAnExplicitSystemValue() {
        assertFalse(globalInstallAllowed("0"))
        assertTrue(globalInstallAllowed("1"))
        for (value in listOf(null, "", "bad", "2", "-1")) {
            assertThrows(IllegalStateException::class.java) { globalInstallAllowed(value) }
        }
    }

    @Test
    fun permissionScopeFollowsCurrentSystem() {
        for (sdk in listOf(24, 25, 26, 36)) {
            assertEquals("unsupported", installScope(false, sdk))
            assertEquals(if (sdk < 26) "global" else "source", installScope(true, sdk))
        }
    }

    private val original = ByteArray(512 * 1024 + 43) { it.toByte() }
    private val hash = MessageDigest.getInstance("SHA-256").digest(original)
        .joinToString("") { "%02x".format(it) }
    private val target = InstallTarget("1".repeat(32), "a".repeat(32), "org.yezi.fixture", 15,
        hash, original.size.toLong())

    private fun copy(bytes: ByteArray, out: OutputStream = ByteArrayOutputStream()) =
        copyInstall(ByteArrayInputStream(bytes), out, target.size, target.sha256)

    @Test
    fun exactStagedBytes() {
        val out = ByteArrayOutputStream()
        assertTrue(copy(original, out))
        assertArrayEquals(original, out.toByteArray())
    }

    @Test
    fun rejectsReplacementTruncationAndGrowth() {
        val changed = original.clone().apply { this[lastIndex]++ }
        assertFalse(copy(changed))
        assertFalse(copy(original.copyOf(original.lastIndex)))
        assertFalse(copy(original + 0))
    }

    @Test(expected = IOException::class)
    fun failedWriteNeverYieldsAReceipt() {
        copy(original, object : OutputStream() {
            override fun write(b: Int) = throw IOException()
        })
    }

    @Test
    fun invalidAttemptCannotSelectAFile() {
        assertThrows(IllegalArgumentException::class.java) { target.copy(attempt = "../shared") }
        assertThrows(IllegalArgumentException::class.java) { target.copy(install = "") }
        assertThrows(IllegalArgumentException::class.java) { target.copy(size = -1) }
        assertThrows(IllegalArgumentException::class.java) { target.copy(sha256 = "0") }
    }

    private fun callback(
        status: Int,
        previous: String = "submitted",
        id: String = target.install,
        session: Int = target.session,
        name: String? = target.name,
        verificationFailed: Boolean = false
    ) = target.callback(previous, id, session, name, status, verificationFailed)

    @Test
    fun ignoresUnrelatedCallbacks() {
        val success = PackageInstaller.STATUS_SUCCESS
        assertNull(callback(success, previous = "writing"))
        assertNull(callback(success, id = "f".repeat(32)))
        assertNull(callback(success, name = "org.yezi.other"))
        assertNull(callback(success, session = 6))
        assertNull(callback(Int.MIN_VALUE))
    }

    @Test
    fun pendingIsDeliveredOnceAndTerminalIsFinal() {
        val pending = PackageInstaller.STATUS_PENDING_USER_ACTION
        assertEquals("pending", callback(pending, name = null))
        assertNull(callback(pending, previous = "pending"))
        assertEquals("success", callback(PackageInstaller.STATUS_SUCCESS, previous = "pending"))
        assertNull(callback(PackageInstaller.STATUS_FAILURE_ABORTED, previous = "success"))
        assertNull(callback(PackageInstaller.STATUS_SUCCESS, previous = "cancelled"))
        assertNull(callback(pending, previous = "failed"))
    }

    @Test
    fun interruptedCommitRequiresSealingOrAnAcknowledgement() {
        assertEquals("unknown", liveSessionStatus("submitted", null))
        assertEquals("failed", liveSessionStatus("submitted", false))
        assertEquals("submitted", liveSessionStatus("submitted", true))
        assertEquals("submitted", liveSessionStatus("committed", null))
        assertEquals("pending", liveSessionStatus("pending", null))
        assertEquals("pending", callback(PackageInstaller.STATUS_PENDING_USER_ACTION, "committed"))
        assertEquals("success", callback(PackageInstaller.STATUS_SUCCESS, "committed"))
    }

    @Test
    fun callbacksAndCommitReturnSerializeAcrossInboxInstances() {
        for (status in listOf(PackageInstaller.STATUS_PENDING_USER_ACTION, PackageInstaller.STATUS_SUCCESS)) {
            val expected = if (status == PackageInstaller.STATUS_SUCCESS) "success" else "pending"
            var stored = "submitted"
            fun inbox() = object : InstallReceipts() {
                override fun read(id: String) = target to stored
                override fun save(target: InstallTarget, status: String) { stored = status }
            }
            val receiver = inbox()
            val worker = inbox()
            val entered = java.util.concurrent.CountDownLatch(1)
            val returning = java.util.concurrent.CountDownLatch(1)
            val ack = java.util.concurrent.FutureTask {
                check(entered.await(5, java.util.concurrent.TimeUnit.SECONDS))
                returning.countDown()
                worker.advance(target, "submitted", "committed")
            }
            Thread(ack).start()
            assertNotNull(receiver.update(target.install) { _, previous ->
                entered.countDown()
                assertTrue(returning.await(5, java.util.concurrent.TimeUnit.SECONDS))
                callback(status, previous)
            })
            assertFalse(ack.get(5, java.util.concurrent.TimeUnit.SECONDS))
            assertEquals(expected, stored)
            assertNull(receiver.update(target.install) { _, previous -> callback(status, previous) })

            stored = "submitted"
            assertTrue(worker.advance(target, "submitted", "committed"))
            assertNotNull(receiver.update(target.install) { _, previous -> callback(status, previous) })
            assertEquals(expected, stored)
        }
    }

    @Test
    fun mapsSystemFailures() {
        assertEquals("cancelled", callback(PackageInstaller.STATUS_FAILURE_ABORTED))
        assertEquals("denied", callback(PackageInstaller.STATUS_FAILURE_ABORTED, verificationFailed = true))
        assertEquals("denied", callback(PackageInstaller.STATUS_FAILURE_BLOCKED))
        assertEquals("conflict", callback(PackageInstaller.STATUS_FAILURE_CONFLICT))
        assertEquals("no_space", callback(PackageInstaller.STATUS_FAILURE_STORAGE))
        assertEquals("failed", callback(PackageInstaller.STATUS_FAILURE_INCOMPATIBLE))
        assertEquals("failed", callback(PackageInstaller.STATUS_FAILURE_INVALID))
        assertEquals("failed", callback(PackageInstaller.STATUS_FAILURE_TIMEOUT))
    }
}
