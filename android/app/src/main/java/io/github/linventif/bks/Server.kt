package io.github.linventif.bks

import android.content.Context
import androidx.core.content.edit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

/** The bks server chosen on this phone: the only site shown in the app, everything else opens in the browser. */
class Server(context: Context) {
    private val app = context.applicationContext
    private val prefs = app.getSharedPreferences("server", Context.MODE_PRIVATE)

    var origin: String?
        get() = prefs.getString("origin", null)
        set(value) = prefs.edit { putString("origin", value) }

    fun parse(text: String) = Address.parse(text, allowLocal = BuildConfig.DEBUG)

    fun owns(url: String) = origin != null && parse(url)?.origin == origin

    enum class Check { OK, UNREACHABLE, NOT_BKS }

    /** A bks server names this app in its asset links. Without that, Android would refuse the passkeys anyway. */
    suspend fun check(origin: String): Check = withContext(Dispatchers.IO) {
        try {
            val connection = URL("$origin/.well-known/assetlinks.json").openConnection() as HttpURLConnection
            connection.connectTimeout = 10_000
            connection.readTimeout = 10_000
            connection.instanceFollowRedirects = false
            try {
                if (connection.responseCode != 200) return@withContext Check.NOT_BKS
                val links = JSONArray(connection.inputStream.bufferedReader().readText())
                val packages = List(links.length()) { links.getJSONObject(it).getJSONObject("target").optString("package_name") }
                if (app.packageName in packages) Check.OK else Check.NOT_BKS
            } finally {
                connection.disconnect()
            }
        } catch (_: JSONException) {
            Check.NOT_BKS
        } catch (_: IOException) {
            Check.UNREACHABLE
        }
    }
}
