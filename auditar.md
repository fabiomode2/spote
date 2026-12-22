# Auditoría de spote

Documento de trabajo: metodología, lo confirmado con evidencia, lo pendiente y
las propuestas de simplificación. Fecha de la sesión: HEAD `9436800` (`main`).

---

## 1. Estado del repo al empezar

- `git status` **limpio**: no había cambios sin commitear ni ficheros sin
  seguimiento. Lo auditado es exactamente `9436800`.
- Workspace Rust 0.5.9, edition 2021, `rust-version = 1.82`.
- 108 ficheros `.rs` (~76.8k líneas) + 78 `.kt` en `android/` (~19k líneas).

| crate | ficheros | líneas |
| --- | --- | --- |
| `tui` | 52 | 36 564 |
| `core` | 32 | 29 278 |
| `server` | 17 | 5 939 |
| `mini` | 3 | 1 789 |
| `protocol` | 2 | 1 053 |
| `android` | 2 | 856 |

### Baseline objetivo (medido, no supuesto)

| comprobación | resultado |
| --- | --- |
| `cargo clippy --workspace --all-targets` | **0 warnings** |
| `cargo test --workspace --all-targets` | **todo verde** salvo mi repro temporal (515 `#[test]`) |
| `cargo fmt --all --check` | **174 desviaciones** (no se aplica rustfmt; la CI no lo comprueba) |
| `.unwrap()` / `.expect(` | 398 / 326 (casi todos en tests) |
| `let _ =` y `.ok()` (errores silenciados) | 392 |

Clippy limpio con `-D warnings` en CI es un dato bueno: el proyecto tiene
disciplina de compilador. Los 392 errores silenciados son el contrapunto: el
código compila, pero muchas rutas de fallo no dejan rastro.

### Funciones gigantes

| líneas | sitio |
| --- | --- |
| ~689 | `crates/tui/src/app/input.rs:15` `on_key` |
| ~569 | `crates/tui/src/app/keymap.rs:124` `hints` |
| ~437 | `crates/tui/src/ui/lists.rs:4` |
| ~323 | `crates/tui/src/app/actions.rs:350` `perform` |
| ~303 | `crates/tui/src/app/actions.rs:47` `on_mouse` |
| ~274 | `crates/tui/src/app/mod.rs:1497` `App::new` |
| ~264 | `crates/tui/src/ui/mod.rs:59` `draw_frame` |

---

## 2. Metodología

1. **Mapa primero**: `docs/arquitectura.md`, `README.md`, manifests, tamaños.
2. **Baseline objetivo** antes de opinar (tabla de arriba).
3. **Los bugs del operador, con repro antes de teorizar**: un test que dibuja en
   un `Buffer` y compara colores celda a celda. Cuesta 0.2-6 s, es determinista
   y no necesita terminal. Ambos bugs se reprodujeron en rojo antes de tocar
   una línea.
4. **Auditoría paralela por subsistemas** (cinco agentes de solo lectura, un
   informe por área): streaming/procesos, biblioteca/SQL/config,
   `tui/app`, `tui/ui`+`viz`, y servidor+protocolo+Android+CI.
5. **Verificación propia**: ninguna afirmación entra aquí sin que yo haya leído
   el código citado. Las que no he verificado están en el §9, marcadas.
6. **Clasificación**: CRÍTICO (pierde datos / panic / seguridad), ALTO (fallo
   funcional), MEDIO (fragilidad, fugas, rendimiento), BAJO (ruido, duplicación).

---

## 3. Arquitectura, en una página

```
protocol  →  tipos compartidos, sin I/O (TrackRef, salas, cola, mini)
core      →  SQLite (Library), descargas (Downloader), streaming (stream.rs),
             letras (LRCLIB/YouTube/ASR/alineado), MPRIS, arte/paleta, config
server    →  spoted: presencia, salas, cola autoritativa, sync de biblioteca
tui       →  binario spote: App (estado) + ui (dibujo) + viz (efectos) + workers
mini      →  ventana egui opcional, cliente del socket NDJSON de la TUI
android   →  uniffi + Compose, reutiliza core
```

Regla declarada en `docs/arquitectura.md`: **la UI solo lee estado y escribe
acciones; todo lo que bloquea vive en un worker**. El frame tiene ~16 ms.

Esa regla es la mejor idea del proyecto y su mayor deuda: se rompe en los cuatro
sitios que documenta el §4.1 (SQLite y `stat()` dentro de `draw` y dentro de los
manejadores de teclado), y el estado se replica a mano de `cfg` a `App` campo a
campo, que es la raíz del bug de la tecla `b`.

Ciclo por frame:

```
tick() → 18 poll_* (player, stream, stream_cache, search, downloads, mv, art,
         lyrics, song_map, spotify, social, mpris, mini, artist_backfill, ...)
      → ui::draw(app, buf, area)      (dibujo sobre Buffer)
tecla/ratón → on_key / on_mouse → perform(Action)
```

---

## 4. Hallazgos verificados

### 4.1 TUI · dibujo: I/O bloqueante dentro del frame

Es la violación más repetida de la regla de arquitectura.

