package io.github.linventif.bks

import android.content.Context
import android.os.SystemClock
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_WEAK
import androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import androidx.biometric.BiometricPrompt
import androidx.core.content.edit

/**
 * Hides the accounts behind the fingerprint, face or code of the phone. On by default, as soon as the phone has one.
 * The server does not know about it: the session itself is protected by the passkey.
 */
class Lock(private val context: Context) {
    private val prefs = context.getSharedPreferences("lock", Context.MODE_PRIVATE)

    val available get() = BiometricManager.from(context).canAuthenticate(METHODS) == BiometricManager.BIOMETRIC_SUCCESS

    var enabled: Boolean
        get() = prefs.getBoolean("enabled", true) && available
        // Written at once: Android may close the app right after.
        set(value) = prefs.edit(commit = true) { putBoolean("enabled", value) }

    val closed get() = enabled && !open

    fun unlock() {
        open = true
    }

    /** The app leaves the screen. Coming back soon, from the bank for instance, does not ask again. */
    fun leave() {
        leftAt = SystemClock.elapsedRealtime()
    }

    fun comeBack() {
        if (SystemClock.elapsedRealtime() - leftAt > GRACE_MS) open = false
    }

    fun prompt() = BiometricPrompt.PromptInfo.Builder()
        .setTitle(context.getString(R.string.locked_title))
        .setAllowedAuthenticators(METHODS)
        .build()

    companion object {
        private const val METHODS = BIOMETRIC_WEAK or DEVICE_CREDENTIAL
        private const val GRACE_MS = 60_000L

        // Kept as long as the process: rotating the phone or switching to dark mode does not lock.
        private var open = false
        private var leftAt = 0L
    }
}
