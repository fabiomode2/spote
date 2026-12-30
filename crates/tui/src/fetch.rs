//! Trabajos en segundo plano que nunca deben bloquear el render: portada,
//! letra y sondeo de MPRIS.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};

use spote_core::artwork::{decode_image, render_cover, ArtMode, CoverArt, Palette};
use spote_core::config;
use spote_core::lyrics::{LyricsCandidate, LyricsDoc, LyricsService};
use spote_core::spotify_api;
use spote_core::tunebat::{self, TunebatInfo};
use spote_core::util;
use spote_protocol::TrackRef;

// ---------------------------------------------------------------------------
// Búsqueda (Spotify con respaldo Deezer)
// ---------------------------------------------------------------------------

pub struct SearchWorker {
    requests: Sender<(u64, String)>,
    responses: Receiver<(u64, Result<spote_core::spotify_api::SearchAll, String>)>,
}

impl SearchWorker {
    pub fn start() -> Self {
        let (request_tx, request_rx) = std::sync::mpsc::channel::<(u64, String)>();
        let (response_tx, response_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("spote-search".into())
            .spawn(move || {
                while let Ok((id, query)) = request_rx.recv() {
                    let result = spotify_api::search_all(&query, 10).map_err(|err| err.to_string());
                    if response_tx.send((id, result)).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            requests: request_tx,
            responses: response_rx,
        }
    }

    pub fn search(&self, id: u64, query: String) {
        let _ = self.requests.send((id, query));
    }

    pub fn try_recv(&self) -> Option<(u64, Result<spote_core::spotify_api::SearchAll, String>)> {
        self.responses.try_recv().ok()
    }
}

// ---------------------------------------------------------------------------
// Portada
// ---------------------------------------------------------------------------

/// Para qué se pide el arte. La clasificación va explícita y no por tamaño:
/// una miniatura de álbum puede ser 18x9 y no debe pisar la portada grande.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtKind {
    Main,
    Thumb,
    Ambient,
    Artist,
}

#[derive(Debug, Clone)]
pub struct ArtRequest {
    pub key: String,
    pub url: Option<String>,
    pub local: Option<PathBuf>,
    /// Prefiere la portada remota (Spotify) sobre la miniatura local de
    /// yt-dlp. Si la remota falla, cae al fichero local.
    #[allow(dead_code)]
    pub prefer_url: bool,
    pub w: u16,
    pub h: u16,
    pub mode: ArtMode,
    pub kind: ArtKind,
}

#[derive(Debug)]
pub struct ArtResponse {
    pub key: String,
    pub palette: Option<Palette>,
    pub art: Option<CoverArt>,
    pub art_path: Option<PathBuf>,
    /// PNG original para el protocolo de imágenes de Kitty (portada full-res).
    pub png: Option<Vec<u8>>,
    pub png_size: Option<(u32, u32)>,
    pub w: u16,
    pub h: u16,
    pub mode: ArtMode,
    pub kind: ArtKind,
    pub error: Option<String>,
}

#[derive(Clone)]
struct SourceEntry {
    image: Arc<image::DynamicImage>,
    palette: Palette,
    path: Option<PathBuf>,
}

/// Topes de la caché de arte: cada entrada guarda una `DynamicImage` decodificada
/// o un PNG de hasta ~100 KB, así que sin tope la sesión crecía sin techo.
const MAX_CACHED_SOURCES: usize = 48;
const MAX_CACHED_RENDERS: usize = 256;
const MAX_CACHED_PNGS: usize = 128;

#[derive(Default)]
struct ArtCache {
    sources: HashMap<String, SourceEntry>,
    renders: HashMap<(String, ArtMode, u16, u16), CoverArt>,
    pngs: HashMap<(String, String, u16, u16), Vec<u8>>,
}

impl ArtCache {
    fn source(&self, key: &str) -> Option<SourceEntry> {
        self.sources.get(key).cloned()
    }

    fn put_source(
        &mut self,
        key: String,
        image: Arc<image::DynamicImage>,
        palette: Palette,
        path: Option<PathBuf>,
    ) {
        if self.sources.len() >= MAX_CACHED_SOURCES && !self.sources.contains_key(&key) {
            self.sources.clear();
        }
        self.sources.insert(
            key,
            SourceEntry {
                image,
                palette,
                path,
            },
        );
    }

    fn render(&self, key: &str, mode: ArtMode, w: u16, h: u16) -> Option<CoverArt> {
        self.renders.get(&(key.to_string(), mode, w, h)).cloned()
    }

    fn put_render(&mut self, key: &str, mode: ArtMode, w: u16, h: u16, art: CoverArt) {
        if self.renders.len() >= MAX_CACHED_RENDERS {
            self.renders.clear();
        }
        self.renders
            .insert((key.to_string(), mode, w, h), art);
    }

    fn png(&self, kind: &str, key: &str, w: u16, h: u16) -> Option<Vec<u8>> {
        self.pngs
            .get(&(kind.to_string(), key.to_string(), w, h))
            .cloned()
    }

    fn put_png(&mut self, kind: &str, key: &str, w: u16, h: u16, png: Vec<u8>) {
        if self.pngs.len() >= MAX_CACHED_PNGS {
            self.pngs.clear();
        }
        self.pngs
            .insert((kind.to_string(), key.to_string(), w, h), png);
    }
}

pub struct ArtWorker {
    big: Sender<ArtRequest>,
    thumbs: Sender<ArtRequest>,
    responses: Receiver<ArtResponse>,
}

impl ArtWorker {
    pub fn start() -> Self {
        let (big_tx, big_rx) = std::sync::mpsc::channel::<ArtRequest>();
        let (thumb_tx, thumb_rx) = std::sync::mpsc::channel::<ArtRequest>();
        let (response_tx, response_rx) = std::sync::mpsc::channel();
        let cache = Arc::new(Mutex::new(ArtCache::default()));
        spawn_art_thread("spote-art-main", big_rx, cache.clone(), response_tx.clone());
        spawn_art_thread("spote-art-thumbs", thumb_rx, cache, response_tx);
        Self {
            big: big_tx,
            thumbs: thumb_tx,
            responses: response_rx,
        }
    }

    pub fn request(&self, request: ArtRequest) {
        // Las miniaturas y el ambiente no deben retrasar la portada principal.
        if matches!(request.kind, ArtKind::Thumb | ArtKind::Ambient) {
            let _ = self.thumbs.send(request);
        } else {
            let _ = self.big.send(request);
        }
    }

    pub fn try_recv(&self) -> Option<ArtResponse> {
        match self.responses.try_recv() {
            Ok(response) => Some(response),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }
}

fn spawn_art_thread(
    name: &str,
    rx: Receiver<ArtRequest>,
    cache: Arc<Mutex<ArtCache>>,
    responses: Sender<ArtResponse>,
) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let client = reqwest::blocking::Client::builder()
                .user_agent(concat!("spote/", env!("CARGO_PKG_VERSION")))
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .ok();
            while let Ok(request) = rx.recv() {
                let response = process(&request, client.as_ref(), &cache);
                if responses.send(response).is_err() {
                    return;
                }
            }
        })
        .ok();
}