| # | sitio | qué bloquea |
| --- | --- | --- |
| H-03 | `crates/core/src/library.rs:1603` desde `crates/tui/src/ui/lists.rs:158` | `playlist_cover()`: SELECT de toda la lista + un `stat()` por pista, **por frame** |
| H-04 | `crates/core/src/library.rs:64` desde `ui/lists.rs:314,656` y `ui/albums.rs:362,368` | `playable()` = `Path::exists()`: un `stat()` por fila visible y frame (y dos en `albums.rs`, porque se llama dos veces para la misma fila) |
| H-05 | `crates/tui/src/ui/art.rs:212` → `app/mod.rs:5304` `ensure_art()` | consultas SQLite y, si no hay arte, `lib.albums()` (GROUP BY de toda la tabla con subconsulta por fila) **dentro del callback de dibujo** |
| H-06 | `crates/tui/src/app/input.rs:12,37,49,72,84,99,109,132,144` | `refresh_view()`: hasta 500 `TrackRow` + FTS, en el hilo de eventos; con `busy_timeout(3 s)` de `Library` el peor caso son 3 s antes de pintar |
| H-07 | `crates/tui/src/app/mod.rs:2263` (`poll_stream`) | `upsert_track` + `set_source` por cada `StreamEvent::Resolved`, con el error de `upsert_track` descartado (`if let Ok(..)` sin `else`) |

Consecuencia típica: al cambiar de pestaña o escribir en el buscador, la UI
hace SQLite y syscalls, y los efectos pierden frames. La caché corta que
menciona `docs/arquitectura.md` no cubre ninguna de estas cinco rutas.

**Arreglo**: mover el refresco a un worker con canal (como ya hacen
`ArtWorker`/`LyricsWorker`), cachear la portada de lista al abrirla, derivar
`playable()` de `status == Ready` (la existencia real la comprueba el escaneo), y
un hilo escritor único para las escrituras de `poll_*`.

### 4.2 TUI · estado: ajustes que se pierden (clase de bug del operador)

Tres teclas movían el espejo de `App` sin tocar `cfg`, así que el cambio se
perdía al salir y la fila de Ajustes seguía enseñando el valor viejo:

| tecla | campo | estado |
| --- | --- | --- |
| `b` | `viz_background` | **arreglado** (H-02) |
| `z` | `list_cards` | **arreglado** (`set_list_cards`) |
| `i` | `zen` | **arreglado** (`set_zen` ahora guarda) |

Queda el patrón: el valor vive en dos sitios (`App` y `cfg.ui`) y cada atajo
decide si copia. **Arreglo estructural**: que ningún campo de `App` duplique
`cfg.ui`; setters únicos que escriban ambos y marquen `cfg_dirty`.

### 4.3 TUI · workers y concurrencia

**H-08 · ALTO · Una portada elegida se puede perder para siempre**
`crates/tui/src/fetch.rs:581`

```rust
while let Ok(CoverJob::Search { query_id, query }) = job_rx.try_recv() {
    latest = (query_id, query);
}
```

`try_recv()` **extrae** el mensaje: si el siguiente es un `CoverJob::Apply`, el
patrón no casa, el valor se dropea y el job desaparece. `CoverSearchState::applying`
se queda en `true` para siempre (Enter ya no aplica, la UI dice «descargando la
portada…» sin timeout). Es pérdida silenciosa de una acción del usuario.
**Arreglo**: `match` con `Ok(other) => { resto = Some(other); break }`, o dos
canales separados.

**H-09 · ALTO · Los comandos sociales se tiran durante la reconexión**
`crates/tui/src/social.rs:205`: en el backoff tras perder el WS se consumen y se
ignoran `Chat`, `QueueAdd`, `Control`, `CreateRoom`, `AddFriend`, `Invite`,
`Kick`. La UI ya mostró el toast de éxito. Combinado con
`let _ = self.commands.send(command)` (`social.rs:100`), no queda ni rastro.

**H-10 · MEDIO · El debounce de 180 ms también frena órdenes explícitas**
`crates/tui/src/app/mod.rs:2562`: el mismo guard que protege del autorepeat del
terminal se aplica a `MprisCommand::Play/Pause` y a `apply_room_state`. Un `Play`
del escritorio 180 ms después de un espacio local se descarta sin reintento.

**H-11 · MEDIO · Canales sin cota en todos los workers**
`fetch.rs:29,182,563,735,901,1050,1298`, `spotify_jobs.rs:47`, `social.rs:81`,
`crates/core/src/mpris_server.rs:174`, `crates/core/src/player.rs:81`. El
servidor sí acota (`ws.rs:29`, 64). La TUI no: si el dibujo se atasca, el worker
de arte acumula `CoverArt` + PNG sin techo, y los snapshots MPRIS se encolan
(la semántica correcta es «solo el último importa» → `watch`/`channel(1)`).

**H-12 · MEDIO · `.spawn(...).ok()` en ocho workers**
Si el hilo no arranca, el worker existe, nunca responde y la UI se queda
«buscando…» sin log ni toast (`fetch.rs:45`, `system_media.rs:41-55`,
`audio.rs`, `social.rs`, `spotify_jobs.rs`...).

### 4.4 core · procesos y audio

**H-13 · CRÍTICO · El worker de streaming puede colgarse para siempre**
`crates/core/src/stream.rs:1965`

