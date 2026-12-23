// SPDX-License-Identifier: GPL-3.0-or-later

// The anchor watch on a real device after the app is killed (issue #79),
// run by scripts/alarm_device_test.sh, locally or in Firebase Test Lab.
// A self-instrumenting test APK: it runs in its own process, so it can
// kill the app and watch what Android does next. It drives the app with
// UI Automator and shell commands.
plugins {
    id("com.android.test")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "org.dhruvanav.dhruva.devicetest"
    compileSdk = 37

    defaultConfig {
        minSdk = 26
        targetSdk = 36
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    targetProjectPath = ":app"
    experimentalProperties["android.experimental.self-instrumenting"] = true
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

dependencies {
    implementation("junit:junit:4.13.2")
    implementation("androidx.test:runner:1.6.2")
    implementation("androidx.test.ext:junit:1.2.1")
    implementation("androidx.test.uiautomator:uiautomator:2.3.0")
}