fn source_key(request: &ArtRequest) -> String {
    request
        .local
        .as_ref()
        .map(|path| path.to_string_lossy().to_string())
        .or_else(|| request.url.clone())
        .unwrap_or_else(|| request.key.clone())
}

/// Fuente decodificada y paleta, cacheadas por ruta/URL. El mismo cover se
/// reutiliza para la portada, la textura del mosaico y todas las miniaturas.
fn load_source(
    request: &ArtRequest,
    client: Option<&reqwest::blocking::Client>,
    cache: &Arc<Mutex<ArtCache>>,
) -> Option<(String, SourceEntry, Option<PathBuf>)> {
    let key = source_key(request);
    if let Ok(cache) = cache.lock() {
        if let Some(source) = cache.source(&key) {
            return Some((key, source.clone(), source.path.clone()));
        }
    }

    // El orden lo manda `prefer_url`: la portada del catálogo (oficial) gana a
    // la miniatura local, pero si la remota falla se cae a la local. Antes el
    // fichero local siempre iba primero y una miniatura de vídeo tapaba la
    // portada buena para siempre.
    let remote = |url: &str| -> Option<(image::DynamicImage, PathBuf)> {
        let path = cache_art_path(&request.key, url);
        if path.exists() {
            let image = std::fs::read(&path)
                .ok()
                .and_then(|bytes| decode_image(&bytes).ok())?;
            return Some((image, path));
        }
        // `file://` no necesita cliente http (lo usan tests y rutas locales).
        let bytes = match url.strip_prefix("file://") {
            Some(path) => std::fs::read(path).ok()?,
            None => download(client?, url).ok()?,
        };
        let image = decode_image(&bytes).ok()?;
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new("/tmp")));
        let _ = std::fs::write(&path, &bytes);
        Some((image, path))
    };
    let local_read = || -> Option<(image::DynamicImage, PathBuf)> {
        let path = request.local.as_ref()?;
        let image = std::fs::read(path)
            .ok()
            .and_then(|bytes| decode_image(&bytes).ok())?;
        Some((image, path.clone()))
    };
    let by_url = || request.url.as_deref().and_then(remote);
    let found = if request.prefer_url && request.url.is_some() {
        by_url().or_else(local_read)
    } else {
        local_read().or_else(by_url)
    };
    let (image, art_path) = match found {
        Some((image, path)) => (image, Some(path)),
        None => return None,
    };
    let palette = Palette::from_image(&image);
    let entry = SourceEntry {
        image: Arc::new(image),
        palette,
        path: art_path.clone(),
    };
    if let Ok(mut cache) = cache.lock() {
        cache.put_source(key.clone(), entry.image.clone(), entry.palette, art_path.clone());
    }
    Some((key, entry, art_path))
}

fn scaled_size(w: u32, h: u32, max: u32) -> (u32, u32) {
    if w <= max && h <= max {
        (w.max(1), h.max(1))
    } else {
        let scale = max as f32 / w.max(h) as f32;
        (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1))
    }
}

fn process(request: &ArtRequest, client: Option<&reqwest::blocking::Client>, cache: &Arc<Mutex<ArtCache>>) -> ArtResponse {
    let mut response = ArtResponse {
        key: request.key.clone(),
        palette: None,
        art: None,
        art_path: None,
        png: None,
        png_size: None,
        w: request.w,
        h: request.h,
        mode: request.mode,
        kind: request.kind,
        error: None,
    };

    let Some((source_key, source, art_path)) = load_source(request, client, cache) else {
        if response.error.is_none() {
            response.error = Some("sin portada".into());
        }
        return response;
    };
    response.art_path = art_path;
    if request.kind == ArtKind::Main {
        response.palette = Some(source.palette);
    }
    if request.mode != ArtMode::Off && request.w > 2 && request.h > 1 {
        let cached = cache
            .lock()
            .ok()
            .and_then(|cache| cache.render(&source_key, request.mode, request.w, request.h));
        let art = match cached {
            Some(art) => art,
            None => {
                let art = render_cover(
                    &source.image,
                    request.w,
                    request.h,
                    request.mode,
                    &source.palette,
                    0.0,
                );
                if let Ok(mut cache) = cache.lock() {
                    cache.put_render(&source_key, request.mode, request.w, request.h, art.clone());
                }
                art
            }
        };
        response.art = Some(art);
    }

    // PNGs cacheados por fuente. Antes cada miniatura decodificaba y
    // reencodeaba la imagen completa; con 10 filas visibles eso eran segundos.
    if request.kind == ArtKind::Thumb && request.mode == ArtMode::Plain {
        let cached = cache
            .lock()
            .ok()
            .and_then(|cache| cache.png("thumb", &source_key, 192, 192));
        let png = match cached {
            Some(png) => Some(png),
            None => {
                let thumb = source
                    .image
                    .resize_to_fill(192, 192, image::imageops::FilterType::Lanczos3);
                encode_png(&thumb).inspect(|png| {
                    if let Ok(mut cache) = cache.lock() {
                        cache.put_png("thumb", &source_key, 192, 192, png.clone());
                    }
                })
            }
        };
        if let Some(png) = png {
            response.png_size = Some((192, 192));
            response.png = Some(png);
        }
    }
    if request.kind == ArtKind::Main
        && request.mode == ArtMode::Plain
        && request.w >= 24
        && request.h >= 12
    {
        let cached = cache
            .lock()
            .ok()
            .and_then(|cache| cache.png("main", &source_key, 0, 0));
        if let Some(png) = cached {
            response.png_size = Some(scaled_size(source.image.width(), source.image.height(), 720));
            response.png = Some(png);
        } else {
            // No hace falta mandar 1000×1000 a la terminal: 720 px ya es más
            // que suficiente para cualquier celda y encodea mucho más rápido.
            let png_image = if source.image.width() > 720 || source.image.height() > 720 {
                source
                    .image
                    .resize(720, 720, image::imageops::FilterType::Lanczos3)
            } else {
                (*source.image).clone()
            };
            let size = scaled_size(source.image.width(), source.image.height(), 720);
            if let Some(png) = encode_png(&png_image) {
                if let Ok(mut cache) = cache.lock() {
                    cache.put_png("main", &source_key, 0, 0, png.clone());
                }
                response.png_size = Some(size);
                response.png = Some(png);
            }
        }
    }
    // Retrato de artista: PNG al tamaño del hueco, con recorte central para
    // llenarlo sin deformar la cara. El arte half-block anterior queda de
    // respaldo para terminales sin imágenes.
    if request.kind == ArtKind::Artist
        && request.mode == ArtMode::Plain
        && request.w >= 12
        && request.h >= 6
    {
        let cached = cache
            .lock()
            .ok()
            .and_then(|cache| cache.png("artist", &source_key, request.w, request.h));
        let png = match cached {
            Some(png) => Some(png),
            None => {
                let (fitted, target) = resize_to_fit(&source.image, request.w, request.h);
                encode_png(&fitted).inspect(|png| {
                    if let Ok(mut cache) = cache.lock() {
                        cache.put_png(
                            "artist",
                            &source_key,
                            request.w,
                            request.h,
                            png.clone(),
                        );
                    }
                    let _ = target;
                })
            }
        };
        if let Some(png) = png {
            let (_, target) = resize_to_fit(&source.image, request.w, request.h);
            response.png_size = Some(target);
            response.png = Some(png);
        }
    }
    response
}

