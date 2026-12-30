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

# NewPipeExtractor: los extractores por servicio se instancian por reflexión
# desde ServiceList y sus extractores internos se cargan por nombre de clase.
-keep class org.schabi.newpipe.extractor.** { *; }
-keep interface org.schabi.newpipe.extractor.** { *; }
-dontwarn org.schabi.newpipe.extractor.**

# Rhino: motor JS que NewPipeExtractor usa para descifrar firmas de YouTube;
# invoca clases Java por reflexión desde los scripts.
-keep class org.mozilla.javascript.** { *; }
-keep interface org.mozilla.javascript.** { *; }
-dontwarn org.mozilla.javascript.**

# nanojson: parser JSON de NewPipeExtractor, con acceso reflectivo a constructores.
-keep class com.grack.nanojson.** { *; }
-keep interface com.grack.nanojson.** { *; }
-dontwarn com.grack.nanojson.**

# OkHttp/Okio: cabeceras, TLS y el Call.Factory de Coil se resuelven por reflexión.
-keep class okhttp3.** { *; }
-keep interface okhttp3.** { *; }
-dontwarn okhttp3.**
-keep class okio.** { *; }
-keep interface okio.** { *; }
-dontwarn okio.**

# Media3: DataSource/MediaSource/session se instancian por reflexión desde el
# framework de sesión y las notificaciones de medios del sistema.
-keep class androidx.media3.** { *; }
-keep interface androidx.media3.** { *; }
-dontwarn androidx.media3.**

# Coil 3: fetchers/decoders se registran por reflexión en ComponentRegistry.
-keep class coil3.** { *; }
-keep interface coil3.** { *; }
-dontwarn coil3.**
