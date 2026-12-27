# Release builds shrink with R8 (the Flutter Gradle plugin turns it on and
# reads this file). The plugin glue is called only from Rust (JNI) and from
# the system (services, Application), where R8 sees no caller: keep it.
-keep class org.dhruvanav.dhruva.plugins.** { *; }
-keep class org.dhruvanav.dhruva.DhruvaApplication { *; }
-keepclasseswithmembers class * {
    native <methods>;
}
