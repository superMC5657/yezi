package com.yezi.mobile

import java.io.ByteArrayOutputStream
import java.io.IOException
import org.junit.Assert.*
import org.junit.Test

class FileExportsTest {
    private val body = ByteArray(300_000) { it.toByte() }

    @Test
    fun reportsTheDigestOfTheBytesItWroteAndRefusesAnyOtherLength() {
        val out = ByteArrayOutputStream()
        val digest = copyExport(body.inputStream(), out, body.size.toLong()) { false }
        assertArrayEquals(body, out.toByteArray())
        assertTrue(digest.matches(Regex("[0-9a-f]{64}")))
        for (size in listOf(body.size - 1L, body.size + 1L)) {
            assertThrows(IllegalStateException::class.java) {
                copyExport(body.inputStream(), ByteArrayOutputStream(), size) { false }
            }
        }
    }

    @Test
    fun cancellingStopsBetweenBlocksAndIsNotAWriteFailure() {
        val out = ByteArrayOutputStream()
        var checks = 0
        val stopped = assertThrows(ExportCancelled::class.java) {
            copyExport(body.inputStream(), out, body.size.toLong()) { ++checks > 1 }
        }
        assertTrue(out.size() in 1 until body.size)
        assertEquals("cancelled", exportFailure(stopped))
        assertEquals("unwritable", exportFailure(IOException("closed")))
        assertEquals("unwritable", exportFailure(SecurityException()))
    }

    @Test
    fun neverWritesToOrRemovesADocumentThatHadContent() {
        assertEquals("occupied", exportFailure(assertThrows(ExportOccupied::class.java) { requireEmpty(12) }))
        requireEmpty(0)
        requireEmpty(null)
        for (started in listOf(false, true)) {
            assertFalse(shouldDiscard(started, existingSize = 12))
            assertTrue(shouldDiscard(started, existingSize = 0))
            assertEquals(started, shouldDiscard(started, existingSize = null))
        }
    }

    @Test
    fun stoppingASaveNeverStopsAnotherOne() {
        val id = "a".repeat(32)
        val saves = StoppedSaves()
        val first = ExportTarget(id, "a", 1, 1)
        val again = ExportTarget(id, "a", 1, 2)
        val other = ExportTarget("b".repeat(32), "b", 1, 3)
        // Stopped before the bridge saw the save, and while another file is being written.
        saves.stop(first.attempt, first.save)
        saves.stop(other.attempt, other.save)
        assertTrue(saves.has(first))
        assertTrue(saves.has(other))
        assertFalse(saves.has(again))
        saves.forget(other)
        assertTrue(saves.has(first))
        assertFalse(saves.has(other))
    }

    @Test
    fun requestsNameOneAttemptAndNeverAPath() {
        val id = "a".repeat(32)
        assertEquals(id, ExportTarget(id, "Tool Setup.exe", 1, 1).attempt)
        for ((attempt, name) in listOf("../$id" to "a", "A".repeat(32) to "a", id to "../a", id to "a\\b", id to " ")) {
            assertThrows(IllegalArgumentException::class.java) { ExportTarget(attempt, name, 1, 1) }
        }
        assertThrows(IllegalArgumentException::class.java) { ExportTarget(id, "a", 0, 1) }
    }
}
