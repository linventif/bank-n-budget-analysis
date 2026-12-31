package io.github.linventif.bks

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AddressTest {
    private fun url(text: String) = Address.parse(text)?.url

    @Test
    fun readsWhatPeopleTypeOrPaste() {
        assertEquals("https://bks.example.com/", url("bks.example.com"))
        assertEquals("https://bks.example.com/", url("  BKS.Example.com/ \n"))
        assertEquals("https://bks.example.com:8443/", url("bks.example.com:8443"))
        assertEquals("https://bks.example.com/", url("https://bks.example.com:443"))
        assertEquals(Address("https://bks.example.com", "/enroll#t=ab12"), Address.parse("https://bks.example.com/enroll#t=ab12"))
        assertEquals("https://bks.example.com/operations?month=2026-11", url("https://bks.example.com/operations?month=2026-11"))
    }

    @Test
    fun refusesUnencryptedOrMisleadingAddresses() {
        for (text in listOf(
            "", "bks", "deux mots.fr", "http://bks.example.com", "ftp://bks.example.com", "javascript:alert(1)", "javascript://bks.example.com",
            "file:///sdcard/a.html", "https://", "https://bks.example.com@evil.example", "https://bks.example.com\\@evil.example",
        )) {
            assertNull(text, Address.parse(text))
        }
    }

    @Test
    fun acceptsALocalServerInDevelopmentOnly() {
        assertNull(Address.parse("http://localhost:19889"))
        assertEquals("http://localhost:19889/", Address.parse("http://localhost:19889", allowLocal = true)?.url)
        assertNull(Address.parse("http://192.0.2.10", allowLocal = true))
    }

    @Test
    fun anotherSiteNeverHasTheSameOrigin() {
        val mine = Address.parse("bks.example.com")?.origin
        for (text in listOf("https://bks.example.com.evil.example/", "https://evil.example/bks.example.com", "https://bks.example.com:8443/")) {
            assertEquals(false, Address.parse(text)?.origin == mine)
        }
    }
}
