// SPDX-License-Identifier: GPL-3.0-or-later

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// Where the Rust engine is built from and to (see "Rust engine" below).
val repoRoot = rootProject.projectDir.resolve("../..").canonicalFile
val rustJniLibs = layout.buildDirectory.dir("rustJniLibs").get().asFile
val cargoHome = System.getenv("CARGO_HOME") ?: "${System.getProperty("user.home")}/.cargo"

// The Android ABIs to build: only those Flutter is building for. `flutter
// build apk --target-platform android-arm64` passes
// `-Ptarget-platform=android-arm64`, so the APK gets no Rust library for
// an ABI it has no Flutter engine for. Without the property, all three.
// The same list filters every native library in the app (packaging,
// below), so a plugin that ships libraries for other ABIs adds none.
val rustAbis =
    (findProperty("target-platform") as String?)
        ?.split(",")
        ?.mapNotNull {
            mapOf(
                "android-arm64" to "arm64-v8a",
                "android-arm" to "armeabi-v7a",
                "android-x64" to "x86_64",
            )[it.trim()]
        }?.takeIf { it.isNotEmpty() }
        ?: listOf("arm64-v8a", "armeabi-v7a", "x86_64")

android {
    namespace = "org.dhruvanav.dhruva"
    // flutter_local_notifications needs SDK 37.
    compileSdk = 37
    // The NDK that cargo-ndk builds the Rust engine with, too.
    ndkVersion = "28.2.13676358"

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
        // flutter_local_notifications (anchor alarm) needs desugaring.
        isCoreLibraryDesugaringEnabled = true
    }

    defaultConfig {
        applicationId = "org.dhruvanav.dhruva"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        // API 29 (Android 10): Wasmtime needs membarrier, which Android 8-9 lack or block.
        minSdk = 29
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        // The tablet performance check (integration_test/) runs as an
        // instrumentation test, locally or on Firebase Test Lab.
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    // Pack native libraries only for the ABIs being built (rustAbis): the
    // Google Play bundle is 64-bit only, the APK arm64 only. Plugins ship
    // libraries for every ABI, and the Flutter plugin's own abiFilters
    // include 32-bit ARM, so libraries for other ABIs are left out here.
    packaging {
        jniLibs {
            excludes += listOf("armeabi-v7a", "arm64-v8a", "x86", "x86_64")
                .filter { it !in rustAbis }
                .map { "lib/$it/**" }
        }
    }

    sourceSets {
        getByName("main") {
            jniLibs.srcDir(rustJniLibs)
        }
    }

    // Release signing. CI sets these from GitHub secrets (deliver.yml).
    // Without them (a local build) the release build is signed with the
    // debug key, so `flutter run --release` still works.
    val releaseKeystore = System.getenv("DHRUVA_KEYSTORE_PATH")
    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("DHRUVA_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("DHRUVA_KEY_ALIAS")
                keyPassword = System.getenv("DHRUVA_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName(
                if (releaseKeystore != null) "release" else "debug",
            )
            // Keep the native debug symbols, for Google Play's crash
            // reports: the libraries in the app are stripped, and the
            // symbols go to build/app/outputs/native-debug-symbols/ and
            // into the App Bundle's metadata. The Rust engine is built
            // with line tables for this (buildRust below).
            ndk { debugSymbolLevel = "FULL" }
        }
    }
}

// === Rust engine ===
// Build the bridge crate (app/rust, in the repo-root Cargo workspace) for
// each Android ABI with cargo-ndk into build/rustJniLibs/<abi>/, which is
// packed into the APK as jniLibs. The Dart loader opens libdhruva_bridge.so
// by name. Always a release build: debug-built tile rendering is too slow.
// Needs `cargo install cargo-ndk` and the Rust Android targets (listed in
// rust-toolchain.toml). Built for `rustAbis` (top of the file).

// The NDK for `ndkVersion`, through the new variant API (the old
// `android.ndkDirectory` needs the legacy DSL). Read when the task runs.
val ndkDirectory = androidComponents.sdkComponents.ndkDirectory

val buildRust by tasks.registering(Exec::class) {
    description = "Builds libdhruva_bridge.so for the target Android ABIs with cargo-ndk."
    workingDir = repoRoot
    doFirst {
        // Drop ABIs left by an earlier build for other targets.
        rustJniLibs.deleteRecursively()
        environment("ANDROID_NDK_HOME", ndkDirectory.get().asFile.absolutePath)
    }
    environment("PATH", "$cargoHome/bin:${System.getenv("PATH")}")
    // File and line numbers in the native debug symbols. Gradle strips
    // them from the library that ships, so the app does not grow. Set
    // here, not in Cargo.toml, so the Linux build is unchanged.
    environment("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only")
    environment("CARGO_PROFILE_RELEASE_STRIP", "none")
    commandLine(
        listOf("cargo", "ndk") +
            rustAbis.flatMap { listOf("-t", it) } +
            listOf(
                "--platform", "26",
                "-o", rustJniLibs.absolutePath,
                "build", "--release", "-p", "dhruva_bridge",
            ) +
            // Only app/tool/weather_e2e/build.sh sets this: stand-in forecast
            // servers for the end-to-end test. Never in a build that ships.
            (if (project.hasProperty("e2e-net")) listOf("--features", "e2e-net") else emptyList()),
    )
}

// The plugin host library (libdhruva_plugin_host.so), loaded by the isolated
// host services (spec 6.2). Not part of the bridge: it holds Wasmtime, which
// the engine process must never load. Built after the bridge into the same
// folder. Its build.rs links it with -Wl,-z,max-page-size=16384 (16 KB
// pages). 64-bit only: Wasmtime's Cranelift has no 32-bit ARM backend, and
// the APK ships arm64 (and x86_64 for the emulator). API 29: Wasmtime needs
// membarrier, which Android 8-9 lack or block.
val hostAbis = rustAbis.filter { it == "arm64-v8a" || it == "x86_64" }

val buildPluginHost by tasks.registering(Exec::class) {
    description = "Builds libdhruva_plugin_host.so for the 64-bit Android ABIs with cargo-ndk."
    dependsOn(buildRust)
    // A 32-bit-only build has no host; the plugin glue says plugins are off.
    onlyIf { hostAbis.isNotEmpty() }
    workingDir = repoRoot
    doFirst {
        environment("ANDROID_NDK_HOME", ndkDirectory.get().asFile.absolutePath)
    }
    environment("PATH", "$cargoHome/bin:${System.getenv("PATH")}")
    commandLine(
        listOf("cargo", "ndk") +
            hostAbis.flatMap { listOf("-t", it) } +
            listOf(
                "--platform", "29",
                "-o", rustJniLibs.absolutePath,
                "build", "--release", "-p", "dhruva-plugin-host", "--lib",
            ),
    )
}

tasks.named("preBuild") { dependsOn(buildRust, buildPluginHost) }

dependencies {
    // flutter_local_notifications README, version 23.
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs:2.1.4")
    // Plain JVM tests of the Kotlin side (src/test): WatchGuardTest and
    // the download service-start guard.
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test:runner:1.2.0")
    androidTestImplementation("androidx.test:rules:1.2.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.2.0")
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}