```rust
let stdout = stdout_reader.join().unwrap_or_default();
```

Tras `kill_tree` (SIGTERM al grupo + SIGKILL solo al padre), si un nieto ignora
SIGTERM y conserva el pipe, `read_to_end` no ve EOF y `join()` no vuelve. El
hilo `spote-stream` es el único consumidor de la cola: a partir de ahí ningún
`resolve` se procesa y la UI se queda en «cargando» sin cancelación posible. No
hay timeout ni escalada a SIGKILL del grupo.
**Arreglo**: `kill(-pid, SIGKILL)` tras la gracia y `join` con deadline.

**H-14 · ALTO · Descarga duplicada descartada en silencio**
`crates/core/src/downloader.rs:263`

```rust
if !begin_job(&self.inflight, &key) {
    return;
}
```

Si ya hay un trabajo para esa clave no se emite `Progress`, ni `Failed`, ni
`Done`. Y ocurre por diseño: `poll_stream_cache` (`app/mod.rs:2418`) descarga la
misma pista 15 s después de empezar a streamearla. Si el usuario pulsa
«descargar» en ese hueco, la entrada de cola se queda con `path: None` (no suena)
y el toast ya dijo «descargando y en cola».

**H-15 · ALTO · Cola de PCM sin cota: la canción entera acaba en RAM**
`crates/core/src/audio.rs:530`

```rust
while let Ok(chunk) = src.chunks.try_recv() {
    queued.push_back(chunk);
}
```

`ffmpeg` decodifica a velocidad de disco; este bucle vacía el `sync_channel(16)`
entero a un `VecDeque` sin límite, así que el backpressure no existe. 4 min ≈
10 MB; un podcast de 3 h ≈ 475 MB.

**H-16 · ALTO · `ffprobe`/`ffmpeg` sin timeout ni kill en dos rutas**
`downloader.rs:1064` (`ffprobe` en la ingesta, `Command::output()` sin límite) y
`audio_map.rs:231-255` (`analyze_file`: un `?` entre el `spawn` y el `wait`
deja el hijo vivo/zombi, y no hay timeout). El worker `spote-song-map` se queda
bloqueado para siempre en el primer fichero problemático.

**H-17 · ALTO · Watchdog de descarga que mata solo al padre**
`downloader.rs:752,773`: no hay `process_group(0)` (a diferencia de
`stream.rs:1906`, que documenta este mismo bug), así que el `ffmpeg` nieto
sobrevive al `kill` del yt-dlp y sigue escribiendo el `.opus`; al final
`download()` acepta el fichero con solo `exists()`. Fichero truncado guardado
como fuente `Ready`.

**H-18 · ALTO · `panic = "abort"` + `.expect()` en el arranque de cuatro hilos**
`Cargo.toml:48` + `stream.rs:310`, `downloader.rs:247`, `audio.rs:435`,
`system_media.rs:70`, `spotify.rs:41`. Un `spawn` fallido (RLIMIT_NPROC,
contenedor sin `/proc`) aborta el proceso entero en el primer segundo.

**H-19 · MEDIO · MPRIS bloquea el arranque y no tiene salida limpia**
`mpris_server.rs:182-199`: `recv_timeout(2 s)` y, si expira, **`join()` sin
timeout** justo después. El `Drop` (`:223-229`) también hace `join()` sin
límite. El canal de snapshots es `unbounded` (`:174`) y la UI empuja uno cada
250 ms.

**H-20 · MEDIO · Caché de streams sin poda**
`stream.rs:1820`: un fichero por clave en `~/.cache/spote/stream` y nada los
borra; `file_cache_store` solo elimina entradas cuyo fichero ya no está. La
caché de URLs sí caduca; la de ficheros no.

### 4.5 core/server · SQLite

**H-21 · ALTO · `purge_history` borra de una tabla que no existe**
`crates/server/src/db.rs:401`

```rust
let events = conn.execute("DELETE FROM play_event WHERE ts < ?1", [cutoff])?;
```

La tabla es `play_events` (`db.rs:101`, `:928`). La sentencia devuelve siempre
`no such table`, así que la función entera falla y el único consumidor lo reduce
a un `tracing::warn!` una vez al día (`state.rs:65-69`): **la retención de
eventos nunca se aplica** y la tabla crece para siempre. El chat sí se purga
(autocommit, sentencia anterior). Hay una tabla `play_event` en
`core/src/library.rs:305`, que es de donde vino el nombre.
**Arreglo**: nombre correcto, transacción y un test que inserte un evento viejo
y compruebe el borrado.

**H-22 · MEDIO · Escrituras multi-tabla sin transacción**
`db.rs:315-343` (`login`: users + user_presence + sessions), `db.rs:466-474`
(`add_friend`: dos INSERT), `core/src/library.rs:1761` (`delete_playlist` +
`hide_tracks`), `library.rs:732-805` (`merge_duplicates`: un `merge_track` con su
propia transacción por pareja, así que un estado a medias es válido y visible).
Un fallo en el segundo INSERT de `login` deja un usuario sin fila en
`user_presence`, y como `list_users` hace JOIN, **el usuario desaparece** sin
camino de reparación.

