// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationManager
import androidx.core.content.ContextCompat
import androidx.core.location.LocationListenerCompat
import androidx.core.location.LocationManagerCompat
import androidx.core.location.LocationRequestCompat
import io.flutter.plugin.common.EventChannel

/**
 * The chip's own GPS fixes (issue #152), as an EventChannel
 * `org.dhruvanav.dhruva/gps`. The geolocator plugin uses Google's fused
 * location (on Android 12 and later even Android's own fused provider),
 * which mixes in phone sensors and may smooth. This reads
 * [LocationManager.GPS_PROVIDER] only. Dart passes `intervalMs` when it
 * listens; to change it, Dart cancels and listens again. Permission is
 * asked by geolocator in Dart; without it this reports "permission".
 */
class GpsSource(context: Context) : EventChannel.StreamHandler {
    private val app = context.applicationContext
    private val lm = app.getSystemService(Context.LOCATION_SERVICE) as LocationManager
    private var listener: LocationListenerCompat? = null

    @SuppressLint("MissingPermission")
    override fun onListen(arguments: Any?, events: EventChannel.EventSink) {
        onCancel(null)
        val intervalMs = ((arguments as? Map<*, *>)?.get("intervalMs") as? Number)
            ?.toLong()?.coerceAtLeast(1L) ?: DEFAULT_INTERVAL_MS
        if (!lm.isProviderEnabled(PROVIDER)) {
            events.error("disabled", "GPS is turned off", null)
            return
        }
        val l = object : LocationListenerCompat {
            override fun onLocationChanged(location: Location) {
                events.success(toMap(location))
            }

            override fun onProviderDisabled(provider: String) {
                if (provider == PROVIDER) events.error("disabled", "GPS is turned off", null)
            }
        }
        val request = LocationRequestCompat.Builder(intervalMs)
            .setQuality(LocationRequestCompat.QUALITY_HIGH_ACCURACY)
            .setMaxUpdateDelayMillis(0)
            .build()
        try {
            LocationManagerCompat.requestLocationUpdates(
                lm, PROVIDER, request, ContextCompat.getMainExecutor(app), l,
            )
            listener = l
        } catch (e: SecurityException) {
            // Android 12+: "approximate" location is a grant, but the GPS
            // provider needs the precise one.
            val fine = ContextCompat.checkSelfPermission(
                app, Manifest.permission.ACCESS_FINE_LOCATION,
            ) == PackageManager.PERMISSION_GRANTED
            val coarse = ContextCompat.checkSelfPermission(
                app, Manifest.permission.ACCESS_COARSE_LOCATION,
            ) == PackageManager.PERMISSION_GRANTED
            val code = if (!fine && coarse) "precise" else "permission"
            events.error(code, e.message ?: "Location permission refused", null)
        } catch (e: Exception) {
            events.error("gps", e.message ?: e.javaClass.simpleName, null)
        }
    }

    override fun onCancel(arguments: Any?) {
        val l = listener ?: return
        listener = null
        try { LocationManagerCompat.removeUpdates(lm, l) } catch (_: Exception) {}
    }

    private fun toMap(l: Location): Map<String, Any> = fixMap(
        l.time, l.latitude, l.longitude,
        l.hasSpeed(), l.speed,
        l.hasBearing(), l.bearing,
        l.hasAccuracy(), l.accuracy,
    )

    companion object {
        const val CHANNEL = "org.dhruvanav.dhruva/gps"
        const val PROVIDER: String = LocationManager.GPS_PROVIDER
        private const val DEFAULT_INTERVAL_MS = 1000L

        /** Pure, for tests: unknown values become -1.0. */
        fun fixMap(
            timeMs: Long, lat: Double, lon: Double,
            hasSpeed: Boolean, speedMs: Float,
            hasBearing: Boolean, bearingDeg: Float,
            hasAccuracy: Boolean, accuracyM: Float,
        ): Map<String, Any> = mapOf(
            "timeMs" to timeMs,
            "lat" to lat,
            "lon" to lon,
            "speedMs" to if (hasSpeed) speedMs.toDouble() else -1.0,
            "bearingDeg" to if (hasBearing) bearingDeg.toDouble() else -1.0,
            "accuracyM" to if (hasAccuracy) accuracyM.toDouble() else -1.0,
        )
    }
}
