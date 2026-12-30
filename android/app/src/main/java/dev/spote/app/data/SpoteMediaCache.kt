package dev.spote.app.data

import android.content.Context
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import java.io.File

/**
 * Caché de medios ([SimpleCache]) compartida por el servicio de reproducción.
 *
 * SimpleCache bloquea su directorio mientras está abierto: dos instancias sobre
 * el mismo `cacheDir/media_cache` lanzan "Another SimpleCache instance is
 * already using the same folder" y tumban el servicio al rearrancar. Por eso
 * vive aquí como singleton de proceso: el servicio lo obtiene con [get] y no lo
 * libera al destruirse; solo [SpoteCacheManager.clearAll] lo cierra con
 * [release] antes de borrar el directorio.
 */
object SpoteMediaCache {

    const val DIR_NAME = "media_cache"
    const val MAX_BYTES = 200L * 1024L * 1024L

    private val lock = Any()

    @Volatile
    private var cache: SimpleCache? = null

    /** Instancia única del proceso; crea la caché LRU la primera vez. */
    fun get(context: Context): SimpleCache {
        cache?.let { return it }
        synchronized(lock) {
            cache?.let { return it }
            val appContext = context.applicationContext
            val created = SimpleCache(
                File(appContext.cacheDir, DIR_NAME),
                LeastRecentlyUsedCacheEvictor(MAX_BYTES),
                StandaloneDatabaseProvider(appContext),
            )
            cache = created
            return created
        }
    }

    /** Cierra la instancia actual; la próxima llamada a [get] crea una nueva. */
    fun release() {
        synchronized(lock) {
            cache?.release()
            cache = null
        }
    }

    /** Fichero de la base de datos del índice, para borrarlo al limpiar caché. */
    fun databaseFile(context: Context): File =
        context.applicationContext.getDatabasePath(StandaloneDatabaseProvider.DATABASE_NAME)
}
