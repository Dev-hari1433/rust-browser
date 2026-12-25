package dev.rustbrowser.device

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Process
import dev.rustbrowser.MainActivity

/**
 * Ends every process of the app and starts it again.
 *
 * The engine can only start once in a process, so after it was lost, nothing less helps:
 * leaving the app and coming back would show the same process.
 */
class RestartActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val own = Process.myPid()
        // Only ever lists processes of this app.
        getSystemService(ActivityManager::class.java).runningAppProcesses.orEmpty()
            .filter { it.pid != own && it.uid == Process.myUid() }
            .forEach { Process.killProcess(it.pid) }
        startActivity(
            Intent(this, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
        )
        finish()
        Runtime.getRuntime().exit(0)
    }

    companion object {
        fun restart(context: Context) = context.startActivity(
            Intent(context, RestartActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }
}
