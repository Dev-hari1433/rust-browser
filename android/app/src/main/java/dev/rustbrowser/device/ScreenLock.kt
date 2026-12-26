package dev.rustbrowser.device

import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal

/** Asks for whatever opens the phone: a finger, a face, a pattern or a PIN. */
object ScreenLock {
    fun isSet(context: Context) = context.getSystemService(KeyguardManager::class.java).isDeviceSecure

    /** Android's own dialog. Returns false if this version has none, and [intent] is the way. */
    fun ask(context: Context, title: String, onOpen: () -> Unit): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return false
        BiometricPrompt.Builder(context)
            .setTitle(title)
            .setAllowedAuthenticators(Authenticators.BIOMETRIC_WEAK or Authenticators.DEVICE_CREDENTIAL)
            .build()
            .authenticate(
                CancellationSignal(), context.mainExecutor,
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult?) = onOpen()
                },
            )
        return true
    }

    /** Null once the user has removed the lock, which leaves nothing to ask for. */
    @Suppress("DEPRECATION") // Its replacement starts with Android 11.
    fun intent(context: Context, title: String): Intent? =
        context.getSystemService(KeyguardManager::class.java).createConfirmDeviceCredentialIntent(title, null)
}
