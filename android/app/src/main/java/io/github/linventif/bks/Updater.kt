package io.github.linventif.bks

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

private const val TAG = "BksUpdate"

/**
 * Updates the app from the GitHub releases of the project (built and signed by CI). The interface comes from the
 * server and follows it without passing through here.
 *
 * From Android 12 on, installation is silent once the person allowed the app to "install unknown apps". Otherwise the
 * site shows a button, and Android asks for a confirmation. In both cases Android refuses an APK that is not signed
 * with the same key as the installed one.
 */
object Updater {
    class Release(val code: Int, val name: String, val sha256: String)

    private val online = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()

    fun schedule(context: Context) {
        WorkManager.getInstance(context).enqueueUniquePeriodicWork(
            "update",
            ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<UpdateWorker>(12, TimeUnit.HOURS).setConstraints(online).build(),
        )
    }

    /** Shortly after the person left the app: the right time to replace it. */
    fun checkSoon(context: Context) {
        WorkManager.getInstance(context).enqueueUniqueWork(
            "update-soon",
            ExistingWorkPolicy.REPLACE,
            OneTimeWorkRequestBuilder<UpdateWorker>().setInitialDelay(1, TimeUnit.MINUTES).setConstraints(online).build(),
        )
    }

    fun silent(context: Context) = Build.VERSION.SDK_INT >= 31 && context.packageManager.canRequestPackageInstalls()

    /** True if only the agreement of the person is missing for silent updates. */
    fun needsPermission(context: Context) = Build.VERSION.SDK_INT >= 31 && !silent(context)

    fun openPermission(context: Context) = context.startActivity(
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:${context.packageName}".toUri()),
    )

    /** The published version if it is newer than this one. */
    suspend fun newer(): Release? = withContext(Dispatchers.IO) {
        val connection = open("${BuildConfig.RELEASES_URL}/latest/download/version.json")
        try {
            if (connection.responseCode != 200) return@withContext null
            val json = JSONObject(connection.inputStream.bufferedReader().readText())
            Release(json.getInt("versionCode"), json.getString("versionName"), json.getString("sha256"))
                .takeIf { it.code > BuildConfig.VERSION_CODE }
        } catch (e: JSONException) {
            throw IOException("Réponse illisible", e)
        } finally {
            connection.disconnect()
        }
    }

    suspend fun install(context: Context, release: Release) = withContext(Dispatchers.IO) {
        val apk = File(context.cacheDir, "update.apk")
        if (!apk.exists() || digest(apk) != release.sha256) {
            download("${BuildConfig.RELEASES_URL}/download/android-v${release.code}/bks.apk", apk)
            if (digest(apk) != release.sha256) {
                apk.delete()
                throw IOException("Téléchargement incomplet : réessaie")
            }
        }
        commit(context.applicationContext, apk)
    }

    fun clean(context: Context) = File(context.cacheDir, "update.apk").delete()

    private fun download(url: String, target: File) {
        val connection = open(url)
        try {
            if (connection.responseCode != 200) throw IOException("Téléchargement impossible (${connection.responseCode})")
            connection.inputStream.use { input -> target.outputStream().use { input.copyTo(it) } }
        } finally {
            connection.disconnect()
        }
    }

    private fun open(url: String) = (URL(url).openConnection() as HttpURLConnection).apply {
        connectTimeout = 15_000
        readTimeout = 30_000
        useCaches = false
    }

    private fun digest(file: File): String {
        val sha = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(buffer)
                if (n < 0) break
                sha.update(buffer, 0, n)
            }
        }
        return sha.digest().joinToString("") { "%02x".format(it) }
    }

    private fun commit(context: Context, apk: File) {
        val installer = context.packageManager.packageInstaller
        installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        if (Build.VERSION.SDK_INT >= 31) {
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            session.openWrite("bks.apk", 0, apk.length()).use { out ->
                apk.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
            // MUTABLE: the system adds the result of the installation to it.
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            val result = PendingIntent.getBroadcast(context, id, Intent(context, InstallReceiver::class.java), flags)
            session.commit(result.intentSender)
        }
    }
}

/** Background updates: only silent ones, and never while someone is using the app, which Android would close. */
class UpdateWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        try {
            val release = Updater.newer()
            when {
                release == null -> Updater.clean(applicationContext)
                Updater.silent(applicationContext) && !MainActivity.inUse -> {
                    Log.i(TAG, "installing version ${release.name}")
                    Updater.install(applicationContext, release)
                }
            }
            return Result.success()
        } catch (e: IOException) {
            Log.w(TAG, "update failed: ${e.message}")
            return if (runAttemptCount < 3) Result.retry() else Result.failure()
        }
    }
}

/** Result of the installation. After a success, Android has already replaced and closed the app. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_SUCCESS -> Unit
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java) ?: return
                // From the background, Android would block this window; the site offers the update next time.
                if (MainActivity.inUse) context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            else -> Log.w(TAG, "installation refused ($status): ${intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)}")
        }
    }
}
