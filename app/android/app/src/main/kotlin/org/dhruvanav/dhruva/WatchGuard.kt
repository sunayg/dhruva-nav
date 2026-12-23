// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.net.Uri
import android.util.Log

/**
 * Sounds when the app is gone while a watch is on (issue #79).
 *
 * The anchor and MOB watches run in the app's main Flutter engine, which
 * only MainActivity starts. After a reboot, an app update, or Android
 * ending the app, nothing watches any more: the location foreground
 * service may not be started again from the background (Android 12+,
 * and Android 14+ refuses a `location` service started from the
 * background without background location, which Dhruva does not ask for).
 *
 * So Dart keeps a copy of what is watched here ([write]), and whenever the
 * app's process starts without MainActivity, an armed watch raises an
 * alarm notification: "Tap to resume anchor watch". Tapping it opens the
 * app, the engine restores the armed watch from its store, and the service
 * starts again from the foreground, which Android allows.
 *
 * This decides nothing about the anchor: the engine (Rust) still decides
 * what is armed. Like the watchdog in alarm_service.dart, this only sounds
 * when the engine cannot run.
 */
object WatchGuard {
    private const val TAG = "DhruvaWatchGuard"

    /** Backup leaves this file out (backup_rules.xml, data_extraction_rules.xml). */
    private const val PREFS = "dhruva_watch_guard"
    private const val KEY_KINDS = "kinds"

    /** The watches Dart names (AlarmKind in alarm_hub.dart). */
    private val KINDS = setOf("anchor", "mob")

    /**
     * Same id as the watchdog's warning in alarm_service.dart, so the app
     * clears it when the service starts again.
     */
    const val NOTIFICATION_ID = 4102

    /**
     * How long a process start may take to open MainActivity. Short: a
     * process started after a memory kill may be ended again soon.
     */
    const val GRACE_MS = 3_000L

    /** MainActivity was created in this process: the app is watching. */
    @Volatile var appOpened = false

    data class ResumeAlarm(val title: String, val body: String, val channelId: String)

    /**
     * The names in [stored] that are watches. A guard that could not be
     * read ([readFailed]) counts as an armed anchor: fail safe.
     */
    fun known(stored: Set<String>?, readFailed: Boolean = false): Set<String> {
        if (readFailed) return setOf("anchor")
        return stored.orEmpty().filter { it in KINDS }.toSet()
    }

    /** The alarm to raise, or null when nothing is watched or the app is open. */
    fun resumeAlarm(kinds: Set<String>, appOpened: Boolean): ResumeAlarm? {
        if (appOpened || kinds.isEmpty()) return null
        val mob = "mob" in kinds
        val anchor = "anchor" in kinds
        return when {
            mob && anchor -> ResumeAlarm(
                "MOB WATCH STOPPED — open Dhruva",
                "Tap to resume the MOB and anchor watch",
                MOB_CHANNEL,
            )
            mob -> ResumeAlarm(
                "MOB WATCH STOPPED — open Dhruva",
                "Tap to resume the MOB watch",
                MOB_CHANNEL,
            )
            else -> ResumeAlarm(
                "ANCHOR WATCH STOPPED",
                "Tap to resume anchor watch",
                ANCHOR_CHANNEL,
            )
        }
    }

    // Dart's watchdog channels (alarm_service.dart). Android fixes a
    // channel's sound when it is first made, so these settings must match
    // Dart's exactly; whichever side makes it first wins.
    private const val ANCHOR_CHANNEL = "anchor_watch_stopped"
    private const val MOB_CHANNEL = "mob_watch_stopped_v1"
    private const val ALARM_SOUND = "content://settings/system/alarm_alert"

    /** Dart says what is watched now (empty: nothing). */
    fun write(context: Context, kinds: Set<String>) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        // commit, not apply: the app may be ended at any moment.
        if (!prefs.edit().putStringSet(KEY_KINDS, known(kinds)).commit()) {
            Log.e(TAG, "could not save the watch guard")
        }
        // Nothing watched: a "Tap to resume" left from before is stale.
        if (kinds.isEmpty()) {
            try {
                manager(context).cancel(NOTIFICATION_ID)
            } catch (e: Exception) {
                Log.e(TAG, "could not clear the resume alarm", e)
            }
        }
    }

    fun read(context: Context): Set<String> = try {
        known(
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .getStringSet(KEY_KINDS, null),
        )
    } catch (e: Exception) {
        Log.e(TAG, "could not read the watch guard", e)
        known(null, readFailed = true)
    }

    /** Raise the alarm if a watch is on and the app is not open. */
    fun check(context: Context, why: String) {
        val alarm = resumeAlarm(read(context), appOpened) ?: return
        Log.w(TAG, "$why: a watch is on but the app is not running; raising the alarm")
        try {
            raise(context, alarm)
        } catch (e: Exception) {
            Log.e(TAG, "could not raise the resume alarm", e)
        }
    }

    private fun manager(context: Context) =
        context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun raise(context: Context, alarm: ResumeAlarm) {
        val nm = manager(context)
        // Already sounding (a boot and the process check both fire): do
        // not start its sound over.
        if (nm.activeNotifications.any { it.id == NOTIFICATION_ID }) return
        ensureChannels(nm)
        // CLEAR_TOP: a screen another app left over the app's task (seen:
        // Google's location settings offer) must not stand in for it.
        val open = Intent(context, MainActivity::class.java).addFlags(
            Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or
                Intent.FLAG_ACTIVITY_SINGLE_TOP,
        )
        val tap = PendingIntent.getActivity(
            context,
            NOTIFICATION_ID,
            open,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        @Suppress("DEPRECATION")
        val n = Notification.Builder(context, alarm.channelId)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(alarm.title)
            .setContentText(alarm.body)
            .setStyle(Notification.BigTextStyle().bigText(alarm.body))
            .setCategory(Notification.CATEGORY_ALARM)
            .setPriority(Notification.PRIORITY_MAX)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(true)
            .setAutoCancel(false)
            // Only a tap opens the app: Android lets a tap start the
            // location service, but not an app opened behind the lock
            // screen by a full-screen intent. The sound needs neither.
            .setContentIntent(tap)
            .build()
        // Repeat the sound until the notification goes.
        n.flags = n.flags or Notification.FLAG_INSISTENT
        nm.notify(NOTIFICATION_ID, n)
    }

    private fun ensureChannels(nm: NotificationManager) {
        val audio = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ALARM)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        fun channel(id: String, name: String, description: String) {
            if (nm.getNotificationChannel(id) != null) return
            val c = NotificationChannel(id, name, NotificationManager.IMPORTANCE_MAX)
            c.description = description
            c.setSound(Uri.parse(ALARM_SOUND), audio)
            c.enableVibration(true)
            c.setBypassDnd(true)
            c.lockscreenVisibility = Notification.VISIBILITY_PUBLIC
            nm.createNotificationChannel(c)
        }
        channel(ANCHOR_CHANNEL, "Anchor watch stopped", "Sounds if the anchor watch stops working.")
        channel(MOB_CHANNEL, "MOB watch stopped", "Sounds if the man-overboard watch stops working.")
    }
}
