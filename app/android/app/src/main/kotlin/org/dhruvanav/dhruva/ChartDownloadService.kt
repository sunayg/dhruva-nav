// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.IBinder

/**
 * Run [start] (a `startForeground` call) and say so instead of crashing when
 * Android refuses it: `ForegroundServiceStartNotAllowedException` (API 31,
 * an [IllegalStateException]), [SecurityException] (a missing permission or
 * type) or any other [IllegalStateException]. A crash here would take the
 * whole process down, and with it an armed anchor watch. Returns true when
 * it started; on a refusal calls [onRefused] with a message and returns
 * false. Pure Kotlin so a plain JUnit test can run it.
 */
fun startForegroundGuarded(start: () -> Unit, onRefused: (String) -> Unit): Boolean {
    return try {
        start()
        true
    } catch (e: SecurityException) {
        onRefused("Android refused the download service: ${e.message ?: e.javaClass.simpleName}")
        false
    } catch (e: IllegalStateException) {
        onRefused("Android refused the download service: ${e.message ?: e.javaClass.simpleName}")
        false
    }
}

/**
 * Keeps the app process alive while a chart download runs (foreground
 * service type dataSync). The download itself runs in the Rust engine; this
 * only shows the notification, with Pause and Cancel. It is started by a
 * tap in the app (never from the background) and stopped by Dart when no
 * job is left. It is separate from the anchor watch's service.
 *
 * Dart sends the text with [update]; the notification's buttons and the
 * Android time out go back to Dart through [listener].
 */
class ChartDownloadService : Service() {
    companion object {
        private const val CHANNEL_ID = "chart_downloads"
        private const val NOTIFICATION_ID = 7201
        private const val ACTION_PAUSE = "org.dhruvanav.dhruva.DOWNLOAD_PAUSE"
        private const val ACTION_CANCEL = "org.dhruvanav.dhruva.DOWNLOAD_CANCEL"

        /** Set by MainActivity: (method, argument) to Dart, on the main thread. */
        @Volatile var listener: ((String, Any?) -> Unit)? = null

        @Volatile private var instance: ChartDownloadService? = null

        // What the notification shows. Kept here so an update that comes
        // before the service is up is not lost.
        @Volatile private var title = "Chart downloads"
        @Volatile private var text = "Starting"
        @Volatile private var percent = -1

        /** Guards [starting] and [stopWhenStarted]. */
        private val lock = Any()

        /**
         * A start was asked and its [onStartCommand] has not run yet: the
         * service may not have called startForeground. Stopping it now
         * would make Android crash the whole process ("did not then call
         * Service.startForeground"), and with it an armed anchor watch.
         */
        private var starting = false

        /** [stop] came while [starting]: stop once the start has run. */
        private var stopWhenStarted = false

        /** Start the service. Call only from a user action in the app. */
        fun start(context: Context, title: String) {
            this.title = title
            text = "Starting"
            percent = -1
            val intent = Intent(context, ChartDownloadService::class.java)
            synchronized(lock) {
                starting = true
                stopWhenStarted = false
            }
            try {
                // startForegroundService: API 26 (our minSdk).
                context.applicationContext.startForegroundService(intent)
            } catch (e: RuntimeException) {
                // Refused (e.g. ForegroundServiceStartNotAllowedException):
                // no service is coming, so nothing to wait for.
                synchronized(lock) { starting = false }
                throw e
            }
        }

        fun update(title: String, text: String, percent: Int) {
            this.title = title
            this.text = text
            this.percent = percent
            instance?.refresh()
        }

        /**
         * Debug builds only, for the device test: the next [onCreate] acts as
         * if Android refused `startForeground` (as
         * `ForegroundServiceStartNotAllowedException` would). Ignored in a
         * release build.
         */
        @Volatile internal var refuseNextStartForTest = false

        /**
         * Debug builds only, for the device test: told "started", "refused",
         * "stopped-when-started" (a [stop] that waited for the start) and
         * "destroyed".
         */
        @Volatile internal var testEvents: ((String) -> Unit)? = null

        /**
         * Stop the service. If its start has not run yet, it stops as soon
         * as it has gone foreground instead (see [starting]).
         */
        fun stop(context: Context) {
            synchronized(lock) {
                if (starting) {
                    stopWhenStarted = true
                    return
                }
            }
            context.applicationContext.stopService(
                Intent(context, ChartDownloadService::class.java),
            )
        }

        /** The start has run: true when a [stop] waited for it. */
        private fun startDone(): Boolean = synchronized(lock) {
            val stop = stopWhenStarted
            starting = false
            stopWhenStarted = false
            stop
        }
    }