**H-23 · MEDIO · Trigger FTS en cualquier UPDATE de `track`**
`library.rs:339`: `AFTER UPDATE ON track` (sin `OF title, artist, album`)
reescribe la fila FTS también en `set_art`, `toggle_favorite`,
`set_album_artist`, `remove_from_library`. El backfill de portadas reescribe el
índice completo una vez por pista.

**H-24 · MEDIO · Self-join sin índice en `art_url` en cada arranque**
`library.rs:828`, dentro de `Library::open`. Sin `idx_track_art_url`, 10 000
pistas son ~100 M comparaciones bloqueando el arranque.

**H-25 · MEDIO · `Config::load` convierte cualquier error en defaults y el siguiente `save` pisa lo bueno**
`config.rs:537` `Err(_) => Self::default()`. Un `EACCES` o un I/O error devuelve
defaults sin avisar (el caso «TOML inválido» sí avisa y hace backup). El usuario
toca cualquier ajuste y `save()` escribe encima `server.token`, `server.invite`
y `server.client_key`.

**H-26 · MEDIO · `load()` escribe en disco y decide la migración por substring**
`config.rs:510-528`: `if valid && !text.contains("[ui.layout]")` → un comentario
que mencione `[ui.layout]` desactiva la migración; y el `let _ = cfg.save()` de
dentro, si falla, hace que la migración se reintente y **reimponga el layout por
defecto en cada arranque** (el editor `E` no conserva nada).

**H-27 · MEDIO · Membresía sin rol en el control de la sala**
`crates/server/src/service.rs:383-389`: `control()` solo llama a
`ensure_member()`. `Role`, `room_members.role` y `Room::host_id` no se consultan
aquí (sí en `add_member`/`kick_member`), así que **cualquier invitado** puede
`Pause`/`Next`/`Seek` y cortar la reproducción del host. El rol es decorativo.

**H-28 · MEDIO · Metadatos de pista sin filtro de bidi/zero-width**
`service.rs:738` (`validate_optional_text`) solo comprueba `char::is_control`,
mientras `validate_text` (`:707`) sí usa `is_deceptive_format`. El chat está
protegido; `track.title`, `track.artist`, `track.album`, `playlist.name` y
`playlist.description` no. Un invitado puede publicar una pista cuyo «artista»
invierte el orden de lectura en la terminal del host: exactamente el ataque que
el comentario de `service.rs:210` dice haber cerrado para el chat.

**H-29 · MEDIO · Resta sin saturar sobre un `anchor_ms` que viene de la red**
`crates/protocol/src/lib.rs:133`: `(server_now - self.anchor_ms).max(0)` con
`anchor_ms: i64` deserializado sin cota. Con `i64::MIN` desborda: panic en debug
y wrap en release. La versión Kotlin sí satura (`SocialModels.kt:145`), así que
el contrato ya diverge entre clientes.

**H-30 · MEDIO · `Column`/límites inconsistentes en el FFI de Android**
`crates/android/src/lib.rs:451`: `tracks_without_art(limit as usize)` sin
`min(MAX_LIST_LIMIT)`, cuando `recent`/`all_tracks`/`search` sí lo aplican
(`:233,241,249`). `RustBridge.kt` pasa `limit.toUInt()`: un `Int` negativo se
convierte en ~4 000 millones y materializa la tabla entera por FFI (OOM).

### 4.6 TUI · dibujo y efectos: coste por celda y dos bombas

**H-38 · CRÍTICO · SQLite + dos `stat()` por pista y por frame en la ficha de álbum**
`crates/tui/src/ui/detail.rs:920-926`

```rust
let ready = page.tracks.iter().filter(|track| {
    app.lib.local_path(&track.key).is_some_and(|path| path.exists())
}).count();
```

`local_path()` (`library.rs:968`) ya hace `track_by_key()` (consulta SQL) **y** un
`path.exists()`; el llamante repite `.exists()`. Un álbum de 20 pistas son ~20
consultas y ~40 `stat()` por frame, a 60 fps. El mismo patrón en
`detail.rs:1058` y `overlays.rs:1608`.

**H-39 · ALTO · La portada se redibuja con `mix_oklab`+`ramp_at` por celda**
`ui/art.rs:259-335`: por celda 1-2 `ramp_at` (cada uno es un `mix_oklab` con 6
`powf` y 6 `cbrt`), 1-2 `mix_oklab` más y un `put()` (`set_stringn`, que resuelve
grafemas). Una portada de 40×20 son ~2 400 conversiones OKLab y 800
`set_stringn` por frame, en la pestaña por defecto. Sólo cambia al cambiar de
pista: pide LUT por `(pal, modo, recorte)`.

**H-40 · ALTO · `draw_cover_search` encola una descarga de portada por frame**
`ui/overlays.rs:726-740`: sin dedupe ni «en vuelo», y el canal de arte es
`std::sync::mpsc::channel()` sin tope (`fetch.rs:182`). Mientras la vista previa
no llega se encolan 60 peticiones/s de la misma URL.

**H-41 · ALTO · `expect()` en la ruta de dibujo**
`ui/now.rs:511` `app.lyrics.as_ref().expect("la letra estaba cargada")`, después
de llamar a `draw_lyrics_toolbar(app: &mut App)`. La invariante no está en el
tipo: cualquier mutación futura del toolbar es un panic en el hilo de dibujo con
el terminal en raw mode.

