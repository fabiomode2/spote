# Reglas listas para cuando se active R8 (hoy `isMinifyEnabled = false`).
# Las bindings de UniFFI y JNA se resuelven por reflexión: sin estos `keep` el
# release minificado fallaría al cargar `libspote_android.so`.
-keep class dev.spote.app.update.** { *; }
-keep class dev.spote.rust.** { *; }
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}
