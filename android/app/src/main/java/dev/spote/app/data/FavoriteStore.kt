package dev.spote.app.data

import android.content.Context
import androidx.core.content.edit
import java.util.concurrent.ConcurrentHashMap

/** Favoritas de pistas de catálogo que todavía no están en SQLite. */
object FavoriteStore {

    private const val PREFS = "spote.favorites"
    private const val KEY = "keys"

    private var prefs: android.content.SharedPreferences? = null

    /**
     * Set concurrente: antes era un `linkedSetOf` mutable leído y escrito desde
     * varios hilos sin sincronización (carreras al toquear favorito desde la UI
     * y desde corrutinas de catálogo a la vez).
     */
    private val keys = ConcurrentHashMap.newKeySet<String>()
    private val lock = Any()

    fun init(context: Context) {
        synchronized(lock) {
            if (prefs != null) return
            val store = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            prefs = store
            keys.clear()
            keys.addAll(store.getStringSet(KEY, emptySet()).orEmpty())
        }
    }

    fun isFavorite(key: String): Boolean = keys.contains(key)

    fun toggle(key: String): Boolean = synchronized(lock) {
        val added = keys.add(key)
        if (!added) keys.remove(key)
        prefs?.edit { putStringSet(KEY, keys.toSet()) }
        added
    }

    fun remove(key: String) {
        if (keys.remove(key)) {
            synchronized(lock) {
                prefs?.edit { putStringSet(KEY, keys.toSet()) }
            }
        }
    }
}
