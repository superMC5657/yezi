package com.yezi.mobile

import java.io.ByteArrayOutputStream
import org.junit.Assert.*
import org.junit.Test

class CatalogDocumentsTest {
    @Test
    fun handlesAreStableOpaqueAndCaseSensitive() {
        val handle = catalogDocumentKey("content://private/One")
        assertTrue(handle.matches(Regex("document:[0-9a-f]{64}")))
        assertEquals(handle, catalogDocumentKey("content://private/One"))
        assertNotEquals(handle, catalogDocumentKey("content://private/one"))
    }

    @Test
    fun refusesOversizedDocumentsWithoutTruncatingThemIntoSuccessfulImports() {
        val output = ByteArrayOutputStream()
        copyDocument("[]".byteInputStream(), output, 2)
        assertEquals("[]", output.toString())
        assertThrows(IllegalArgumentException::class.java) {
            copyDocument("[]+".byteInputStream(), ByteArrayOutputStream(), 2)
        }
    }
}
