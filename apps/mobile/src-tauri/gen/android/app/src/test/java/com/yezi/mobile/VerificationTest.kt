package com.yezi.mobile

import org.junit.Assert.*
import org.junit.Test

class VerificationTest {
    @Test
    fun onlyShortUserCodesReachTheClipboard() {
        assertTrue(validUserCode("DEMO-CODE"))
        assertTrue(validUserCode("TEST-0123"))
        for (value in listOf("", "x".repeat(40), "DEMO-CODE\n", "TEST-123", "https://github.com")) {
            assertFalse(validUserCode(value))
        }
    }

    @Test
    fun verificationNeedsForegroundAndAWorkingHandler() {
        var calls = 0
        assertFalse(runVerification(false) { calls++ })
        assertFalse(runVerification(true) { throw SecurityException() })
        assertFalse(runVerification(true) { throw IllegalStateException() })
        assertTrue(runVerification(true) { calls++ })
        assertEquals(1, calls)
    }
}