/// Resolución asumida de una celda de terminal: alto doble que ancho. Enviar
/// el PNG a un píxel por celda (`w` x `2h`) lo dejaba borroso al escalarlo la
/// terminal; 8x16 por celda conserva el encuadre con detalle real.
const CELL_PX: (u32, u32) = (8, 16);

/// Escala la imagen al hueco de `w`x`h` celdas recortando por el centro
/// (object-fit: cover). Devuelve la imagen y el tamaño en píxeles del PNG.
fn resize_to_fit(image: &image::DynamicImage, w: u16, h: u16) -> (image::DynamicImage, (u32, u32)) {
    let target = (
        u32::from(w.max(1)) * CELL_PX.0,
        u32::from(h.max(1)) * CELL_PX.1,
    );
    (
        image.resize_to_fill(target.0, target.1, image::imageops::FilterType::Lanczos3),
        target,
    )
}

fn encode_png(image: &image::DynamicImage) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

fn download(client: &reqwest::blocking::Client, url: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read(path).map_err(|err| err.to_string());
    }
    let response = client.get(url).send().map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!("http {}", response.status()));
    }
    response
        .bytes()
        .map(|bytes| bytes.to_vec())
        .map_err(|err| err.to_string())
}

// ---------------------------------------------------------------------------
// Portada a mano
// ---------------------------------------------------------------------------

/// Clave con la que se pide la vista previa de una candidata. Lleva prefijo
/// para no confundirla con la portada de una pista: estas respuestas no se
/// escriben en la librería.
pub fn cover_preview_key(url: &str) -> String {
    format!("portada-previa:{url}")
}

pub fn is_cover_preview(key: &str) -> bool {
    key.starts_with("portada-previa:")
}

/// Una edición concreta de la canción, con su portada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverCandidate {
    pub url: String,
    pub album: String,
    pub artist: String,
    pub title: String,
}

pub enum CoverSearchMsg {
    Results {
        query_id: u64,
        query: String,
        result: Result<Vec<CoverCandidate>, String>,
    },
    Applied {
        key: String,
        result: Result<PathBuf, String>,
    },
}

enum CoverJob {
    Search {
        query_id: u64,
        query: String,
    },
    Apply {
        key: String,
        url: String,
        dir: PathBuf,
    },
}

/// Descarta las búsquedas viejas de la cola quedándose con la última.
///
/// Devuelve la búsqueda ganadora y, si apareció otro tipo de trabajo por el
/// medio, ese trabajo para ejecutarlo a continuación. Antes el `while let
/// Ok(CoverJob::Search { .. })` consumía un `Apply` y lo tiraba: pulsar intro
/// justo cuando llegaba una búsqueda nueva dejaba la portada sin aplicar.
fn coalesce_searches(
    mut latest: (u64, String),
    mut next: impl FnMut() -> Option<CoverJob>,
) -> ((u64, String), Option<CoverJob>) {
    loop {
        match next() {
            Some(CoverJob::Search { query_id, query }) => latest = (query_id, query),
            Some(other) => return (latest, Some(other)),
            None => return (latest, None),
        }
    }
}

/// Búsqueda de portada y aplicación de la elegida, en un hilo aparte: la
/// descarga no puede bloquear el bucle de la UI.
pub struct CoverSearchWorker {
    jobs: Sender<CoverJob>,
    msgs: Receiver<CoverSearchMsg>,
    generation: Arc<AtomicU64>,
}

