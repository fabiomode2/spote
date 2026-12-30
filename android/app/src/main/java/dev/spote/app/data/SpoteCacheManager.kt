package dev.spote.app.data

import android.content.Context
import java.io.File

/**
 * Medición y limpieza de TODAS las cachés de la app en un solo sitio:
 *
 * - `cacheDir` (incluidos `image_cache` de Coil y `media_cache` de Media3).
 * - `filesDir/artwork` (portadas descargadas por [dev.spote.app.artwork.ArtworkResolver]).
 * - `filesDir/lyrics` (letras en disco de [dev.spote.app.lyrics.LyricsClient]).
 *
 * No toca `filesDir/logs` (lo gestiona [dev.spote.app.logging.ActionLog]) ni la
 * biblioteca SQLite del core.
 */
object SpoteCacheManager {

    private const val ARTWORK_DIR = "artwork"
    private const val LYRICS_DIR = "lyrics"

    /** Bytes ocupados por el conjunto de cachés de la app. */
    fun measureTotalBytes(context: Context): Long {
        val appContext = context.applicationContext
        return dirSize(appContext.cacheDir) +
            dirSize(File(appContext.filesDir, ARTWORK_DIR)) +
            dirSize(File(appContext.filesDir, LYRICS_DIR))
    }

    /**
     * Borra todas las cachés y devuelve los bytes liberados.
     *
     * Libera el [SpoteMediaCache] singleton (y su base de datos de índices)
     * antes de tocar `media_cache`: con el SimpleCache abierto, borrar los
     * ficheros dejaría el índice de Media3 apuntando a archivos inexistentes.
     * Si hay reproducción en curso, el `CacheDataSource` del player está
     * configurado con `FLAG_IGNORE_CACHE_ON_ERROR` y sigue por la red.
     */
    fun clearAll(context: Context): Long {
        val appContext = context.applicationContext
        val before = measureTotalBytes(appContext)
        SpoteMediaCache.release()
        runCatching { SpoteMediaCache.databaseFile(appContext).delete() }
        deleteContents(appContext.cacheDir)
        deleteContents(File(appContext.filesDir, ARTWORK_DIR))
        deleteContents(File(appContext.filesDir, LYRICS_DIR))
        return before
    }

    private fun dirSize(dir: File): Long {
        if (!dir.isDirectory) return 0L
        var total = 0L
        dir.listFiles()?.forEach { file ->
            total += if (file.isDirectory) dirSize(file) else file.length()
        }
        return total
    }

    private fun deleteContents(dir: File) {
        if (!dir.isDirectory) return
        dir.listFiles()?.forEach { file ->
            runCatching {
                if (file.isDirectory) file.deleteRecursively() else file.delete()
            }
        }
    }
}
