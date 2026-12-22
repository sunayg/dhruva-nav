// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.content.Context
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    companion object {
        /** Alarm stream volume before the anchor alarm raised it. */
        private var savedAlarmVolume: Int? = null

        /**
         * True only while the anchor alarm screen is up. Kept here so an
         * activity created by the alarm's full-screen intent applies it too.
         */
        private var overLockScreen = false
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applyLockScreen()
    }

    /**
     * Show over the lock screen and turn the screen on, only while the
     * alarm is up: the rest of the app is never usable over the lock screen.
     */
    @Suppress("DEPRECATION")
    private fun applyLockScreen() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(overLockScreen)
            setTurnScreenOn(overLockScreen)
        } else {
            val flags = WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or
                WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON
            if (overLockScreen) window.addFlags(flags) else window.clearFlags(flags)
        }
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // Android spike (throwaway): see SpikeChannel.
        SpikeChannel(applicationContext, flutterEngine.dartExecutor.binaryMessenger)
        // Used by lib/anchor/alarm_service.dart: the anchor alarm plays on
        // the alarm stream at full volume, puts the volume back after Stop,
        // and shows over the lock screen only while it is up.
        MethodChannel(
            flutterEngine.dartExecutor.binaryMessenger,
            "org.dhruvanav.dhruva/alarm_volume",
        ).setMethodCallHandler { call, result ->
            val audio = applicationContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            try {
                when (call.method) {
                    "raise" -> {
                        if (savedAlarmVolume == null) {
                            savedAlarmVolume = audio.getStreamVolume(AudioManager.STREAM_ALARM)
                        }
                        audio.setStreamVolume(
                            AudioManager.STREAM_ALARM,
                            audio.getStreamMaxVolume(AudioManager.STREAM_ALARM),
                            0,
                        )
                        result.success(null)
                    }
                    "restore" -> {
                        savedAlarmVolume?.let {
                            audio.setStreamVolume(AudioManager.STREAM_ALARM, it, 0)
                        }
                        savedAlarmVolume = null
                        result.success(null)
                    }
                    "showOverLockScreen" -> {
                        overLockScreen = call.arguments as? Boolean ?: false
                        applyLockScreen()
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            } catch (e: Exception) {
                result.error("alarm_volume", e.message, null)
            }
        }
    }
}
