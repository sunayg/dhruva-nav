// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.IBinder
import android.os.PowerManager

/**
 * Keeps a chart import running when the app is swiped away or the screen
 * locks (foreground service type dataSync). The copy itself is the Rust
 * job [ImportNative]; this service opens the source files and hands their
 * descriptors to it on [WORKERS] threads, and shows the notification.
 *
 * One controller thread starts the workers, joins them, then calls
 * `finish` once (the engine commits inside it) and tells the user. The
 * notification has no buttons: Cancel stays in the app.
 *
 * Started by a tap in the app, through [start]. Nothing stops it from
 * outside: it ends itself when the job ends, so the start counting of
 * ChartDownloadService is not needed here.
 */
class ChartImportService : Service() {
    companion object {
        private const val CHANNEL_ID = "chart_import"
        private const val NOTIFICATION_ID = 7202
        private const val END_NOTIFICATION_ID = 7203
        private const val EXTRA_ID = "org.dhruvanav.dhruva.IMPORT_ID"
        private const val EXTRA_TITLE = "org.dhruvanav.dhruva.IMPORT_TITLE"

        /** Copy threads. */
        const val WORKERS = 4

        /** The wake lock's safety net; Android's own limit is 6 h. */
        private const val WAKE_LOCK_MS = 6L * 60 * 60 * 1000

        /** Set by ChartImport: (method, argument) to Dart, on the main thread. */
        @Volatile var listener: ((String, Any?) -> Unit)? = null

        /** Start the import service for job [id]. Call only from a user action in the app. */
        fun start(context: Context, id: String, title: String) {
            val intent = Intent(context, ChartImportService::class.java)
                .putExtra(EXTRA_ID, id)
                .putExtra(EXTRA_TITLE, title)
            try {
                // startForegroundService: API 26 (our minSdk).
                context.applicationContext.startForegroundService(intent)
            } catch (e: Throwable) {
                // Refused (e.g. ForegroundServiceStartNotAllowedException), or
                // anything else that kept the service from starting: no worker
                // will drive the job, so it must not be left behind.
                refuse(id, "Android refused the import service: ${e.message ?: e.javaClass.simpleName}")
            }
        }

        /**
         * No service will run job [id]: stop it (what is copied is kept),
         * close it with `finish` (no worker ever ran), and tell Dart.
         */
        private fun refuse(id: String, message: String) {
            ImportNative.stop(id)
            Thread {
                try { ImportNative.finish(id) } catch (_: Throwable) {}
            }.start()
            listener?.invoke("refused", mapOf("message" to message))
        }
    }

    /** A run in progress: the job and what its notification says. */
    private class Run(val id: String, val title: String) {
        /** Set (under [postLock]) once the job is over: the ticker posts nothing after it. */
        var over = false
    }

    /** Orders the ticker's posts against the cancel of the progress notification. */
    private val postLock = Any()

    /** The newest start id, for [endService]. */
    @Volatile private var latestStartId = 0

    /** Android's time limit ended this service: the stop reason for the end notification. */
    @Volatile private var timedOutRuns = false

    @Volatile private var destroyed = false

    private val lock = Any()
    private val runs = HashMap<String, Run>()

