package com.yezi.mobile

import org.junit.Assert.*
import org.junit.Test

class SharedContentTest {
    @Test
    fun onlyWebPagesLeaveTheApp() {
        for (url in listOf("https://example.org", "http://example.org/a?b#c", "https://example.org/a@b")) {
            assertTrue(url, isWebLink(url))
        }
        for (url in listOf(
            "market://details?id=a", "intent://a#Intent;end", "file:///data/a", "content://a/b", "javascript:alert(1)",
            "tel:1", "https://", "https://user:pass@example.org", "https://example.org/a b", " https://example.org",
        )) {
            assertFalse(url, isWebLink(url))
        }
    }

    @Test
    fun copiedImagesAreNamedByTheShell() {
        assertTrue(isCopiedImage("12.png"))
        for (name in listOf("../12.png", "12.svg", "a.png", "")) assertFalse(isCopiedImage(name))
    }
}
