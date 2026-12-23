// SPDX-License-Identifier: GPL-3.0-or-later

pluginManagement {
    val flutterSdkPath =
        run {
            val properties = java.util.Properties()
            file("local.properties").inputStream().use { properties.load(it) }
            val flutterSdkPath = properties.getProperty("flutter.sdk")
            require(flutterSdkPath != null) { "flutter.sdk not set in local.properties" }
            flutterSdkPath
        }

    includeBuild("$flutterSdkPath/packages/flutter_tools/gradle")

    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

plugins {
    id("dev.flutter.flutter-plugin-loader") version "1.0.0"
    id("com.android.application") version "9.3.1" apply false
    id("com.android.test") version "9.3.1" apply false
    id("org.jetbrains.kotlin.android") version "2.4.20" apply false
}

include(":app")
// The anchor watch's kill and restart check on a real device
// (scripts/alarm_device_test.sh): a test APK in its own process. Only
// with -PdhruvaDeviceTest, so app builds (flutter build, CI, releases)
// never build it.
if (providers.gradleProperty("dhruvaDeviceTest").isPresent) {
    include(":devicetest")
}