    override fun onDestroy() {
        destroyed = true
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        // NotificationChannel: API 26. Low: no sound for a long copy.
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, "Chart import", NotificationManager.IMPORTANCE_LOW),
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        latestStartId = startId
        val id = intent?.getStringExtra(EXTRA_ID)
        val title = intent?.getStringExtra(EXTRA_TITLE) ?: "charts"
        if (id == null) {
            // Not from start(): nothing to run. A start through
            // startForegroundService still owes startForeground.
            startForegroundGuarded(start = { goForeground(build("Chart import", "")) }, onRefused = {}, what = "import service")
            if (synchronized(lock) { runs.isEmpty() }) endService()
            return START_NOT_STICKY
        }
        val n = build("Importing $title", "Starting")
        val started = startForegroundGuarded(
            start = { goForeground(n) },
            onRefused = { why -> refuse(id, why) },
            what = "import service",
        )
        if (!started) {
            // Clear the foreground debt without crashing the app, then end.
            startForegroundGuarded(start = { goForeground(n) }, onRefused = {}, what = "import service")
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf(startId)
            return START_NOT_STICKY
        }
        val run = Run(id, title)
        synchronized(lock) {
            if (runs.containsKey(id)) return START_NOT_STICKY // one import at a time: already on it
            runs[id] = run
        }
        Thread({ control(run) }, "chart-import-control").start()
        // A killed service is not brought back: the engine finds the
        // stopped import and offers Resume.
        return START_NOT_STICKY
    }

    private fun goForeground(n: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            // The type form: API 29. API 34 needs it to match the manifest.
            startForeground(NOTIFICATION_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIFICATION_ID, n)
        }
    }

    /** API 35: Android's time limit for dataSync ran out. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        timedOut()
    }

    /** API 34: the same limit, called without the service type. */
    override fun onTimeout(startId: Int) {
        timedOut()
    }

    /**
     * Keep what is copied: stop the jobs. The service itself must end now
     * or Android raises an error; the controller thread carries on in the
     * process (workers return, `finish` commits, the end notification
     * says why it stopped).
     */
    private fun timedOut() {
        timedOutRuns = true
        val live = synchronized(lock) { runs.values.toList() }
        // No progress post may come after this: the service ends now.
        live.forEach { overAndCancel(it) }
        live.forEach { ImportNative.stop(it.id) }
        endService()
    }

    /** The controller thread: workers, ticker, then `finish` once. */
    private fun control(run: Run) {
        var summary = ""
        val power = getSystemService(Context.POWER_SERVICE) as PowerManager
        // PARTIAL_WAKE_LOCK: the CPU stays on with the screen off.
        val wake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "dhruva:import")
        var word = "stopped"
        try {
            wake.acquire(WAKE_LOCK_MS)
            val workers = (1..WORKERS).map { n ->
                Thread({ work(run.id) }, "chart-import-$n").also { it.start() }
            }
            val ticker = Ticker(run)
            ticker.start()
            try {
                workers.forEach { it.join() }
            } finally {
                ticker.end()
            }
            // Every worker has returned. Read the totals now: after
            // finish the job is gone and progress reads null.
            ImportNative.progress(run.id)?.let { summary = filesAndSize(it[3], it[1]) }
            // Finish, exactly once.
            word = ImportNative.finish(run.id)
        } catch (t: Throwable) {
            // Whatever broke: do not leave the job running with no workers.
            ImportNative.stop(run.id)
            word = try { ImportNative.finish(run.id) } catch (_: Throwable) { "stopped\t${t.message ?: t.javaClass.simpleName}" }
        } finally {
            if (wake.isHeld) wake.release()
            ended(run, word, summary)
        }
    }

    /** One worker: next file, open it, give the descriptor to Rust. */
    private fun work(id: String) {
        while (true) {
            val line = ImportNative.next(id) ?: return
            val parts = line.split('\t', limit = 2)
            val index = parts[0].toIntOrNull()
            val docUri = parts.getOrNull(1)
            if (index == null || docUri == null) return
            val fd = try {
                contentResolver.openFileDescriptor(Uri.parse(docUri), "r")?.detachFd()
            } catch (e: Exception) {
                // Rust puts the file's path in front of the reason.
                ImportNative.fail(id, index, openFailedMessage(e))
                return
            }
            if (fd == null) {
                ImportNative.fail(id, index, "could not be opened")
                return
            }
            // Rust owns the descriptor now. Any error ends this worker:
            // the job is stopped, the controller finishes it.
            if (ImportNative.copy(id, index, fd) != null) return
        }
    }

    /** Updates the notification once a second while the workers run. */
    private inner class Ticker(private val run: Run) : Thread("chart-import-ticker") {
        private val finished = java.util.concurrent.CountDownLatch(1)
        private val startedAt = System.nanoTime()
        private var doneAtStart = -1L

        init { isDaemon = true }

        fun end() {
            finished.countDown()
            join()
        }

        override fun run() {
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            while (!finished.await(1, java.util.concurrent.TimeUnit.SECONDS)) {
                val p = ImportNative.progress(run.id) ?: continue
                val (done, total) = p[0] to p[1]
                if (doneAtStart < 0) doneAtStart = done
                val seconds = (System.nanoTime() - startedAt) / 1_000_000_000L
                val rate = if (seconds >= 5 && done > doneAtStart) (done - doneAtStart).toDouble() / seconds else 0.0
                val left = if (rate > 0 && total > done) ((total - done) / rate).toLong() else null
                try {
                    synchronized(postLock) {
                        if (run.over) return
                        nm.notify(
                            NOTIFICATION_ID,
                            build(
                                "Importing ${run.title}",
                                importNotificationText(done, total, left),
                                if (total > 0) (done * 100 / total).toInt() else -1,
                            ),
                        )
                    }
                } catch (_: Exception) {
                    // A failed notification update must not stop the copy.
                }
            }
        }
    }

    /** Mark [run] over and take its progress notification down, for good. */
    private fun overAndCancel(run: Run) {
        synchronized(postLock) {
            run.over = true
            try {
                (getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager).cancel(NOTIFICATION_ID)
            } catch (_: Exception) {}
        }
    }

    /** The job is over: tell Dart, tell the user if the app is not on screen, end. */
    private fun ended(run: Run, word: String, summary: String) {
        // On every path (also after the time limit, when the service is
        // already destroyed): no progress notification outlives the job.
        overAndCancel(run)
        listener?.invoke("importEnded", mapOf("id" to run.id, "word" to word))
        if (!MainActivity.resumed) {
            val notice = importEndNotice(word, run.title, summary, timedOutRuns)
            if (notice != null) {
                val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                try {
                    nm.notify(END_NOTIFICATION_ID, build(notice.first, notice.second, ongoing = false))
                } catch (_: Exception) {}
            }
        }
        val last = synchronized(lock) {
            runs.remove(run.id)
            runs.isEmpty()
        }
        // A newer run keeps the service up.
        if (last) endService()
    }

    /**
     * Take the progress notification down and stop, unless a newer start
     * has arrived (then Android keeps the service). Harmless once gone.
     */
    private fun endService() {
        if (destroyed) return
        try {
            // STOP_FOREGROUND_REMOVE: API 24. The end notification is separate.
            if (stopSelfResult(latestStartId)) stopForeground(STOP_FOREGROUND_REMOVE)
        } catch (_: Exception) {
        }
    }

    /** "31,663 files, 3.0 GB" for the end notification. */
    private fun filesAndSize(files: Long, bytes: Long): String =
        "${String.format(java.util.Locale.US, "%,d", files)} files, ${importSizeText(bytes)}"

    /** [percent] below 0 is a bar with no known end. */
    private fun build(title: String, text: String, percent: Int = -1, ongoing: Boolean = true): Notification {
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
        // Notification.Builder(Context, channelId): API 26.
        val b = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(if (ongoing) android.R.drawable.stat_sys_download else android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(text)
            .setOngoing(ongoing)
            .setAutoCancel(!ongoing)
            .setContentIntent(open)
        if (ongoing) {
            b.setOnlyAlertOnce(true)
                .setCategory(Notification.CATEGORY_PROGRESS)
                .setProgress(100, percent.coerceAtLeast(0), percent < 0)
        }
        return b.build()
    }
}
