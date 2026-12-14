package com.exponential.app.data.phonerunner

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.exponential.app.MainActivity
import com.exponential.app.R
import dagger.hilt.android.AndroidEntryPoint
import javax.inject.Inject

/**
 * #EXP-2746 (phone-runner.json BACKGROUND): the `dataSync` foreground service
 * that holds [PhoneRunnerHost] while `copy.run` is on, so the phone keeps
 * running its sessions with the app in the background. Its ongoing
 * notification reads `copy.notification` and opens the app. Android 15's
 * daily dataSync budget ending ([onTimeout]) stops it; the next time the app
 * comes to the front starts it again ([sync]).
 */
@AndroidEntryPoint
class PhoneRunnerService : Service() {
    @Inject lateinit var host: PhoneRunnerHost

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val manager = getSystemService(NotificationManager::class.java)
        manager?.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, PhoneRunnerCopy.SECTION, NotificationManager.IMPORTANCE_LOW),
        )
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_notification)
            .setContentTitle(PhoneRunnerCopy.NOTIFICATION)
            .setContentIntent(open)
            .setOngoing(true)
            .setSilent(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .build()
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                notification,
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0,
            )
        } catch (t: Throwable) {
            // Refused (started from the background, the daily budget spent):
            // nothing runs until the app is in front again.
            Log.w(TAG, "foreground start refused", t)
            stopSelf()
            return START_NOT_STICKY
        }
        // A start that raced the switch turning off owed Android its
        // startForeground (above); it ends here.
        if (!host.settings.limits.value.enabled) {
            stopSelf()
            return START_NOT_STICKY
        }
        host.start()
        return START_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.i(TAG, "dataSync budget spent: stopping")
        stopSelf()
    }

    override fun onDestroy() {
        host.stop()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "PhoneRunnerService"
        private const val CHANNEL_ID = "phone_runner"
        private const val NOTIFICATION_ID = 6902

        /** Starts the service while the switch is on, stops it when off (call with the app in front). */
        fun sync(context: Context, enabled: Boolean) {
            val app = context.applicationContext
            val intent = Intent(app, PhoneRunnerService::class.java)
            if (enabled) {
                runCatching { ContextCompat.startForegroundService(app, intent) }
                    .onFailure { Log.w(TAG, "start refused: ${it.message}") }
            } else {
                runCatching { app.stopService(intent) }
            }
        }
    }
}
