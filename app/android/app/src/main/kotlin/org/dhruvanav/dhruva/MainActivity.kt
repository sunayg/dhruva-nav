// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.content.Context
import android.media.AudioManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    /** Alarm stream volume before the anchor alarm raised it. */
    private var savedAlarmVolume: Int? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // Used by AndroidAlarmPlayer (lib/anchor/alarm_service.dart): the
        // anchor alarm plays on the alarm stream at full volume, whatever
        // the user left it at, and puts the volume back after Stop.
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
                    else -> result.notImplemented()
                }
            } catch (e: Exception) {
                result.error("alarm_volume", e.message, null)
            }
        }
    }
}
