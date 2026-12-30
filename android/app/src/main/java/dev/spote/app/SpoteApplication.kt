package dev.spote.app

import android.app.Application
import android.content.Context
import android.os.Build
import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.memory.MemoryCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.crossfade
import dev.spote.app.data.SpoteHttp
import dev.spote.app.logging.ActionLog
import dev.spote.app.remote.RemoteResolver
import okio.Path.Companion.toPath

class SpoteApplication : Application(), SingletonImageLoader.Factory {

    /**
     * ImageLoader global de Coil: caché de disco de 150 MB en
     * `cacheDir/image_cache`, caché de memoria al 25 % del heap, red por el
     * [SpoteHttp.client] compartido y crossfade activo en toda la app.
     */
    override fun newImageLoader(context: Context): ImageLoader {
        return ImageLoader.Builder(context)
            .components {
                add(OkHttpNetworkFetcherFactory(callFactory = { SpoteHttp.client }))
            }
            .memoryCache {
                MemoryCache.Builder()
                    .maxSizePercent(context, MEMORY_CACHE_PERCENT)
                    .build()
            }
            .diskCache {
                DiskCache.Builder()
                    .directory(context.cacheDir.resolve(IMAGE_CACHE_DIR).absolutePath.toPath())
                    .maxSizeBytes(IMAGE_CACHE_BYTES)
                    .build()
            }
            .crossfade(true)
            .build()
    }

    override fun onCreate() {
        super.onCreate()
        ActionLog.install(this)
        ActionLog.log(
            "app.start",
            "version" to BuildConfig.VERSION_NAME,
            "sdk" to Build.VERSION.SDK_INT,
            "device" to Build.MODEL,
            "mock" to BuildConfig.USE_MOCK_DATA,
        )
        // NewPipeExtractor necesita su Downloader antes del primer search/resolve.
        runCatching { RemoteResolver.init(this) }
    }

    private companion object {
        const val IMAGE_CACHE_DIR = "image_cache"
        const val IMAGE_CACHE_BYTES = 150L * 1024L * 1024L
        const val MEMORY_CACHE_PERCENT = 0.25
    }
}
