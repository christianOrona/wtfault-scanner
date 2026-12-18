package com.wtfault.scanner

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

/**
 * Keeps the app running while an adapter is linked, by being a foreground
 * service with a notification that says so.
 *
 * Without it Android freezes the app within a minute of it leaving the screen:
 * switching to a map, or the phone locking, stopped the readings mid-drive. On
 * 2026-12-16 a 71-minute drive lost 38 minutes this way, in three gaps that
 * each began just after the app left the screen and ended when it came back,
 * and the adapter dropped the Bluetooth link during the longest two. The
 * service does no work itself. Its only job is to stop the freeze, so the core
 * and the reader thread in [BluetoothClassicPlugin] keep going.
 */
class LinkService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                notification(),
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
                } else {
                    0
                },
            )
        } catch (e: Exception) {
            // Refused (started from the background on Android 12+, or a
            // permission missing). Reading still works while the app is on
            // screen, so this must never take the link down with it.
            Log.w(TAG, "could not stay in the foreground: ${e.message}")
            stopSelf()
        }
        // If Android kills the process anyway, the link is gone with it, so
        // there is nothing to come back for.
        return START_NOT_STICKY
    }

    private fun notification(): Notification {
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, "Connected adapter", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "Shown while the app is reading a vehicle, so readings carry on in the background."
                    setShowBadge(false)
                },
            )
        }
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_car_gauge)
            .setContentTitle("Connected to your vehicle")
            .setContentText("Readings carry on while you use other apps.")
            .setContentIntent(open)
            .setOngoing(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    companion object {
        private const val TAG = "LinkService"
        private const val CHANNEL = "adapter_link"
        private const val NOTIFICATION_ID = 4202

        /** Start or stop the service so it runs exactly while [linked]. */
        fun update(context: Context, linked: Boolean) {
            val intent = Intent(context, LinkService::class.java)
            try {
                if (linked) {
                    androidx.core.content.ContextCompat.startForegroundService(context, intent)
                } else {
                    context.stopService(intent)
                }
            } catch (e: Exception) {
                Log.w(TAG, "could not ${if (linked) "start" else "stop"}: ${e.message}")
            }
        }
    }
}
