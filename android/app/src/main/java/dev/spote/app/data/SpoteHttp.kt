package dev.spote.app.data

import java.util.concurrent.TimeUnit
import okhttp3.ConnectionPool
import okhttp3.OkHttpClient

/**
 * Cliente HTTP compartido por toda la app.
 *
 * Antes cada módulo (catálogo, portadas, letras, NewPipe, descargas, salas)
 * instanciaba su propio OkHttpClient: siete pools de conexiones y siete
 * dispatchers compitiendo por los mismos sockets. Aquí vive el único cliente
 * base; los clientes concretos derivan con [OkHttpClient.newBuilder], que
 * reutiliza el pool de conexiones y el dispatcher y solo ajusta timeouts.
 */
object SpoteHttp {

    private const val MAX_IDLE_CONNECTIONS = 8
    private const val KEEP_ALIVE_MINUTES = 5L

    val client: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .writeTimeout(30, TimeUnit.SECONDS)
            .callTimeout(60, TimeUnit.SECONDS)
            .retryOnConnectionFailure(true)
            .followRedirects(true)
            .followSslRedirects(true)
            .connectionPool(
                ConnectionPool(MAX_IDLE_CONNECTIONS, KEEP_ALIVE_MINUTES, TimeUnit.MINUTES),
            )
            .build()
    }
}
