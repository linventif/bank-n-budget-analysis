package io.github.linventif.bks

import java.net.URI
import java.net.URISyntaxException

/** A page of a bks server: `https://bks.example.com` + `/enroll#t=…`. */
data class Address(val origin: String, val page: String) {
    val url get() = origin + page

    companion object {
        /**
         * Reads what a person types or pastes: a bare host name or a complete link. `null` if it is neither, or if the
         * connection would not be encrypted. [allowLocal] also accepts http://localhost, for development.
         */
        fun parse(text: String, allowLocal: Boolean = false): Address? {
            val typed = text.trim()
            val uri = try {
                URI(if ("://" in typed) typed else "https://$typed")
            } catch (_: URISyntaxException) {
                return null
            }
            // Without a host that java.net.URI can read, or with "user@", an address can hide where it really leads.
            val host = uri.host?.lowercase() ?: return null
            if (uri.rawUserInfo != null) return null
            val scheme = uri.scheme.lowercase()
            val local = allowLocal && scheme == "http" && host == "localhost"
            if (scheme != "https" && !local) return null
            if (!local && '.' !in host) return null
            val port = if (uri.port == -1 || (scheme == "https" && uri.port == 443)) "" else ":${uri.port}"
            val page = buildString {
                append(uri.rawPath.orEmpty().ifEmpty { "/" })
                uri.rawQuery?.let { append('?').append(it) }
                uri.rawFragment?.let { append('#').append(it) }
            }
            return Address("$scheme://$host$port", page)
        }
    }
}
