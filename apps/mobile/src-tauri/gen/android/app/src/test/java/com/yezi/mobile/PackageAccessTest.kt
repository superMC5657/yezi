package com.yezi.mobile

import org.junit.Assert.*
import org.junit.Test

class PackageAccessTest {
    private val first = "a".repeat(64)
    private val second = "b".repeat(64)
    private val expected = PackageIdentity(9007199254740993L, listOf(first, second))

    @Test
    fun onlyExactPackageNamesAreAllowed() {
        assertTrue(validTarget("org.yezi.fixture_2"))
        for (name in listOf("org", "org.*", "org.-x", "package:org.test", "org.test/path",
                            "org.x?foo", "org.test ", "com.yezi.mobile", "com.yezi.mobile.debug")) {
            assertFalse(name, validTarget(name))
        }
    }

    @Test
    fun filteredMissNeverMeansUninstalledOrPermitsAnInitialInstall() {
        for (sdk in listOf(30, 34, 36)) {
            val restricted = missingPackage(sdk, false)
            assertEquals("unknown", restricted.status)
            assertFalse(restricted.matches(null))
            assertFalse(restricted.matches(expected))
            assertTrue(missingPackage(sdk, true).matches(null))
        }
        assertTrue(missingPackage(29, false).matches(null))
        assertFalse(missingPackage(29, false).matches(expected))
        assertFalse(PackageObservation("unknown").matches(null))
    }

    @Test
    fun staleVersionOrChangedSignerStopsHandoff() {
        val observed = PackageObservation("visible", expected)
        assertTrue(observed.matches(expected))
        assertFalse(observed.matches(null))
        assertFalse(observed.matches(expected.copy(version = 9007199254740992L)))
        assertFalse(observed.matches(expected.copy(signers = listOf(first))))
        assertFalse(observed.matches(expected.copy(signers = listOf(first, "c".repeat(64)))))
        assertFalse(PackageObservation("unknown").matches(expected))
    }

    @Test
    fun unknownOrAmbiguousIdentityIsInvalid() {
        for (signers in listOf(emptyList(), listOf(""), listOf("g".repeat(64)), listOf(first, first))) {
            assertThrows(IllegalArgumentException::class.java) { expected.copy(signers = signers) }
        }
        assertThrows(IllegalArgumentException::class.java) { expected.copy(version = 0) }
    }
}
