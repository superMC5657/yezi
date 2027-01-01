package com.yezi.mobile

import org.junit.Assert.*
import org.junit.Test

class NetworkStatusTest {
    @Test
    fun manualProxiesCanBeReportedButPacAndCredentialsNeverLeaveAndroid() {
        assertTrue(readableProxy("proxy.example", 8080, false))
        assertTrue(readableProxy("::1", 1080, false))
        assertFalse(readableProxy("localhost", 8080, true))
        for (host in listOf(null, "", " ", "user:pass@proxy", "proxy/name", "bad host")) {
            assertFalse(readableProxy(host, 8080, false))
        }
        assertFalse(readableProxy("proxy", 0, false))
        assertFalse(readableProxy("proxy", 65536, false))
    }
}