impl CoverSearchWorker {
    pub fn start() -> Self {
        let (job_tx, job_rx) = std::sync::mpsc::channel::<CoverJob>();
        let (msg_tx, msg_rx) = std::sync::mpsc::channel::<CoverSearchMsg>();
        let generation = Arc::new(AtomicU64::new(0));
        std::thread::Builder::new()
            .name("spote-covers".into())
            .spawn(move || {
                let client = reqwest::blocking::Client::builder()
                    .user_agent(concat!("spote/", env!("CARGO_PKG_VERSION")))
                    .timeout(std::time::Duration::from_secs(15))
                    .build()
                    .ok();
                // Trabajo que se sacó de la cola durante el coalescing y aún
                // no se ha ejecutado. Antes se descartaba: el `try_recv` con
                // patrón `CoverJob::Search` consumía un `Apply` que llegara por
                // medio y la portada elegida no se aplicaba nunca.
                let mut carry: Option<CoverJob> = None;
                loop {
                    let job = match carry.take() {
                        Some(job) => job,
                        None => match job_rx.recv() {
                            Ok(job) => job,
                            Err(_) => return,
                        },
                    };
                    let msg = match job {
                        CoverJob::Search { query_id, query } => {
                            // Si hay consultas más nuevas en cola, esta ya no
                            // interesa: solo se queda la última.
                            let ((query_id, query), kept) =
                                coalesce_searches((query_id, query), || job_rx.try_recv().ok());
                            // Lo que no era una búsqueda se ejecuta después.
                            carry = kept;
                            CoverSearchMsg::Results {
                                query_id,
                                query: query.clone(),
                                result: search_covers(&query),
                            }
                        }
                        CoverJob::Apply { key, url, dir } => CoverSearchMsg::Applied {
                            result: install_cover(&dir, &key, &url, client.as_ref()),
                            key,
                        },
                    };
                    if msg_tx.send(msg).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            jobs: job_tx,
            msgs: msg_rx,
            generation,
        }
    }

    pub fn search(&self, query: String) -> u64 {
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.jobs.send(CoverJob::Search { query_id: id, query });
        id
    }

    pub fn apply(&self, key: &str, url: &str, dir: PathBuf) {
        let _ = self.jobs.send(CoverJob::Apply {
            key: key.to_string(),
            url: url.to_string(),
            dir,
        });
    }

    pub fn try_recv(&self) -> Option<CoverSearchMsg> {
        self.msgs.try_recv().ok()
    }
}

/// Candidatas: una por carátula distinta, con la edición de la que sale.
fn search_covers(query: &str) -> Result<Vec<CoverCandidate>, String> {
    let found = spotify_api::search_all(query, 20).map_err(|err| err.to_string())?;
    let mut out: Vec<CoverCandidate> = Vec::new();
    for track in &found.tracks {
        let Some(url) = track.art_url.clone().filter(|url| !url.is_empty()) else {
            continue;
        };
        if out.iter().any(|known| known.url == url) {
            continue;
        }
        out.push(CoverCandidate {
            url,
            album: track.album.clone(),
            artist: track.artists.clone(),
            title: track.title.clone(),
        });
    }
    for album in &found.albums {
        let Some(url) = album.cover_url.clone().filter(|url| !url.is_empty()) else {
            continue;
        };
        if out.iter().any(|known| known.url == url) {
            continue;
        }
        out.push(CoverCandidate {
            url,
            album: album.title.clone(),
            artist: album.artist.clone(),
            title: String::new(),
        });
    }
    out.truncate(12);
    Ok(out)
}

/// Descarga la portada elegida y la deja junto a los medios de la biblioteca:
/// así sobrevive a que la URL del catálogo cambie o desaparezca.
fn install_cover(
    dir: &Path,
    key: &str,
    url: &str,
    client: Option<&reqwest::blocking::Client>,
) -> Result<PathBuf, String> {
    let client = client.ok_or_else(|| "sin cliente http".to_string())?;
    let bytes = download(client, url)?;
    let image = decode_image(&bytes).map_err(|_| "eso no es una imagen".to_string())?;
    // Se reencoda a PNG: se valida de paso que la imagen es buena y no se
    // depende del formato que sirviera el CDN.
    let png = encode_png(&image).ok_or_else(|| "no pude convertir la imagen".to_string())?;
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let path = dir.join(format!("portada-{}.png", util::slug(key, 60)));
    std::fs::write(&path, png).map_err(|err| err.to_string())?;
    Ok(path)
}

/// Ruta de caché estable por canción. `jpg` siempre: la imagen se reencoda al
/// pedirla y para la paleta da igual el formato original.
pub fn cache_art_path(key: &str, url: &str) -> PathBuf {
    let name = util::short_hash(&format!("{key}|{url}"));
    config::cache_dir().join("art").join(format!("{name}.img"))
}

// ---------------------------------------------------------------------------
// Letras
// ---------------------------------------------------------------------------

pub enum LyricsMsg {
    Loaded {
        key: String,
        doc: Option<LyricsDoc>,
        lrc: Option<String>,
        error: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct LyricsRequest {
    pub track: TrackRef,
    pub audio: Option<PathBuf>,
    /// La letra cacheada venía de un alineador viejo: re-alinear aunque el
    /// proveedor ya devuelva un LRC sincronizado.
    pub force_align: bool,
}

pub struct LyricsWorker {
    requests: Sender<(u64, LyricsRequest)>,
    /// Generación global: cada petición la incrementa. Un trabajo en curso
    /// compara su generación con esta para cancelar el ASR si el usuario ya
    /// cambió de pista.
    generation: Arc<AtomicU64>,
    /// Pistas cuyo ASR ya se intentó en esta sesión. `forget` permite que el
    /// botón de recargar letra vuelva a intentarlo tras un fallo de red.
    asr_attempted: Arc<Mutex<HashSet<String>>>,
    /// Modo "letras inventadas" compartido con el worker; se puede cambiar en
    /// caliente desde la TUI.
    allow_generated: Arc<AtomicBool>,
    responses: Receiver<LyricsMsg>,
}

impl LyricsWorker {
    pub fn start(cfg: spote_core::config::LyricsCfg) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<(u64, LyricsRequest)>();
        let (response_tx, response_rx) = std::sync::mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&generation);
        let asr_attempted: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        let worker_attempted = Arc::clone(&asr_attempted);
        let allow_generated = Arc::new(AtomicBool::new(cfg.allow_generated));
        let worker_allow_generated = Arc::clone(&allow_generated);
        std::thread::Builder::new()
            .name("spote-lyrics".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let mut service = LyricsService::from_config(&cfg);
                // Una pista solo intenta el ASR una vez por sesión: si falló o
                // tardó, no se repite cada vez que suena. La letra cacheada se
                // sigue mostrando.
                while let Ok((mut my_generation, mut request)) = rx.recv() {
                    // Si hay varias peticiones en cola (el usuario saltó de
                    // pista), solo interesa la última. Se conserva su `id` como
                    // generación propia: cargarla después del drenado podía
                    // hacer que el trabajo viejo no se cancelara.
                    while let Ok((newer_id, newer)) = rx.try_recv() {
                        my_generation = newer_id;
                        request = newer;
                    }
                    let key = request.track.key.clone();
                    let audio = match request.audio.take() {
                        Some(audio)
                            if worker_attempted
                                .lock()
                                .map(|mut set| set.insert(key.clone()))
                                .unwrap_or(false) =>
                        {
                            Some(audio)
                        }
                        _ => None,
                    };
                    let cancel = Arc::new(AtomicBool::new(false));
                    let done = Arc::new(AtomicBool::new(false));
                    // Vigilante: al llegar una petición nueva, activa `cancel`.
                    // El ASR lo consulta entre lecturas y mata el proceso.
                    let watcher = {
                        let generation = Arc::clone(&worker_generation);
                        let watcher_cancel = Arc::clone(&cancel);
                        let watcher_done = Arc::clone(&done);
                        std::thread::Builder::new()
                            .name("spote-lyrics-cancel".into())
                            .spawn(move || {
                                while !watcher_done.load(Ordering::Relaxed) {
                                    if generation.load(Ordering::Relaxed) != my_generation {
                                        watcher_cancel.store(true, Ordering::Relaxed);
                                        return;
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(80));
                                }
                            })
                            .ok()
                    };
                    service.set_allow_generated(worker_allow_generated.load(Ordering::Relaxed));
                    let result = runtime.block_on(service.fetch_with_audio_cancellable(
                        &request.track,
                        audio.as_deref(),
                        request.force_align,
                        Some(cancel.as_ref()),
                    ));
                    done.store(true, Ordering::Relaxed);
                    // Un intento cancelado o sin alineación no cuenta: la
                    // pista vuelve a tener su oportunidad en la siguiente
                    // reproducción.
                    let aligned = matches!(&result, Ok(Some(doc)) if doc.aligned);
                    if cancel.load(Ordering::Relaxed) || !aligned {
                        if let Ok(mut set) = worker_attempted.lock() {
                            set.remove(&key);
                        }
                    }
                    drop(watcher);
                    let message = match result {
                        Ok(Some(doc)) => LyricsMsg::Loaded {
                            key: request.track.key.clone(),
                            lrc: Some(doc_to_lrc(&doc)),
                            doc: Some(doc),
                            error: None,
                        },
                        Ok(None) => LyricsMsg::Loaded {
                            key: request.track.key.clone(),
                            doc: None,
                            lrc: None,
                            error: None,
                        },
                        Err(err) => LyricsMsg::Loaded {
                            key: request.track.key.clone(),
                            doc: None,
                            lrc: None,
                            error: Some(err.to_string()),
                        },
                    };
                    if response_tx.send(message).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            requests: tx,
            generation,
            asr_attempted,
            allow_generated,
            responses: response_rx,
        }
    }

    /// Activa/desactiva en caliente las letras generadas con captions/ASR.
    pub fn set_allow_generated(&self, allow: bool) {
        self.allow_generated.store(allow, Ordering::Relaxed);
    }

    /// Permite que una pista vuelva a intentar el ASR (botón recargar).
    pub fn forget(&self, key: &str) {
        if let Ok(mut set) = self.asr_attempted.lock() {
            set.remove(key);
        }
    }

    pub fn request(&self, track: TrackRef, audio: Option<PathBuf>, force_align: bool) {
        // La generación se incrementa en el hilo llamante para que el trabajo
        // en curso vea la cancelación aunque este hilo aún no haya recibido la
        // petición.
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.requests.send((
            id,
            LyricsRequest {
                track,
                audio,
                force_align,
            },
        ));
    }

    pub fn try_recv(&self) -> Option<LyricsMsg> {
        self.responses.try_recv().ok()
    }
}

/// Búsqueda manual de letras: devuelve todos los candidatos de LRCLIB para que
/// el usuario pueda previsualizarlos y aceptar el correcto.
pub struct LyricsSearchWorker {
    requests: Sender<(u64, String)>,
    responses: Receiver<LyricsSearchMsg>,
    generation: Arc<AtomicU64>,
}

pub enum LyricsSearchMsg {
    Results {
        query_id: u64,
        query: String,
        result: Result<Vec<LyricsCandidate>, String>,
    },
}

impl LyricsSearchWorker {
    pub fn start(cfg: spote_core::config::LyricsCfg) -> Self {
        let (request_tx, request_rx) = std::sync::mpsc::channel::<(u64, String)>();
        let (response_tx, response_rx) = std::sync::mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&generation);
        std::thread::Builder::new()
            .name("spote-lyrics-search".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let service = LyricsService::from_config(&cfg);
                while let Ok((mut query_id, mut query)) = request_rx.recv() {
                    while let Ok((newer, newer_query)) = request_rx.try_recv() {
                        query_id = newer;
                        query = newer_query;
                    }
                    if worker_generation.load(Ordering::Relaxed) != query_id {
                        continue;
                    }
                    let result = runtime
                        .block_on(service.search_candidates(&query))
                        .map_err(|err| err.to_string());
                    if response_tx
                        .send(LyricsSearchMsg::Results {
                            query_id,
                            query,
                            result,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            })
            .ok();
        Self {
            requests: request_tx,
            responses: response_rx,
            generation,
        }
    }

    pub fn request(&self, query: String) -> u64 {
        let id = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.requests.send((id, query));
        id
    }

    pub fn try_recv(&self) -> Option<LyricsSearchMsg> {
        self.responses.try_recv().ok()
    }
}

/// Serializa de vuelta a LRC para cachear y para el `.lrc` junto al audio.
///
/// El `[offset:]` del proveedor ya viene horneado en los tiempos al parsear, y
/// el ajuste manual vive en la tabla de la librería; escribir un `[offset:]`
/// aquí haría que al recargar se aplicara dos veces.
pub fn doc_to_lrc(doc: &LyricsDoc) -> String {
    let mut out = String::new();
    for line in &doc.lines {
        // Solo se escriben tags de palabra si son reales (LRC mejorado o ASR).
        // Serializar las palabras sintetizadas las convertía en "exactas" al
        // recargar y la UI dejaba de refinarlas con el mapa de audio.
        if line.words.is_empty() || !line.words_exact {
            out.push_str(&format!("[{}] {}\n", lrc_stamp(line.start_ms), line.text));
        } else {
            let mut body = String::new();
            for word in &line.words {
                body.push_str(&format!("<{}>{}\n", lrc_stamp(word.start_ms), word.text));
            }
            out.push_str(&format!(
                "[{}] {}\n",
                lrc_stamp(line.start_ms),
                body.replace('\n', " ")
            ));
        }
    }
    out
}

/// Timestamp LRC en centésimas enteras. Redondear con `f32` producía
/// `[00:60.00]` a partir de 59_995 ms, que el parser rechaza al recargar.
pub(crate) fn lrc_stamp(ms: u64) -> String {
    let total_cs = (ms + 5) / 10;
    let total_secs = total_cs / 100;
    let cs = total_cs % 100;
    let minutes = total_secs / 60;
    let seconds = total_secs % 60;
    format!("{minutes:02}:{seconds:02}.{cs:02}")
}

// ---------------------------------------------------------------------------
// Perfiles de artista y metadatos de Spotify/Deezer
// ---------------------------------------------------------------------------

pub enum MetaJob {
    Artist(String),
    ArtistId {
        provider: String,
        id: String,
        name: String,
    },
    Album {
        provider: String,
        id: String,
    },
    AlbumSearch {
        album: String,
        artist: String,
    },
    Metadata {
        key: String,
        artist: String,
        title: String,
    },
}

pub enum MetaEvent {
    Artist {
        name: String,
        result: Result<spote_core::spotify_api::ArtistProfile, String>,
    },
    Album {
        provider: String,
        id: String,
        result: Result<spote_core::spotify_api::AlbumInfo, String>,
    },
    AlbumByName {
        album: String,
        artist: String,
        result: Result<spote_core::spotify_api::AlbumInfo, String>,
    },
    Metadata {
        key: String,
        result: Option<spote_core::spotify_api::SpotifyTrack>,
    },
}

pub struct MetaWorker {
    jobs: Sender<MetaJob>,
    events: Receiver<MetaEvent>,
}

impl MetaWorker {
    pub fn start() -> Self {
        let (job_tx, job_rx) = std::sync::mpsc::channel::<MetaJob>();
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("spote-meta".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let event = match job {
                        MetaJob::Artist(name) => {
                            let result = spotify_api::artist(&name).map_err(|err| err.to_string());
                            MetaEvent::Artist { name, result }
                        }
                        MetaJob::ArtistId { provider, id, name } => {
                            let result = spotify_api::artist_by_id(&provider, &id)
                                .map_err(|err| err.to_string());
                            MetaEvent::Artist { name, result }
                        }
                        MetaJob::Album { provider, id } => {
                            let result =
                                spotify_api::album(&provider, &id).map_err(|err| err.to_string());
                            MetaEvent::Album {
                                provider,
                                id,
                                result,
                            }
                        }
                        MetaJob::AlbumSearch { album, artist } => {
                            let result = search_album(&artist, &album)
                                .ok_or_else(|| "sin resultados".to_string());
                            MetaEvent::AlbumByName {
                                album,
                                artist,
                                result,
                            }
                        }
                        MetaJob::Metadata { key, artist, title } => {
                            let result = search_metadata(&artist, &title);
                            MetaEvent::Metadata { key, result }
                        }
                    };
                    if event_tx.send(event).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            jobs: job_tx,
            events: event_rx,
        }
    }

    pub fn artist(&self, name: String) {
        let _ = self.jobs.send(MetaJob::Artist(name));
    }

    pub fn artist_by_id(&self, provider: String, id: String, name: String) {
        let _ = self.jobs.send(MetaJob::ArtistId { provider, id, name });
    }

    pub fn album(&self, provider: String, id: String) {
        let _ = self.jobs.send(MetaJob::Album { provider, id });
    }

    pub fn album_search(&self, album: String, artist: String) {
        let _ = self.jobs.send(MetaJob::AlbumSearch { album, artist });
    }

    pub fn metadata(&self, key: String, artist: String, title: String) {
        let _ = self.jobs.send(MetaJob::Metadata { key, artist, title });
    }

    pub fn try_recv(&self) -> Option<MetaEvent> {
        self.events.try_recv().ok()
    }
}

// ---------------------------------------------------------------------------
// Tunebat: BPM, tonalidad y "feeling" de la pista sonando
// ---------------------------------------------------------------------------

pub struct TunebatJob {
    key: String,
    title: String,
    artist: String,
    album: Option<String>,
    duration_ms: u64,
}

pub enum TunebatEvent {
    Info {
        key: String,
        result: Result<Option<TunebatInfo>, String>,
    },
}

pub struct TunebatWorker {
    /// Solo interesa el último track pedido. Si el usuario salta diez
    /// canciones mientras una consulta está en vuelo, las intermedias se
    /// descartan en vez de encolarse detrás de la lenta.
    slot: Arc<(Mutex<Option<TunebatJob>>, Condvar)>,
    events: Receiver<TunebatEvent>,
}

impl TunebatWorker {
    pub fn start() -> Self {
        let slot: Arc<(Mutex<Option<TunebatJob>>, Condvar)> =
            Arc::new((Mutex::new(None), Condvar::new()));
        let worker_slot = Arc::clone(&slot);
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("spote-tunebat".into())
            .spawn(move || loop {
                let job = {
                    let (lock, cvar) = &*worker_slot;
                    let mut guard = lock.lock().unwrap_or_else(|err| err.into_inner());
                    while guard.is_none() {
                        guard = cvar.wait(guard).unwrap_or_else(|err| err.into_inner());
                    }
                    // Si el canal se cierra entre el `wait` y el `take`, el
                    // hilo sale en vez de paniquear: un panic aquí dejaba el
                    // worker de Tunebat muerto y el BPM sin actualizarse.
                    match guard.take() {
                        Some(job) => job,
                        None => continue,
                    }
                };
                let spotify_id = tunebat::spotify_id_from_key(&job.key);
                let result = tunebat::lookup(
                    &job.title,
                    &job.artist,
                    job.album.as_deref(),
                    job.duration_ms,
                    spotify_id,
                )
                .map_err(|err| err.to_string());
                if event_tx
                    .send(TunebatEvent::Info {
                        key: job.key,
                        result,
                    })
                    .is_err()
                {
                    return;
                }
            })
            .ok();
        Self {
            slot,
            events: event_rx,
        }
    }

    pub fn lookup(
        &self,
        key: String,
        title: String,
        artist: String,
        album: Option<String>,
        duration_ms: u64,
    ) {
        let (lock, cvar) = &*self.slot;
        let mut slot = lock.lock().unwrap_or_else(|err| err.into_inner());
        *slot = Some(TunebatJob {
            key,
            title,
            artist,
            album,
            duration_ms,
        });
        cvar.notify_one();
    }

    pub fn try_recv(&self) -> Option<TunebatEvent> {
        self.events.try_recv().ok()
    }
}

/// Busca un álbum por nombre y artista y devuelve su ficha completa.
fn search_album(artist: &str, album: &str) -> Option<spote_core::spotify_api::AlbumInfo> {
    let query = format!("{artist} {album}");
    let results = spotify_api::search_all(&query, 8).ok()?;
    let wanted = spote_core::util::normalize(album);
    let candidate = results
        .albums
        .into_iter()
        .filter(|item| {
            let got = spote_core::util::normalize(&item.title);
            got == wanted || got.contains(&wanted) || wanted.contains(&got)
        })
        .max_by_key(|item| {
            let artist_match = spote_core::util::normalize(&item.artist)
                .contains(&spote_core::util::normalize(artist));
            (artist_match, item.track_count)
        })?;
    spotify_api::album(&candidate.provider, &candidate.id).ok()
}

/// Busca metadatos y se queda con la pista que mejor coincide. Evita coger una
/// versión en directo o un remix solo porque salió primero.
fn search_metadata(artist: &str, title: &str) -> Option<spote_core::spotify_api::SpotifyTrack> {
    let query = format!("{artist} {title}");
    let tracks = spotify_api::search(&query, 8).ok()?;
    let wanted_title = util::normalize(title);
    let wanted_artist = util::normalize(artist);
    tracks
        .into_iter()
        .map(|track| {
            let t = util::normalize(&track.title);
            let a = util::normalize(&track.artists);
            let mut score = 0i32;
            if t == wanted_title {
                score += 60;
            } else if t.contains(&wanted_title) || wanted_title.contains(&t) {
                score += 30;
            }
            if a == wanted_artist {
                score += 40;
            } else if a.contains(&wanted_artist) || wanted_artist.contains(&a) {
                score += 20;
            }
            if track.duration_ms > 0 {
                score += 5;
            }
            (score, track)
        })
        // Por debajo de esto es otra canción con un nombre parecido: mejor no
        // pisar los metadatos del usuario.
        .filter(|(score, _)| *score >= 30)
        .max_by_key(|(score, _)| *score)
        .map(|(_, track)| track)
}

// ---------------------------------------------------------------------------
// Mapa de energía de la canción completa ("feeling")
// ---------------------------------------------------------------------------

pub struct SongMapWorker {
    jobs: Sender<(String, PathBuf)>,
    events: Receiver<SongMapEvent>,
}

pub enum SongMapEvent {
    Loaded {
        key: String,
        map: spote_core::audio_map::SongMap,
    },
    Failed {
        key: String,
        error: String,
    },
}

impl SongMapWorker {
    pub fn start() -> Self {
        let (job_tx, job_rx) = std::sync::mpsc::channel::<(String, PathBuf)>();
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("spote-song-map".into())
            .spawn(move || {
                while let Ok(mut job) = job_rx.recv() {
                    // Si el usuario salta de pista, solo interesa la última.
                    while let Ok(next) = job_rx.try_recv() {
                        job = next;
                    }
                    let (key, path) = job;
                    let event = match spote_core::audio_map::analyze_file(&path) {
                        Ok(map) => SongMapEvent::Loaded { key, map },
                        Err(error) => SongMapEvent::Failed {
                            key,
                            error: error.to_string(),
                        },
                    };
                    if event_tx.send(event).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            jobs: job_tx,
            events: event_rx,
        }
    }

    pub fn request(&self, key: String, path: PathBuf) {
        let _ = self.jobs.send((key, path));
    }

    pub fn try_recv(&self) -> Option<SongMapEvent> {
        self.events.try_recv().ok()
    }
}

// ---------------------------------------------------------------------------
// Spotify (MPRIS)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalescing_does_not_drop_an_apply_queued_behind_a_search() {
        use std::collections::VecDeque;
        let mut jobs: VecDeque<CoverJob> = VecDeque::from(vec![
            CoverJob::Search {
                query_id: 2,
                query: "nueva".to_string(),
            },
            CoverJob::Apply {
                key: "sha1:abc".to_string(),
                url: "https://i.scdn.co/image/x".to_string(),
                dir: PathBuf::from("/tmp/spote-covers"),
            },
        ]);
        let (latest, kept) = coalesce_searches((1, "vieja".to_string()), || jobs.pop_front());
        assert_eq!(latest, (2, "nueva".to_string()), "gana la búsqueda nueva");
        match kept {
            Some(CoverJob::Apply { key, .. }) => assert_eq!(key, "sha1:abc"),
            Some(CoverJob::Search { .. }) => panic!("el Apply se perdió"),
            None => panic!("el Apply se perdió"),
        }
        // Y el Apply sigue en la cola, no lo ha consumido nadie más.
        assert!(jobs.is_empty());
    }

    #[test]
    fn coalescing_only_searches_leaves_nothing_pending() {
        use std::collections::VecDeque;
        let mut jobs: VecDeque<CoverJob> = VecDeque::from(vec![
            CoverJob::Search {
                query_id: 2,
                query: "b".to_string(),
            },
            CoverJob::Search {
                query_id: 3,
                query: "c".to_string(),
            },
        ]);
        let (latest, kept) = coalesce_searches((1, "a".to_string()), || jobs.pop_front());
        assert_eq!(latest, (3, "c".to_string()));
        assert!(kept.is_none());
    }

    #[test]
    fn lrc_roundtrip_keeps_times_and_drops_offsets() {
        // El proveedor hornea su offset en las líneas; el ajuste de usuario se
        // guarda aparte. Serializar un `[offset:]` lo aplicaría otra vez al
        // recargar la caché.
        let doc = spote_core::lyrics::parse_lrc("[offset:+500]\n[00:10.00]hola\n[00:12.50]adios");
        assert_eq!(doc.lines[0].start_ms, 9_500);
        let text = doc_to_lrc(&doc);
        assert!(!text.contains("[offset:"), "{text}");
        let reloaded = spote_core::lyrics::parse_lrc(&text);
        let starts: Vec<u64> = reloaded.lines.iter().map(|line| line.start_ms).collect();
        assert_eq!(starts, vec![9_500, 12_000]);
        assert_eq!(reloaded.offset_ms, 0);
        assert!(
            reloaded.lines.iter().all(|line| !line.words_exact),
            "las palabras sintetizadas no deben volverse exactas al cachear"
        );
    }

    #[test]
    fn lrc_cache_never_writes_sixty_seconds() {
        for (ms, expected) in [
            (59_994, "[00:59.99]"),
            (59_999, "[01:00.00]"),
            (119_999, "[02:00.00]"),
        ] {
            let doc = spote_core::lyrics::LyricsDoc {
                lines: vec![spote_core::lyrics::LyricLine {
                    start_ms: ms,
                    end_ms: ms + 500,
                    text: "línea".into(),
                    ..Default::default()
                }],
                ..Default::default()
            };
            let text = doc_to_lrc(&doc);
            assert!(text.starts_with(expected), "{ms}: {text}");
            let reloaded = spote_core::lyrics::parse_lrc(&text);
            assert_eq!(reloaded.lines.len(), 1, "{ms}: {text}");
        }
    }

    #[test]
    fn lrc_roundtrip_keeps_real_word_timings() {
        let doc = spote_core::lyrics::parse_lrc(
            "[00:10.00]<00:10.00>hola <00:10.50>mundo\n[00:15.00]fin",
        );
        assert!(doc.lines[0].words_exact);
        let text = doc_to_lrc(&doc);
        assert!(text.contains("<00:10.00>"), "{text}");
        let reloaded = spote_core::lyrics::parse_lrc(&text);
        assert!(reloaded.lines[0].words_exact);
        assert_eq!(reloaded.lines[0].words[0].start_ms, 10_000);
    }

    /// PNG de prueba en disco: una imagen de 64x40 que no cabe en el hueco.
    fn test_image_file(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("spote-{name}-{}.png", std::process::id()));
        let img = image::RgbImage::from_fn(64, 40, |x, y| {
            image::Rgb([(x * 3) as u8, (y * 5) as u8, 0x80])
        });
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&path, png).unwrap();
        path
    }

    #[test]
    fn artist_request_builds_png_at_cell_resolution() {
        let path = test_image_file("artist-png");
        let cache = Arc::new(Mutex::new(ArtCache::default()));
        let response = process(
            &ArtRequest {
                key: "artist:test".into(),
                url: None,
                local: Some(path.clone()),
                prefer_url: false,
                w: 24,
                h: 12,
                mode: ArtMode::Plain,
                kind: ArtKind::Artist,
            },
            None,
            &cache,
        );
        let _ = std::fs::remove_file(&path);
        assert!(response.error.is_none(), "{:?}", response.error);
        // 8x16 px por celda: 24x12 celdas -> 192x192 px, recorte central.
        assert_eq!(response.png_size, Some((192, 192)));
        let png = response.png.expect("sin PNG de artista");
        let decoded = decode_image(&png).expect("PNG inválido");
        assert_eq!((decoded.width(), decoded.height()), (192, 192));
        assert!(
            response.palette.is_none(),
            "la ficha de artista no debe tocar el tema"
        );
        let art = response.art.expect("sin fallback half-block");
        assert_eq!((art.w, art.h), (24, 12));
    }

    /// Imagen de un color plano distinto por nombre, para poder distinguirlas.
    fn solid_image(name: &str, rgb: [u8; 3]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("spote-{name}-{}.png", std::process::id()));
        let img = image::RgbImage::from_fn(32, 32, |_, _| image::Rgb(rgb));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&path, png).unwrap();
        path
    }