**H-42 · ALTO · Resta `u16` sin saturar que puede tumbar el render**
`ui/now.rs:377` `let mut y = rect.y + rect.height / 2 - 2;`. `rect` llega con
`height.saturating_sub(1)` (`now.rs:132`), así que una zona de contenido de 1
fila (terminal baja) da `height == 0` → underflow: panic en debug, `y = 65533` en
release. **Es el único panic que considero alcanzable hoy con la geometría
real**, y sólo en debug.

**H-43 · MEDIO · El hitbox de la portada tapa el `PlayPause`**
`ui/now.rs:66` registra `art_rect → PlayPause`; `ui/now.rs:75` registra
`area → CenterArt` y `area` contiene a `art_rect`. Como el último registro gana
(`app/mod.rs:493`), en foco de portada el clic sobre ella **nunca** reproduce.

**H-44 · MEDIO · La letra se re-envuelve entera cada frame**
`ui/now.rs:537`: `wrapped` + `heights` se recalculan por frame (60+ `Vec<String>`
y 60+ `String` para pintar ~15 filas); sólo cambia con ancho/zoom/texto.

**H-45 · MEDIO · `normalize()` + `to_uppercase()` por frame en el escenario**
`ui/now.rs:1387`: `normalize` recorre la cadena dos veces y hace **11
`String::replace`**, por frame, para una línea de letra que no ha cambiado.

**H-46 · MEDIO · `seal_frame` recorre la pantalla entera cada frame**
`ui/mod.rs:329`: ~10 000 `cell_mut` por frame para un problema que, según su
propio comentario, sólo aparece «en la primera fila tras limpiar». Debería ir
sólo tras `Resize`/`hard_clear`.

**H-47 · MEDIO · Clonado de estado grande dentro del bucle de dibujo**
`ui/detail.rs:276` (`app.artist.clone()`), `:826` (`app.album_page.clone()`),
`ui/overlays.rs:631,1276,1479`, `ui/wrapped.rs:8`, `ui/now.rs:861`,
`ui/lists.rs:290`: perfiles completos y `Vec<TrackRow>` clonados una vez por
frame sólo para sortear el préstamo mutable de `app`.

**H-48 · MEDIO · `viz` con `#![allow(dead_code)]` escondiendo código muerto**
`viz/mod.rs:1`, `viz/effects.rs:1`: `dots.rs` entero (171 líneas, sin
llamantes), `Layer::blit_char`, `VizCtx::aspect`, `Mask::Band`,
`Blend::Overlay` y el segundo mecanismo de rotación (`STRIP`, `strip_index`,
`next_preset`, `prev_preset`, `viz/mod.rs:507-531`, cero llamantes en
producción). Tres catálogos de presets solapados (14/9/5).

**H-49 · MEDIO · Refactor a medias con valores calculados y tirados**
`let _ = base;` (`effects.rs:229`), `let _ = t;` (`:285`), `let _ = consumed;`
(`:656`), `let _ = cx;` (`:1320`), `let _ = position;` (`ui/settings.rs:161`),
`let _ = logo_style;` (`ui/chrome.rs:9`). Y en `Flame`
(`effects.rs:641`) `((y+2)*w + x).min(len-1)` enmascara un índice **fuera de
rango**: la fila del borde inferior de la llama lee la última celda del buffer
en vez de cero.

**H-50 · MEDIO · `mosaic::draw` clona toda `Fx` por frame**
`ui/mosaic.rs:11` `let fx = app.cfg.ui.fx.clone();` (~12 `String`), y muta
`mosaic_beat_hit`/`mosaic_beat_env` desde el render.

### 4.7 Higiene y duplicación

**H-31 · `cargo fmt` no se aplica**: 174 desviaciones; la CI no lo comprueba.
Un `cargo fmt` hoy genera un diff enorme, así que nadie lo hace y la deriva
crece. **Arreglo**: un commit de solo-formato y `cargo fmt --all -- --check` en CI.

**H-32 · `request_redraw()` está vacío y se llama 10 veces**
`crates/tui/src/app/settings.rs:425`. El hook no hace nada: el bucle repinta
siempre. O se borra, o se implementa con un `needs_draw` que el `event_loop`
consuma (hoy se repinta a 20 Hz en reposo sin necesidad).

**H-33 · Campos de config que nadie lee**
`config.rs`: `ui.vcenter` (duplicado de `ui.layout.vcenter`, que es el que se
usa), `player.prefetch`, `download.format`, `download.update_ytdlp` — verificado
por grep: cero consumidores. Prometen ajustes que no existen.

**H-34 · `setup.rs` duplicado entre crates**
`crates/server/src/setup.rs` (179 líneas) y `crates/tui/src/setup.rs` (382): el
mismo `SetupLink`, la misma validación y el mismo parseo, en dos sitios que
pueden divergir. Su sitio es `crates/protocol`.

**H-35 · `now_ms()` clonado tres veces** (`app/mod.rs:6050`, `social.rs:831`,
`spotify_jobs.rs:422`) — tres funciones idénticas.

**H-36 · Código muerto en el cliente social**: un GET a `/api/v1/time` tras cada
reconexión cuyo resultado se descarta (`social.rs:210`, `let _ = time;`), más
`let _ = server_time;` y `last_now`.

