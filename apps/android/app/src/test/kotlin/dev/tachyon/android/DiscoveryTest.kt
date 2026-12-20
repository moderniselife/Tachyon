package dev.tachyon.android

import dev.tachyon.android.data.Discovery
import dev.tachyon.android.data.FoundServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DiscoveryTest {
    private fun parse(s: String, host: String) = s.toByteArray().let { Discovery.parseProbeReply(it, it.size, host) }

    @Test fun aUdpAnswerBecomesAServerAtTheSenderAddress() {
        assertEquals(
            FoundServer("abc123", "Home", "http://192.168.1.20:8790"),
            parse("""{"id":"abc123","name":"Home","port":8790,"v":"1"}""", "192.168.1.20"),
        )
    }

    @Test fun anIpv6SenderGetsBracketsAndNoZone() {
        assertEquals("http://[fe80::1]:8790", Discovery.urlFor("fe80::1%wlan0", 8790))
    }

    @Test fun answersThatAreNotTachyonAreIgnored() {
        assertNull(parse("hello", "10.0.0.2"))
        assertNull(parse("""{"id":"","name":"x","port":8790}""", "10.0.0.2"))
        assertNull(parse("""{"id":"a","name":"x","port":0}""", "10.0.0.2"))
        // a Jellyfin answer has no id/port of ours
        assertNull(parse("""{"Address":"http://10.0.0.2:8096","Id":"x","Name":"jf"}""", "10.0.0.2"))
    }

    @Test fun mdnsTextRecordsGiveTheSameServer() {
        val txt = mapOf("id" to "abc123".toByteArray(), "name" to "Home".toByteArray(), "v" to "1".toByteArray())
        assertEquals(FoundServer("abc123", "Home", "http://10.0.0.5:8790"), Discovery.fromTxt("10.0.0.5", 8790, txt))
        assertNull(Discovery.fromTxt("10.0.0.5", 8790, mapOf("name" to "x".toByteArray())))
        assertEquals("Tachyon", Discovery.fromTxt("10.0.0.5", 8790, mapOf("id" to "a".toByteArray()))?.name)
    }
}
