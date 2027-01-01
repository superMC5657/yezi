package com.yezi.mobile

import java.io.ByteArrayOutputStream
import org.junit.Assert.*
import org.junit.Test

class CatalogDocumentsTest {
    @Test
    fun rejectedDraftCanRetryWithoutRepickingButRemovingTheSourceForgetsIt() {
        val uri = "content://fixture/document/one"
        val key = catalogDocumentKey(uri)
        val held = mutableMapOf<String, String>()
        val selections = CatalogGrants<String>(
            held::get,
            { held[catalogDocumentKey(it)] = it },
            { held.remove(catalogDocumentKey(it)) },
        )
        selections.remember(key, uri)
        selections.retain(key)
        assertEquals(uri, held[key])
        selections.release(key, rollback = true)
        assertTrue(held.isEmpty())
        selections.retain(key)
        assertEquals(uri, held[key])
        selections.release(key, rollback = false)
        assertTrue(held.isEmpty())
        assertThrows(IllegalStateException::class.java) { selections.retain(key) }
    }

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
