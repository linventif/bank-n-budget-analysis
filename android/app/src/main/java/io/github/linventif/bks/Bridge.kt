package io.github.linventif.bks

import android.webkit.WebView
import androidx.core.graphics.toColorInt
import androidx.lifecycle.lifecycleScope
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

/**
 * Native functions offered to the site as `window.BksNative` (web side: web/src/native.ts). JSON messages:
 * `{id, method, params}` → `{id, result}` or `{id, error}`. Only the pages of the chosen server receive it.
 */
class Bridge(private val activity: MainActivity) {
    fun attach(web: WebView, origin: String) {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) return
        WebViewCompat.removeWebMessageListener(web, NAME)
        WebViewCompat.addWebMessageListener(web, NAME, setOf(origin)) { _, message, _, isMainFrame, reply ->
            if (!isMainFrame) return@addWebMessageListener
            val call = JSONObject(message.data ?: return@addWebMessageListener)
            activity.lifecycleScope.launch {
                val answer = JSONObject().put("id", call.getInt("id"))
                try {
                    answer.put("result", handle(call.getString("method"), call.optJSONObject("params") ?: JSONObject()))
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    answer.put("error", e.message ?: "Erreur de l’application")
                }
                reply.postMessage(answer.toString())
            }
        }
    }

    private suspend fun handle(method: String, params: JSONObject): JSONObject {
        when (method) {
            "app.status" -> return status()
            "bars.set" -> activity.paintBars(params.getString("top").toColorInt(), params.getString("bottom").toColorInt())
            "lock.set" -> {
                activity.setLock(params.getBoolean("enabled"))
                return status()
            }
            "server.change" -> activity.showSetup("")
            "update.check" -> return JSONObject().put("version", Updater.newer()?.name ?: JSONObject.NULL)
            "update.install" -> Updater.newer()?.let { Updater.install(activity, it) }
            "update.allow" -> Updater.openPermission(activity)
            else -> throw IllegalArgumentException("Fonction inconnue : mets l’application à jour")
        }
        return JSONObject()
    }

    private fun status() = JSONObject()
        .put("version", BuildConfig.VERSION_NAME)
        .put("lockAvailable", activity.lock.available)
        .put("lock", activity.lock.enabled)
        .put("updatesNeedPermission", Updater.needsPermission(activity))

    private companion object {
        const val NAME = "BksNative"
    }
}