**H-37 · `b`/`B`/`c`/`C`/`l`/`t`/`a`/`i`/`x` con dos significados según el
contexto**, y `C` es alias exacto de `l` (ambos alternan el foco de letra). La
tabla de ayuda declara ser «fuente única de leyendas» (`keymap.rs:1`) pero las
teclas viven en `input.rs`: nada impide que diverjan, y de hecho la ayuda lista
`t`, `i`, `a` y `x` dos veces con acciones incompatibles y sin contexto.

---

## 5. Simplificaciones propuestas (orden de retorno)

1. **Un solo `enum VizMode`** (`Off | Strip | Background | Fullscreen | Zen`) en
   lugar de `show_viz` + `zen` + `fullscreen` + `viz_background` +
   `cfg.ui.zen_style` + `cfg.ui.fx.fullscreen_backdrop` + `cfg.ui.layout.viz` +
   `cfg.ui.viz_enabled`. Es la raíz de H-02 y de la mitad de las ramas de
   `draw_frame` (que hoy decide 4 veces «¿dónde va el efecto?»).
2. **Un setter por ajuste, sin espejos manuales**: `App` deja de duplicar
   `cfg.ui.*`; matar la clase de bug de §4.2.
3. **Un `reset_track_state()`** en vez de los seis bloques que limpian
   subconjuntos distintos de arte/ganancia/recorte (`mod.rs:2087,2210,3030,5730`,
   `context.rs:34`, `spotify.rs:58`).
4. **`SettingRow` como tabla de datos**: 47 variantes × seis `match` (~330
   líneas) pasan a una `const` de la que se derivan `ALL`, `label`, `hint`,
   `section`, `adjustable` y `toggle`. Añadir un ajuste hoy son seis ediciones.
5. **Un ejecutor de procesos externos** (`core/src/proc.rs`):
   `stream::run_with_timeout` ya resuelve grupo de procesos, timeout, lectores y
   cancelación; `downloader::download` (170 líneas con watchdog, `Mutex<Vec<u32>>`
   y `Command::new("kill")`), `audio::spawn_*` y `audio_map::analyze_file`
   reimplementan versiones peores. Arregla H-16, H-17 y los zombis de golpe.
6. **Un solo lector de PCM**: `stream::read_pipe`, `audio::read_pcm` y
   `audio_map::drain` son tres versiones de lo mismo; `PcmDecoder` está escrito
   dos veces.
7. **Borrar `crates/core/src/mpris.rs`** (70 líneas): `system_media.rs` ya
   controla cualquier reproductor MPRIS con conexión persistente y timeouts.
   Hay tres implementaciones del mismo cliente MPRIS en el repo.
8. **Una sola `tracks()`** para `recent`/`all_tracks`/`favorites`/`album_tracks`/
   `playable` (cinco copias del mismo `prepare` + `query_map` + `collect`) y
   `recent` es literalmente `all_tracks` con otro `ORDER BY`.
9. **Unificar los tres parseos de `track_json`** (`db.rs:970,981,1282`) que hoy
   aplican tres políticas distintas al mismo dato corrupto (ignorar, fallar,
   degradar a vacío) — y dos de ellas se contradicen en el mismo fichero.
10. **Un solo canal de estado para la UI**: `status`, `toasts`, `lyrics_status`,
    `artist_status`, `social_status`, `album_page_status`, `mini_error`,
    `search.message`, `notice` son nueve strings con vidas distintas para el
    mismo concepto «qué está pasando».
11. **`Tab::index()`** duplica el orden de `Tab::ALL` a mano: insertar una
    pestaña en medio navega mal sin error de compilación.
12. **Android**: borrar la mitad «catálogo» de `crates/android/src/lib.rs`
    (~250 líneas + DTOs, cero llamadas desde Kotlin, que usa `CatalogClient`);
    `import_local`/`import_local_with_key` son idénticas; `seedDemo` es una
    entrada FFI de depuración en release.

---

## 6. Lo que está bien (y conviene no romper)

- **Clippy limpio con `-D warnings`** en todo el workspace, incluidos tests.
- **Seguridad del servidor bien pensada**: claves de cliente comparadas en
  tiempo constante por SHA-256, sesiones guardadas como hash con
  `client_key_fp` + `expires_at`, todas las consultas parametrizadas (cero
  `format!` con datos de usuario), token de WS solo por cabecera, `TraceLayer`
  que no registra cuerpos, y validación de texto con detección de bidi en el chat.
- **`flush_config` con debounce de 700 ms** y toast cuando falla (el resto del
  código debería copiar ese patrón).
- **Truncado por caracteres** (`truncate_chars`) en vez de `String::truncate`.
- **`seal_frame`** para el hueco de la primera fila tras imágenes Kitty: síntoma
  real de terminal, resuelto con un comentario que explica por qué.
- **Comentarios de «por qué»**: casi todos los `unsafe`, los `allow` y las
  rarezas llevan la explicación del bug que los motivó. Eso vale oro en una
  auditoría; el problema es cuando el comentario sobrevive al código.
- **Tolerancia a fallos de worker**: `poll_player` maneja `Lagged` rompiendo el
  bucle en vez de quedarse congelado.