    fn center_rgb(image: &image::DynamicImage) -> [u8; 3] {
        let px = image.to_rgb8();
        let (x, y) = (px.width() / 2, px.height() / 2);
        let p = px.get_pixel(x, y);
        [p[0], p[1], p[2]]
    }

    #[test]
    fn catalog_cover_wins_over_a_local_thumbnail() {
        // La local es la miniatura del vídeo (roja); la del catálogo, azul.
        let local = solid_image("catalog-local", [200, 0, 0]);
        let remote = solid_image("catalog-remote", [0, 0, 200]);
        let cache = Arc::new(Mutex::new(ArtCache::default()));
        let request = ArtRequest {
            key: "catalog-wins".into(),
            url: Some(format!("file://{}", remote.display())),
            local: Some(local.clone()),
            prefer_url: true,
            w: 8,
            h: 4,
            mode: ArtMode::Plain,
            kind: ArtKind::Main,
        };
        let (_, entry, _) = load_source(&request, None, &cache).expect("sin fuente");
        assert_eq!(center_rgb(&entry.image), [0, 0, 200], "ganó la local");
        let _ = std::fs::remove_file(&local);
        let _ = std::fs::remove_file(&remote);
    }

    #[test]
    fn without_preference_the_local_file_goes_first() {
        let local = solid_image("local-first", [200, 0, 0]);
        let remote = solid_image("remote-second", [0, 0, 200]);
        let cache = Arc::new(Mutex::new(ArtCache::default()));
        let request = ArtRequest {
            key: "local-wins".into(),
            url: Some(format!("file://{}", remote.display())),
            local: Some(local.clone()),
            prefer_url: false,
            w: 8,
            h: 4,
            mode: ArtMode::Plain,
            kind: ArtKind::Main,
        };
        let (_, entry, _) = load_source(&request, None, &cache).expect("sin fuente");
        assert_eq!(center_rgb(&entry.image), [200, 0, 0], "no ganó la local");
        let _ = std::fs::remove_file(&local);
        let _ = std::fs::remove_file(&remote);
    }