    /** onCreate went foreground (false after a refusal). */
    private var foreground = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        // NotificationChannel: API 26.
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Chart downloads", NotificationManager.IMPORTANCE_LOW),
        )
        // Within seconds of startForegroundService, or Android stops the app.
        val n = build()
        val debuggable = (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
        val fakeRefusal = debuggable && refuseNextStartForTest
        refuseNextStartForTest = false
        val started = startForegroundGuarded(
            start = {
                if (fakeRefusal) {
                    throw IllegalStateException("refused for the device test")
                }
                goForeground(n)
            },
            onRefused = { why ->
                listener?.invoke("refused", why)
                testEvents?.invoke("refused")
            },
        )
        foreground = started
        if (started) testEvents?.invoke("started") else stopAfterRefusal(n)
    }

    private fun goForeground(n: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            // The type form: API 29. API 34 needs it to match the manifest.
            startForeground(NOTIFICATION_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIFICATION_ID, n)
        }
    }

    /**
     * Stop after a refused start without crashing the app. A service started
     * with startForegroundService that stops before any startForeground call
     * makes Android crash the whole process ("did not then call
     * Service.startForeground"), and with it an armed anchor watch. A refusal
     * from Android itself clears that debt; a failure before the call does
     * not. So try once more (a second refusal is ignored), take the
     * notification down, and stop.
     */
    private fun stopAfterRefusal(n: Notification) {
        startForegroundGuarded(start = { goForeground(n) }, onRefused = {})
        // STOP_FOREGROUND_REMOVE: API 24.
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_PAUSE -> listener?.invoke("action", "pause")
            ACTION_CANCEL -> listener?.invoke("action", "cancel")
            else -> started()
        }
        // A killed service is not brought back: Dart (a person) starts it.
        return START_NOT_STICKY
    }

    /**
     * A start from [start] has reached the service. A second start of a
     * running service asks for startForeground again too, so it is
     * repeated (with the notification as it is now). Then a [stop] that
     * came meanwhile is done: the service is foreground by now, so
     * stopping cannot crash the app.
     */
    private fun started() {
        if (foreground) {
            startForegroundGuarded(start = { goForeground(build()) }, onRefused = {})
        }
        if (startDone() && foreground) {
            testEvents?.invoke("stopped-when-started")
            // STOP_FOREGROUND_REMOVE: API 24.
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
    }

    /** API 35: Android's time limit for dataSync ran out. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        timedOut()
    }

    /** API 34: Android's time limit, called without the service type (API 35 calls the two-argument form instead). */
    override fun onTimeout(startId: Int) {
        timedOut()
    }

    private fun timedOut() {
        // Dart pauses the jobs; the service must end now or Android
        // raises an error.
        listener?.invoke("timeout", null)
        stopSelf()
    }

    override fun onDestroy() {
        instance = null
        // A start that never reached onStartCommand must not hold back
        // the next stop.
        startDone()
        testEvents?.invoke("destroyed")
        super.onDestroy()
    }

    private fun refresh() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.notify(NOTIFICATION_ID, build())
    }

    private fun action(label: String, icon: Int, action: String, code: Int): Notification.Action {
        val intent = Intent(this, ChartDownloadService::class.java).setAction(action)
        // PendingIntent.getService: API 1; FLAG_IMMUTABLE: API 23.
        val pi = PendingIntent.getService(
            this, code, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        // Icon.createWithResource and Notification.Action.Builder(Icon, ...): API 23.
        return Notification.Action.Builder(Icon.createWithResource(this, icon), label, pi).build()
    }

    private fun build(): Notification {
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
        val indeterminate = percent < 0
        // Notification.Builder(Context, channelId): API 26.
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title)
            .setContentText(text)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_PROGRESS)
            .setProgress(100, if (indeterminate) 0 else percent, indeterminate)
            .setContentIntent(open)
            .addAction(action("Pause", android.R.drawable.ic_media_pause, ACTION_PAUSE, 1))
            .addAction(action("Cancel", android.R.drawable.ic_menu_close_clear_cancel, ACTION_CANCEL, 2))
            .build()
    }
}