---

## 7. Plan de acción sugerido

| prioridad | qué | por qué |
| --- | --- | --- |
| 1 | H-13 (join sin timeout) + H-18 (expects con `panic=abort`) | son los dos únicos fallos que dejan la app inservible hasta reiniciar |
| 2 | H-21 (`play_event`) + H-22 (transacciones) | retención rota y usuarios que desaparecen del JOIN |
| 3 | §4.1 completo (I/O fuera del frame) | es la causa raíz de los tirones y de los efectos que pierden frames |
| 4 | H-08, H-09, H-14 (pérdidas silenciosas de acciones) | el usuario ve éxito y no pasó nada |
| 5 | §4.2 + §5.1 (`VizMode` y setters) | mata la clase de bug que reportó el operador |
| 6 | H-15, H-20 (RAM y disco sin cota) | fallan a largo plazo, sin aviso |
| 7 | §5 (simplificación) | 1-4 son el 80 % del beneficio de limpieza |

---

## 8. Cambios aplicados (ronda de arreglos)

42 ficheros, `+1165 / -772`. `cargo clippy --workspace --all-targets -- -D
warnings` limpio y `cargo test --workspace --all-targets` en verde (526 tests,
13 nuevos). Un commit por área.

### Efectos y compositor (TUI)
- `Layer.row_bg` con el degradado por fila; el compositor pinta la celda entera,
  también bajo los glifos, y compone la tinta contra ese fondo. Desaparecen el
  parámetro `cover_bg` y `blit_viz_cover`. Tests: `cover_blit_pinta_…` y el de
  zen reforzado (H-01).
- `Flame` dejaba de leer fuera de rango (`(y+2)*w+x` con `min(len-1)`): la fila
  del borde propagaba la última celda del búfer.

### TUI · estado, teclas y workers
- `b` = fondo del visualizador (persistente y con toast); búsqueda manual de
  letra a `⇧L`; `z` y `i` también persisten. Tests de teclado (H-02).
- `request_redraw()` vacía y sus 11 llamadas, fuera.
- `toggle_play_command()` sin debounce para órdenes explícitas (MPRIS, mini,
  clic, sala); el debounce queda solo para la tecla.
- `now_ms()` único en `core::util` (había cuatro copias).
- `toggle_loop` pasa por `set_repeat_mode`; `Tab::index()` derivado de `ALL`
  con test; `wait_download` ya no gira en caliente; comentarios de ritmo
  corregidos.
- `expect` de worker de Spotify y de Tunebat, sustituidos por salida limpia.

### TUI · dibujo
- Panic latente de `draw_empty_now` con altura 0, cerrado con salida temprana.
- `expect("la letra estaba cargada")` en la ruta de dibujo, fuera.
- Hitbox de la portada ya no tapa `PlayPause` (orden de registro).
- `exists()` redundante fuera en tres sitios (se pagaban dos `stat` por pista).
- Hitboxes de `draw_room` medidos en caracteres, no en bytes.
- `blend_label`, `audio_gauge`/`draw_hbar` y `blit_art`/`draw_cached_art`
  unificados.
- `#![allow(dead_code)]` fuera de `viz/`: se van `dots.rs` (171 líneas),
  `blit_char`, `aspect`, la rotación paralela (`strip_index`/`next_preset`/
  `prev_preset`), `Effect::params`/`handle_key`, `Rng::sign` y `layer_summary`.
- `mosaic` ya no clona `FxCfg` por frame.

### core · procesos y audio
- Lectores de pipes con deadline (3 s) y escalada a `SIGKILL` del grupo: el
  worker de streaming ya no puede quedarse colgado (H-13). Un panic del lector
  se registra en vez de convertirse en "no devolvió ninguna URL".
- yt-dlp con `process_group(0)`; el watchdog mata el grupo y escala a `SIGKILL`
  tras 5 s; el fichero final se valida por tamaño (no solo `exists()`).
- `ffprobe` de ingesta y de `record` con timeout; `audio_map` con `ChildGuard`
  (kill+wait) y timeout proporcional a la duración.
- Cola de PCM acotada (64 chunks): el `sync_channel` vuelve a hacer de tope.
- `RATE`/`HOP` compartidos; fuera `Analyzer::rate` y `params_sensitivity`.
- `download()` devuelve `bool` y expone `is_busy()`; el descarte por duplicado
  deja rastro en el log.

### core/server · SQLite y config
- `purge_history` usa `play_events`, en transacción, con test (H-21).
- Transacciones en `login`, `add_friend` y `delete_playlist_with_tracks`.
- Trigger FTS `AFTER UPDATE OF title, artist, album` (+ `DROP TRIGGER` para que
  llegue a bases existentes) e índice `idx_track_art_url`.
- `recent()` delega en `all_tracks()`; `added_at` propaga el error.
- `Config::load`: `NotFound` da defaults; cualquier otro error avisa, deja copia
  `.toml.bak-<stamp>` y no destruye el fichero bueno. La migración de
  `[ui.layout]` mira la tabla parseada, no un substring, y los fallos de guardado
  avisan.
- Fuera los campos muertos `ui.vcenter`, `player.prefetch`, `download.format`,
  `download.update_ytdlp`.