    #[test]
    fn prefer_url_falls_back_to_local_when_remote_fails() {
        let path = test_image_file("prefer-url");
        let cache = Arc::new(Mutex::new(ArtCache::default()));
        let response = process(
            &ArtRequest {
                key: "prefer-url".into(),
                url: Some("file:///nonexistent/spote-cover.png".into()),
                local: Some(path.clone()),
                prefer_url: true,
                w: 24,
                h: 12,
                mode: ArtMode::Plain,
                kind: ArtKind::Artist,
            },
            None,
            &cache,
        );
        let _ = std::fs::remove_file(&path);
        assert!(
            response.png.is_some(),
            "sin respaldo local: {:?}",
            response.error
        );
        assert_eq!(response.art_path.as_deref(), Some(path.as_path()));
        assert!(response.error.is_none());
    }

    #[test]
    fn art_worker_outputs_png_for_big_plain_cover() {
        let path = std::path::Path::new("/tmp/cover.img");
        if !path.exists() {
            return;
        }
        let worker = ArtWorker::start();
        worker.request(ArtRequest {
            key: "test-png".into(),
            url: None,
            local: Some(path.to_path_buf()),
            prefer_url: false,
            w: 60,
            h: 30,
            mode: ArtMode::Plain,
            kind: ArtKind::Main,
        });
        let start = std::time::Instant::now();
        let mut response = None;
        while start.elapsed() < std::time::Duration::from_secs(5) {
            if let Some(value) = worker.try_recv() {
                response = Some(value);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let response = response.expect("el worker no respondió");
        assert!(
            response.png.is_some(),
            "no generó PNG: {:?}",
            response.error
        );
    }

    #[test]
    fn art_worker_renders_from_a_local_file() {
        let path = std::path::Path::new("/tmp/spote-demo/Tame Impala/The Slow Rush/cover.jpg");
        if !path.exists() {
            return;
        }
        let worker = ArtWorker::start();
        worker.request(ArtRequest {
            key: "test".into(),
            url: None,
            local: Some(path.to_path_buf()),
            prefer_url: false,
            w: 60,
            h: 20,
            mode: ArtMode::Dither,
            kind: ArtKind::Main,
        });
        let start = std::time::Instant::now();
        let mut response = None;
        while start.elapsed() < std::time::Duration::from_secs(5) {
            if let Some(value) = worker.try_recv() {
                response = Some(value);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let response = response.expect("el worker no respondió");
        assert!(response.error.is_none(), "error: {:?}", response.error);
        assert!(response.palette.is_some());
        let art = response.art.expect("sin arte");
        assert_eq!(art.w, 60);
        assert_eq!(art.h, 20);
        let drawn = art.cells.iter().filter(|cell| cell.ch != ' ').count();
        assert!(drawn > 100, "drawn={drawn}");
    }
}