### servidor, protocolo, android, scripts
- `has_terminal_hazards` único para chat **y** metadatos: un invitado ya no
  puede meter un `U+202E` en `track.artist` (H-28). El predicado se **estrecha**
  para no rechazar `U+200C`/`U+200D` (persa/índico y emojis compuestos): sin eso,
  un `🧑‍🎤` en el título daba 400.
- `RoomState::target_position` satura (H-29), con test.
- FFI de Android aplica `MAX_LIST_LIMIT` en las tres funciones que faltaban.
- `install.sh` exige el `.sha256` (escape `SPOTE_SKIP_VERIFY=1`) y usa
  `--proto '=https' --tlsv1.2`; fuera `sqlite3` y `passwd` del Dockerfile.
- `docs/arquitectura.md`: añadido `app/cover_search.rs`, que faltaba.

## 8-bis. Segunda ronda: la tinta de los efectos y la rampa

Segunda pasada sobre "en zen se ve blanquecino". Medido sobre las capturas del
operador (píxeles reales, no impresiones):

- Fondo del canvas: `(28..33, 28..34, 23..27)` en vez del negro de la app. El
  degradado usaba `ramp_at(0.10..0.16)`, que cae en la **tercera** parada de la
  rampa; con una paleta viva esa parada es cuatro veces más clara que `bg`, así
  que a pantalla completa el efecto inundaba la pantalla de un campo oliva.
- Tinta: `(196,201,66)` en los picos del braille… y `(211,222,202)` en cuanto
  el efecto usaba las paradas altas (VU, `clean`, `flame`, `dots` pintan sus
  picos en 0.92-0.98). Esas paradas son `text` mezclado con el acento: casi
  blanco.

**Causa de fondo**: `build_ramp` garantiza monotonía de luminancia mezclando el
paso que empata con **blanco**, hasta 8 veces. Con acentos de luminancia
parecida (una portada amarilla) empatan casi todos los pasos altos, así que
media rampa se iba a blanco y perdía la saturación. Los efectos, que pintan con
esa rampa, se veían como un velo.

Arreglos:

- `build_ramp` sube el **valor** (HSV) en vez de mezclar con blanco: mantiene
  tono y saturación y sigue separando los pasos.
- `INK_TOP = 0.72`: la tinta de los efectos se queda en la parte saturada de la
  rampa (que acaba en `secondary`, paso 8 de 12) y no toca el tramo del texto.
  Afecta a los 17 efectos de golpe, sin tocar sus llamadas.
- El degradado del canvas pasa a `ramp_at(t * 0.08)`, de `bg_deep` a `bg`: igual
  de oscuro que el resto de la app.

Tests: `la_tinta_no_llega_al_blanco_del_texto` (comprueba que el pico está por
debajo del texto y sigue saturado) y `el_fondo_del_canvas_es_tan_oscuro_como_la_app`.
Los dos se ponían rojos con el código anterior.

**Nota de operación**: el binario que el operador estaba ejecutando
(`~/.local/bin/spote`, 10-dic) es del tag `v0.5.9`, anterior a todo esto. Las
capturas lo delatan: dentro de las barras el fondo es `(11,11,16)`, el negro de
reserva del compositor viejo, que el código nuevo no puede producir.

## 9. Lo que se deja sin tocar (a propósito)

| asunto | por qué |
| --- | --- |
| Modelo de roles de sala (`control()` no exige host) | cambia la semántica de la función: es decisión de producto, no un bug objetivo |
| `merge_duplicates` con una transacción por pareja | refactor de 70 líneas con riesgo de bloqueo largo; merece su propia sesión |
| `ffmpeg -af astats` de `measure_peak` sin timeout | su duración es proporcional al fichero; un tope fijo rompería grabaciones largas |
| Columnas muertas del esquema (`playing`, `votes`, `updated_at`, `invite_code`) | necesitan migración y tocar protocolo y clientes |
| `enum VizMode` (9 banderas → 1) | rediseño de estado con cambio de comportamiento; la mitad barata (setters) ya está |
| I/O en el frame que no era redundante (`playlist_cover`, `ensure_art`, `refresh_view`, `LocalPath` con caché) | pide worker/canal e invalidación: cambio de arquitectura, no parche |
| Tres implementaciones de MPRIS (`mpris.rs`, `system_media.rs`, `mpris_server.rs`) | borrar una exige migrar `record`/`harvest` |
| `cargo fmt` (174 desviaciones) | un commit de solo formato, aparte, para no enterrar el diff semántico |
| Android/Kotlin (ViewModel en IO, R8, `MediaSessionService`, setup https), `mini`, CI con job de Kotlin | fuera del alcance de esta ronda; queda en §4 y §5 |

## 10. Cómo se ha verificado

- Cada hallazgo de §4 lleva fichero:línea y cita, leídos uno a uno.
- Los dos bugs del operador se reprodujeron en rojo con un test antes de tocar
  código, y quedan como tests de regresión verdes.
- Cada agente compiló su crate; la integración se cerró con
  `cargo clippy --workspace --all-targets -- -D warnings` y
  `cargo test --workspace --all-targets` (526 tests, 0 fallos).
- Sin `cargo fmt` a propósito, para que el diff enseñe solo cambios con
  intención.
