//! spote — TUI de música. Punto de entrada y bucle de eventos.

mod app;
mod artist_backfill;
mod fetch;
#[allow(dead_code)]
mod game;
mod hires;
mod mini;
mod setup;
mod social;
mod spotify_jobs;
mod system_media;
mod theme;
mod ui;
mod version;
mod viz;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, BeginSynchronizedUpdate, EndSynchronizedUpdate,
    EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::{cursor, execute};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use spote_core::artwork::ArtMode;
use spote_core::catalog;
use spote_core::config::{self, Config};
use spote_core::downloader::{ingest_dir, DownloadEvent, Downloader};
use spote_core::library::{Library, SourceStatus};
use spote_core::record;
use spote_core::spotify::SpotifyWatcher;
use spote_core::ToolStatus;
use spote_protocol::TrackRef;

use crate::app::{App, ToastKind};

/// Utilidades compartidas por los tests. `SPOTE_HOME` es global al proceso y
/// varios tests construyen un `App` real: tienen que turnarse o dos Apps
/// acaban abriendo la misma base de datos.
#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard};

    pub static HOME_LOCK: Mutex<()> = Mutex::new(());

    /// Toma el turno aunque otro test haya envenenado el mutex al fallar.
    pub fn home_lock() -> MutexGuard<'static, ()> {
        HOME_LOCK.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// App real con un HOME temporal: `App::new` abre la base de datos y crea
    /// carpetas. El turno (`MutexGuard`) va con el App porque `SPOTE_HOME` es
    /// global al proceso.
    pub fn app(name: &str) -> (crate::app::App, MutexGuard<'static, ()>) {
        let lock = home_lock();
        let home = std::env::temp_dir().join(format!("spote-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::env::set_var("SPOTE_HOME", &home);
        // Los workers crean clientes HTTP y sin proveedor de cripto panican.
        spote_core::crypto::install();
        let mut cfg = spote_core::config::Config::default();
        cfg.server.url.clear();
        cfg.ui.viz_enabled = false;
        (crate::app::App::new(cfg).unwrap(), lock)
    }
}

/// Límites del ritmo de la UI (`fps`). Por debajo de 20 la interfaz se siente
/// congelada; por encima de 240 ningún terminal repinta.
const MIN_FPS: u32 = 20;
const MAX_FPS: u32 = 240;

#[derive(Debug, Default)]
struct Args {
    command: Option<String>,
    rest: Vec<String>,
    follow: bool,
    no_viz: bool,
    art: Option<String>,
    viz: Option<String>,
    fps: Option<u32>,
    download: bool,
    dry_run: bool,
    flac: bool,
    from_now: bool,
    seconds: Option<u64>,
    step: Option<u64>,
    discord_id: Option<String>,
    save_discord: bool,
    yes: bool,
    setup_server: Option<String>,
    setup_key: Option<String>,
    setup_invite: Option<String>,
    setup_name: Option<String>,
}

impl Args {
    fn parse() -> Self {
        let mut args = Self::default();
        let mut iter = std::env::args().skip(1).peekable();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--follow-spotify" | "--follow-system" | "--spotify" => args.follow = true,
                "--no-viz" => args.no_viz = true,
                "--download" => args.download = true,
                "--dry-run" => args.dry_run = true,
                "--flac" => args.flac = true,
                "--from-now" => args.from_now = true,
                "--seconds" => args.seconds = iter.next().and_then(|value| value.parse().ok()),
                "--step" => args.step = iter.next().and_then(|value| value.parse().ok()),
                "--id" => args.discord_id = iter.next(),
                "--save" => args.save_discord = true,
                "--yes" => args.yes = true,
                "--art" => args.art = iter.next(),
                "--viz" => args.viz = iter.next(),
                "--fps" => args.fps = iter.next().and_then(|value| value.parse().ok()),
                "--server" => args.setup_server = iter.next(),
                "--key" => args.setup_key = iter.next(),
                "--invite" => args.setup_invite = iter.next(),
                "--name" => args.setup_name = iter.next(),
                "--version" | "-V" => args.command = Some("version".into()),
                "--help" | "-h" => args.command = Some("help".into()),
                other if other.starts_with('-') => {
                    eprintln!("spote: opción desconocida {other}");
                }
                other => {
                    if args.command.is_none() {
                        args.command = Some(other.to_string());
                    } else {
                        args.rest.push(other.to_string());
                    }
                }
            }
        }
        args
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("spote: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    spote_core::crypto::install();
    let args = Args::parse();
    match args.command.as_deref() {
        Some("ingest") => return run_ingest(&args),
        Some("import") => return run_import(&args),
        Some("record") => return run_record(&args),
        Some("harvest") => return run_harvest(&args),
        Some("discord") => return run_discord(&args),
        Some("setup") => return run_setup(&args),
        Some("mini") => return run_mini(),
        Some("dedupe") => return run_dedupe(&args),
        Some("artistas") | Some("artists") => return run_artists(&args),
        Some("doctor") => return run_doctor(),
        Some("version") => {
            println!("spote {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("help") => {
            print_help();
            return Ok(());
        }
        Some(other) => {
            eprintln!("spote: comando desconocido «{other}»\n");
            print_help();
            return Ok(());
        }
        None => {}
    }
    run_tui(args)
}

fn run_mini() -> Result<()> {
    let exe = std::env::current_exe()?;
    let path = exe
        .parent()
        .map(|dir| dir.join("spote-mini"))
        .filter(|path| path.is_file());
    let mut command = if let Some(path) = path {
        std::process::Command::new(path)
    } else {
        std::process::Command::new("spote-mini")
    };
    let status = command.status().context("no pude abrir spote-mini")?;
    if !status.success() {
        anyhow::bail!("spote-mini terminó con {status}");
    }
    Ok(())
}

/// `spote setup`: sin argumentos imprime el enlace y el QR de la config actual;
/// con un enlace o flags valida y guarda los datos sociales.
fn run_setup(args: &Args) -> Result<()> {
    if let Some(raw) = args.rest.first() {
        if args.rest.len() > 1 {
            anyhow::bail!("uso: spote setup \"<enlace>\"");
        }
        if has_setup_flags(args) {
            anyhow::bail!("usa un enlace o los flags --server/--key/--invite, no ambos");
        }
        let link = setup::SetupLink::parse(raw)?;
        apply_setup(&link)?;
        return Ok(());
    }

    if has_setup_flags(args) {
        let config = Config::load();
        let link = setup::SetupLink::from_config(
            &config,
            args.setup_server.as_deref(),
            args.setup_key.as_deref(),
            args.setup_invite.as_deref(),
            args.setup_name.as_deref(),
        )
        .context("datos sociales incompletos o inválidos")?;
        apply_setup(&link)?;
        return Ok(());
    }

    let config = Config::load();
    let link =
        setup::SetupLink::from_config(&config, None, None, None, None).with_context(|| {
            format!(
                "faltan datos sociales en {} (pasa --server/--key/--invite o edita [server])",
                config::config_path().display()
            )
        })?;
    println!("enlace de configuración social:");
    setup::print_link(&link)?;
    Ok(())
}

fn has_setup_flags(args: &Args) -> bool {
    args.setup_server.is_some()
        || args.setup_key.is_some()
        || args.setup_invite.is_some()
        || args.setup_name.is_some()
}

fn apply_setup(link: &setup::SetupLink) -> Result<()> {
    let mut config = Config::load();
    let credentials_changed = config.server.url.trim_end_matches('/') != link.server
        || config.server.client_key != link.key;
    let had_session = !config.server.token.is_empty();
    config.server.url = link.server.clone();
    config.server.client_key = link.key.clone();
    config.server.invite = link.invite.clone();
    if let Some(name) = &link.name {
        config.server.name = name.clone();
    }
    if credentials_changed {
        // El token está atado al servidor y a la clave: si cambian, la sesión
        // anterior ya no sirve y el próximo login la renueva.
        config.server.token.clear();
    }
    config
        .save()
        .with_context(|| format!("no pude guardar {}", config::config_path().display()))?;

    println!(
        "configuración social guardada en {}",
        config::config_path().display()
    );
    println!("  servidor   {}", link.server);
    println!(
        "  nombre     {}",
        link.name.as_deref().unwrap_or("(se usará el del host)")
    );
    println!("  clave      {}", mask_secret(&link.key));
    println!("  invitación {}", mask_secret(&link.invite));
    if credentials_changed && had_session {
        println!("  sesión anterior invalidada (cambió el servidor o la clave)");
    }
    Ok(())
}

/// Nunca imprime el secreto completo en una confirmación.
fn mask_secret(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= 8 {
        return "…".to_string();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

fn print_help() {
    println!(
        "spote {} — reproductor de música con TUI

USO:
  spote [opciones]                 abre la TUI
  spote ingest <dir>               indexa audio local (ogg/opus/flac/mp3/m4a)
  spote import <url-spotify>       importa playlist/álbum/artista/pista
         [--download] [--dry-run]   y opcionalmente baja el audio con yt-dlp
  spote record                     graba lo que suena (exclusivas, podcasts)
         [--flac] [--from-now] [--seconds N]
  spote harvest [<url>]            saca el audio descifrado de la memoria del
         [--step ms]               cliente saltando por la pista (2-4× más rápido)
  spote discord --id <app-id>      prueba el Rich Presence y guarda el ID
         [--save] [--seconds N]
  spote setup                      imprime el enlace social y su QR
  spote setup \"<enlace>\"           aplica un enlace spote://setup
  spote setup --server URL --key K --invite I [--name N]
                                   guarda la configuración social
  spote mini                       abre el mini reproductor de escritorio
  spote dedupe [--dry-run] [--yes] fusiona pistas duplicadas (con backup)
  spote artistas [--dry-run]       reprocesa artistas completos (features)
  spote doctor                     comprueba dependencias y rutas
  spote version | help

OPCIONES:
  --follow-system                  sigue el reproductor MPRIS del sistema
  --follow-spotify                 alias de --follow-system
  --art <default|pixel|braille|off>
  --viz <preset>                   clean, aurora, bloom, inferno, crt,
                                   lcd, rack, braille, stage (franja)
  --no-viz                         arranca sin visualizador
  --fps <n>                        límite de frames de la UI (20-240, default 60)

DATOS:
  db      {}
  media   {}
  config  {}
",
        env!("CARGO_PKG_VERSION"),
        config::db_path().display(),
        Config::load().media_dir().display(),
        config::config_path().display()
    );
}

fn run_ingest(args: &Args) -> Result<()> {
    let Some(dir) = args.rest.first() else {
        anyhow::bail!("uso: spote ingest <directorio>");
    };
    let mut cfg = Config::load();
    if let Some(art) = &args.art {
        cfg.ui.art_mode = art.clone();
    }
    let mut lib = Library::open(&config::db_path())?;
    let path = PathBuf::from(dir);
    println!("indexando {} …", path.display());
    let report = ingest_dir(&mut lib, &path, &cfg.media_dir())?;
    println!(
        "importadas {} pistas ({} errores)",
        report.imported,
        report.errors.len()
    );
    for error in report.errors.iter().take(10) {
        println!("  ! {error}");
    }
    println!("librería: {} pistas", lib.count().unwrap_or(0));
    Ok(())
}

/// Importa una colección pública de Spotify (playlist, álbum o pista).
///
/// El catálogo se lee de la página `/embed/`, que no pide cuenta ni token.
/// Con `--download` se resuelve cada pista contra yt-dlp y se baja el audio.
fn run_import(args: &Args) -> Result<()> {
    let Some(target) = args.rest.first() else {
        anyhow::bail!("uso: spote import <url-o-uri-de-spotify> [--download] [--dry-run]");
    };
    let cfg = Config::load();
    spote_core::stream::configure_ytdlp_auth(
        &cfg.stream.cookies_from_browser,
        &cfg.stream.cookies_file,
    );

    println!("resolviendo catálogo de Spotify …");
    let catalog = catalog::fetch(target)?;
    let refs = catalog.to_track_refs();
    let owner = catalog
        .owner
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(|value| format!(" · {value}"))
        .unwrap_or_default();
    println!(
        "{} «{}»{} — {} pistas",
        catalog.kind,
        catalog.name,
        owner,
        refs.len()
    );
    if catalog.kind == "playlist" && refs.len() >= 50 {
        println!("  aviso: el embed público devuelve 50 pistas como máximo; si la playlist es más larga falta el resto");
    }

    if args.dry_run {
        for (index, track) in refs.iter().enumerate() {
            println!(
                "  {:>3}. {:<58} {}",
                index + 1,
                track.label(),
                fmt_mmss(track.duration_ms)
            );
        }
        return Ok(());
    }

    let mut lib = Library::open(&config::db_path())?;
    // Un artista no es una playlist: sólo interesan sus temas.
    if catalog.kind == "artist" {
        for track in &refs {
            lib.upsert_track(track)?;
        }
        println!("indexadas {} pistas de «{}»", refs.len(), catalog.name);
    } else {
        let playlist_id = match lib
            .playlists()?
            .into_iter()
            .find(|p| p.name == catalog.name)
        {
            Some(existing) => existing.id,
            None => {
                // Marca los álbumes importados para que la navegación de
                // biblioteca no los confunda con listas de usuario.
                let description = if catalog.kind == "album" {
                    format!("{} importado", spote_core::library::ALBUM_PLAYLIST_PREFIX)
                } else {
                    String::new()
                };
                lib.create_playlist_full(&catalog.name, &description, None, None)?
            }
        };
        for track in &refs {
            lib.upsert_track(track)?;
            lib.add_to_playlist(playlist_id, &track.key)?;
        }
        println!(
            "indexadas {} pistas en la playlist local «{}»",
            refs.len(),
            catalog.name
        );
    }

    if !args.download {
        println!("(sin --download no se baja audio)");
        return Ok(());
    }
    download_refs(&mut lib, &refs)
}

/// Graba la salida del sistema para lo que no existe en ninguna otra fuente:
/// exclusivas de Spotify, podcasts, audiolibros. 1× tiempo real.
fn run_record(args: &Args) -> Result<()> {
    use record::RecordFormat;
    use std::io::Write;

    let media = Config::load().media_dir();
    let mut options = record::RecordOptions::new(media.clone());
    options.format = if args.flac {
        RecordFormat::Flac
    } else {
        RecordFormat::Opus
    };
    options.from_start = !args.from_now;
    options.seconds = args.seconds;

    println!("preparando la grabación …");
    let recorder = record::Recorder::start(&options)?;
    let track = recorder.track().clone();
    let total_ms = options
        .seconds
        .map(|s| s * 1000)
        .unwrap_or(track.duration_ms);
    println!(
        "grabando «{}» ({}) — 1× tiempo real; Ctrl-C corta y deja lo grabado",
        track.label(),
        if total_ms > 0 {
            fmt_mmss(total_ms)
        } else {
            "--:--".to_string()
        }
    );

    let mut watcher = SpotifyWatcher::new();
    let mut last_tick = 0u64;
    let mut stalled_ms = 0u64;
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let elapsed_ms = recorder.elapsed().as_millis() as u64;
        if elapsed_ms / 1000 > last_tick {
            last_tick = elapsed_ms / 1000;
            print!(
                "\r  {} / {}   ",
                fmt_mmss(elapsed_ms),
                if total_ms > 0 {
                    fmt_mmss(total_ms)
                } else {
                    "--:--".to_string()
                }
            );
            let _ = std::io::stdout().flush();
        }

        // Margen: parec tarda ~1-2 s en arrancar y eso es silencio al principio.
        // Con pista completa corta antes el cambio de MPRIS; con `--seconds`
        // hay que dejar aire para que el recorte final tenga los segundos pedidos.
        if args
            .seconds
            .is_some_and(|limit| elapsed_ms >= limit * 1000 + 3_000)
        {
            break;
        }
        if track.duration_ms > 0 && elapsed_ms > track.duration_ms + 2_500 {
            break;
        }
        match watcher.poll() {
            Some(state) => {
                let same_track = state
                    .track
                    .as_ref()
                    .map(|current| current.key == track.key)
                    .unwrap_or(false);
                if state.track.is_some() && !same_track {
                    println!("\n  cambió la pista: corto aquí");
                    break;
                }
                if state.playing {
                    stalled_ms = 0;
                } else {
                    stalled_ms += 200;
                    if stalled_ms > 3_000 {
                        println!("\n  pausado: corto aquí");
                        break;
                    }
                }
            }
            None => {
                stalled_ms += 200;
                if stalled_ms > 5_000 {
                    break;
                }
            }
        }
    }
    println!();

    let recording = recorder.finish(options.format, &media)?;

    // Misma clave que el catálogo: si la pista venía de `spote import`, esta
    // grabación la convierte de pendiente en reproducible.
    let mut lib = Library::open(&config::db_path())?;
    lib.upsert_track(&recording.track)?;
    if let Some(row) = lib.track_by_key(&recording.track.key)? {
        let size = std::fs::metadata(&recording.path)
            .ok()
            .map(|meta| meta.len());
        lib.set_source(
            row.id,
            "recording",
            None,
            Some(&recording.path),
            SourceStatus::Ready,
            size,
        )?;
    }

    let size = std::fs::metadata(&recording.path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    println!(
        "guardado: {} ({:.0}s, {:.1} MB)",
        recording.path.display(),
        recording.seconds,
        size as f64 / 1_048_576.0
    );
    if let Some(peak) = recording.peak_db { println!(
        "  pico {peak:.1} dBFS, ganancia aplicada {gain:+.1} dB",
        gain = recording.gain_db
    ) }
    if args.seconds.is_none() && recording.track.duration_ms > 0 {
        let expected = recording.track.duration_ms as f64 / 1000.0;
        let diff = recording.seconds - expected;
        if diff.abs() > 1.0 {
            println!("  aviso: {diff:+.1}s respecto a la duración de la pista ({expected:.0}s)");
        }
    }
    Ok(())
}

/// Saca el audio ya descifrado de la memoria del cliente saltando por la pista.
///
/// El cliente descifra justo a tiempo, así que no hay buffer que adelantar: se
/// le fuerza a descifrar cada posición con `SetPosition` y se recogen las
/// páginas Ogg (~2 s por salto) antes de que las libere. 2-4× tiempo real y sin
/// reencodar: el `.ogg` es el Vorbis original del CDN.
fn run_harvest(args: &Args) -> Result<()> {
    use spote_core::harvest;
    use std::io::Write;

    let media = Config::load().media_dir();
    let mut options = harvest::HarvestOptions::new(media.clone());
    options.target = args.rest.first().cloned();
    if let Some(step) = args.step {
        options.step_ms = step.max(250);
    }
    if let Some(limit) = args.seconds {
        options.budget = Duration::from_secs(limit);
    }

    println!("extrayendo del cliente …");
    let report = harvest::harvest(&options, |progress| {
        print!(
            "\r  {:>4.0}s / {:.0}s   {} páginas   {:.1}%   {:.2}x   ",
            progress.position_ms as f64 / 1000.0,
            progress.total_ms as f64 / 1000.0,
            progress.pages,
            progress.coverage,
            progress.speed
        );
        let _ = std::io::stdout().flush();
    })?;
    println!();

    let duration = spote_core::record::probe_duration(&report.path);
    println!(
        "guardado: {} ({} páginas, cobertura {:.1}%, {:.0}s, {:.2}x)",
        report.path.display(),
        report.pages,
        report.coverage,
        report.seconds,
        report.speed
    );
    if let Some(duration) = duration {
        let expected = report.track.duration_ms as f64 / 1000.0;
        println!(
            "  duración {duration:.1}s (pista {expected:.1}s, {diff:+.1}s)",
            diff = duration - expected
        );
    }

    let mut lib = Library::open(&config::db_path())?;
    lib.upsert_track(&report.track)?;
    if let Some(row) = lib.track_by_key(&report.track.key)? {
        let size = std::fs::metadata(&report.path).ok().map(|meta| meta.len());
        lib.set_source(
            row.id,
            "harvest",
            None,
            Some(&report.path),
            SourceStatus::Ready,
            size,
        )?;
    }
    Ok(())
}

/// Resuelve y descarga cada pista con el mismo pipeline que la TUI.
fn download_refs(lib: &mut Library, refs: &[TrackRef]) -> Result<()> {
    let media = Config::load().media_dir();
    let downloader = Downloader::start();
    let (mut done, mut skipped, mut failed) = (0usize, 0usize, 0usize);

    for (index, track) in refs.iter().enumerate() {
        let position = format!("[{}/{}]", index + 1, refs.len());
        if lib.local_path(&track.key).is_some() {
            skipped += 1;
            println!("{position} ya está: {}", track.label());
            continue;
        }

        println!("{position} ↓ {}", track.label());
        downloader.resolve_and_download(
            &track.key,
            &track.artist,
            &track.title,
            track.duration_ms,
            media.clone(),
        );
        match wait_download(&downloader, &track.key, Duration::from_secs(600)) {
            Ok(path) => {
                if let Ok(Some(row)) = lib.track_by_key(&track.key) {
                    lib.set_source(
                        row.id,
                        "ytmusic",
                        None,
                        Some(&path),
                        SourceStatus::Ready,
                        std::fs::metadata(&path).ok().map(|meta| meta.len()),
                    )?;
                }
                done += 1;
            }
            Err(err) => {
                failed += 1;
                println!("{position} error: {err}");
            }
        }
    }

    println!("\ndescargadas {done}, ya estaban {skipped}, fallidas {failed}");
    Ok(())
}

fn wait_download(downloader: &Downloader, key: &str, timeout: Duration) -> Result<PathBuf> {
    use std::io::Write;
    let start = Instant::now();
    let mut painted = String::new();
    while start.elapsed() < timeout {
        match downloader.try_recv() {
            Some(DownloadEvent::Progress {
                key: k,
                percent,
                stage,
            }) if k == key => {
                let line = format!("{stage} {percent:.0}%");
                if line != painted {
                    print!("\r    {line:<28}");
                    let _ = std::io::stdout().flush();
                    painted = line;
                }
            }
            Some(DownloadEvent::Done { key: k, path }) if k == key => {
                if !painted.is_empty() {
                    println!();
                }
                return Ok(path);
            }
            Some(DownloadEvent::Failed { key: k, message }) if k == key => {
                if !painted.is_empty() {
                    println!();
                }
                return Err(anyhow::anyhow!(message));
            }
            // Canal vacío o evento de otra clave: dormir también en el segundo
            // caso. Con un `continue` seco, el progreso de otra descarga
            // reencolaba el sondeo sin parar y esta espera giraba en vacío.
            _ => std::thread::sleep(Duration::from_millis(80)),
        }
    }
    Err(anyhow::anyhow!("timeout esperando la descarga"))
}

fn fmt_mmss(ms: u64) -> String {
    let total = ms / 1000;
    format!("{}:{:02}", total / 60, total % 60)
}

fn run_dedupe(args: &Args) -> Result<()> {
    let mut lib = Library::open(&config::db_path())?;
    let pairs = lib.duplicate_count()?;
    if pairs == 0 {
        println!("no hay duplicados con audio listo");
        return Ok(());
    }
    println!("duplicados detectados: {pairs}");
    if args.dry_run {
        println!("dry-run: no se ha tocado nada");
        return Ok(());
    }
    if !args.yes {
        anyhow::bail!("revisa con --dry-run y repite con --yes para fusionar");
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = config::db_path().with_extension(format!("bak-{stamp}"));
    lib.backup_to(&backup)?;
    let merged = lib.merge_duplicates()?;
    println!(
        "fusionadas {merged} pistas · backup en {}",
        backup.display()
    );
    Ok(())
}

/// `spote artistas [--dry-run]`: reprocesa las pistas antiguas para guardar
/// todos los artistas (principal + features) y el álbum canónico.
fn run_artists(args: &Args) -> Result<()> {
    let lib = Library::open(&config::db_path())?;
    let rows = lib.tracks_without_artists(10_000)?;
    if rows.is_empty() {
        println!("no hay pistas pendientes de artistas");
        return Ok(());
    }
    println!("pistas pendientes: {}", rows.len());
    let mut updated = 0usize;
    for (index, row) in rows.iter().enumerate() {
        let fallback = spote_core::library::split_artist_credit(&row.track.artist);
        let (artists, version) =
            match artist_backfill::find_artists(&row.track.artist, &row.track.title) {
                Ok(list) if !list.is_empty() => (list, 2),
                _ => (fallback, 1),
            };
        if args.dry_run {
            println!(
                "{:>3}/{}  {} — {}  →  {}",
                index + 1,
                rows.len(),
                row.track.artist,
                row.track.title,
                artists.join(", ")
            );
        } else if !artists.is_empty() {
            lib.update_artists(&row.track.key, &artists, version)?;
            if let Some(primary) = artists.first() {
                lib.set_album_artist(&row.track.key, primary)?;
            }
            updated += 1;
            println!(
                "{:>3}/{}  {}  →  {}",
                index + 1,
                rows.len(),
                row.track.title,
                artists.join(", ")
            );
        }
        // No saturar la API anónima de Spotify.
        std::thread::sleep(Duration::from_millis(900));
    }
    if args.dry_run {
        println!("dry-run: no se ha tocado nada");
    } else {
        println!("pistas actualizadas: {updated}");
    }
    Ok(())
}

fn run_doctor() -> Result<()> {
    let tools = ToolStatus::detect();
    println!("spote {}", env!("CARGO_PKG_VERSION"));
    println!("\nbinarios:");
    for (name, present) in [
        ("mpv", tools.mpv),
        ("ffmpeg", tools.ffmpeg),
        ("yt-dlp", tools.yt_dlp),
        ("parec", tools.parec),
    ] {
        println!("  {:<8} {}", name, if present { "ok" } else { "FALTA" });
    }
    if spote_core::util::which("mpv").is_some() {
        if let Ok(output) = std::process::Command::new("mpv").arg("--version").output() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(first) = text.lines().next() {
                println!("  mpv: {}", first.trim());
            }
        }
    }
    if spote_core::stream::ytdlp_available() {
        if let Ok(output) = std::process::Command::new(spote_core::stream::ytdlp_bin())
            .arg("--version")
            .output()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(first) = text.lines().next() {
                println!("  yt-dlp: {}", first.trim());
            }
        }
    }
    println!("\nrutas:");
    println!("  db      {}", config::db_path().display());
    println!("  media   {}", Config::load().media_dir().display());
    println!("  config  {}", config::config_path().display());
    println!("  cache   {}", config::cache_dir().display());
    let lib = Library::open(&config::db_path())?;
    println!(
        "\nlibrería: {} pistas, {} descargadas",
        lib.count().unwrap_or(0),
        lib.ready_count().unwrap_or(0)
    );
    println!(
        "mpris: {}",
        if spote_core::spotify::SpotifyWatcher::session_bus_available() {
            "bus de sesión disponible"
        } else {
            "sin bus de sesión"
        }
    );
    Ok(())
}

fn run_tui(args: Args) -> Result<()> {
    // Log a fichero: nunca a la terminal (rompería el render).
    init_tracing();
    // Hitos del arranque: con `SPOTE_LOG=info` el log dice en qué paso se
    // quedó cuando la UI no llega a pintarse.
    let boot = Instant::now();
    tracing::info!("boot: arrancando");

    let mut cfg = Config::load();
    tracing::info!(
        "boot: config cargada ({:?}) db={}",
        boot.elapsed(),
        config::db_path().display()
    );
    spote_core::stream::configure_ytdlp_auth(
        &cfg.stream.cookies_from_browser,
        &cfg.stream.cookies_file,
    );
    if args.follow {
        cfg.ui.follow_spotify = true;
    }
    if args.no_viz {
        cfg.ui.viz_enabled = false;
    }
    if let Some(art) = args.art {
        cfg.ui.art_mode = art;
    }
    if let Some(viz) = args.viz {
        cfg.ui.viz = viz;
    }
    if let Some(fps) = args.fps {
        cfg.ui.fps = fps.clamp(MIN_FPS, MAX_FPS);
    }
    if ArtMode::parse(&cfg.ui.art_mode).is_none() {
        cfg.ui.art_mode = "plain".into();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("no se pudo crear el runtime")?;

    let mut app = App::new(cfg.clone())?;
    tracing::info!("boot: app creada ({:?})", boot.elapsed());
    app.start_artist_backfill();
    app.start_mpris();
    tracing::info!("boot: backfill y mpris lanzados ({:?})", boot.elapsed());
    match runtime.block_on(app.connect_player()) {
        Ok(()) => tracing::info!("boot: mpv conectado ({:?})", boot.elapsed()),
        Err(err) => {
            tracing::info!("boot: mpv no disponible ({err}) a los {:?}", boot.elapsed());
            app.toast(format!("mpv no disponible: {err}"), ToastKind::Error);
        }
    }

    let mut stdout = std::io::stdout();
    enable_raw_mode().context("no se pudo activar el modo raw")?;
    tracing::info!("boot: modo raw ({:?})", boot.elapsed());
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        cursor::Hide,
        crossterm::terminal::SetTitle(cfg.app.name.clone())
    )?;
    // Las teclas con modificadores (shift+flechas) se anuncian si el terminal
    // soporta el protocolo; si no, crossterm lo ignora.
    let _ = execute!(
        stdout,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );

    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = restore_terminal();
        hook(info);
    }));

    let backend = CrosstermBackend::new(std::io::stdout());
    let mut terminal = Terminal::new(backend)?;
    clear_screen(&mut terminal)?;
    tracing::info!("boot: terminal listo ({:?})", boot.elapsed());

    // El techo lo pone el terminal: por encima de su refresco no muestra nada
    // nuevo y el coste por frame (buffer completo + salida) se multiplica. Se
    // admite hasta 240 para terminales de refresco alto; `fx_fps` decide a qué
    // ritmo avanza el canvas de los efectos.
    let fps = cfg.ui.fps.clamp(MIN_FPS, MAX_FPS) as f32;
    let frame_budget = Duration::from_secs_f32(1.0 / fps);
    let mut last = Instant::now();
    let result = event_loop(&mut terminal, &mut app, frame_budget, &mut last);
    let _ = restore_terminal();
    if app.update_finished == Some(true) {
        println!("· spote actualizado · vuelve a abrirlo para usar la versión nueva");
    }
    result
}

/// Ritmo del bucle cuando nada anima (efectos en pausa incluidos). 50 ms
/// mantiene los comandos del mini y del socket al día sin repintar de más.
const IDLE_POLL: Duration = Duration::from_millis(50);

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    app: &mut App,
    budget: Duration,
    last: &mut Instant,
) -> Result<()> {
    let mut hires = hires::HiResState::default();
    let mut stdout = std::io::stdout();
    let mut first_frame = true;
    loop {
        let now = Instant::now();
        let dt = now.duration_since(*last).as_secs_f32().min(0.1);
        *last = now;

        app.tick(dt);
        if app.hard_clear {
            app.hard_clear = false;
            clear_screen(terminal)?;
            hires.reset(&mut stdout);
        }
        let animating = app.animating();
        // Un solo bloque atómico para celdas + imágenes Kitty: evita el
        // parpadeo de ver el buffer a medio pintar. Si el terminal no soporta
        // DEC 2026, ignora las secuencias.
        let _ = execute!(stdout, BeginSynchronizedUpdate);
        let drawn = terminal.draw(|frame| {
            let area = frame.area();
            let buffer = frame.buffer_mut();
            ui::draw(app, buffer, area);
        });
        hires::render(&mut stdout, app, &mut hires);
        // Sin cerrar el bloque sincronizado el terminal se queda congelado en
        // el último frame: se cierra siempre, aunque el dibujo haya fallado.
        let _ = execute!(stdout, EndSynchronizedUpdate);
        drawn?;
        if first_frame {
            first_frame = false;
            let pal = *app.palette.current();
            tracing::info!(
                "boot: primer frame pintado tab={:?} fullscreen={:?} zen={} viz={} pista={:?} png={} main={:?} text={:?} bg={:?}",
                app.tab,
                app.fullscreen,
                app.zen,
                app.show_viz,
                app.now.track.as_ref().map(|t| t.title.clone()),
                app.art_png.is_some(),
                app.last_main,
                pal.text,
                pal.bg
            );
        }
        if app.should_quit {
            // Lo que el debounce dejó pendiente se escribe al salir.
            app.flush_config(true);
            return Ok(());
        }

        // Con animación, al ritmo de `fps`; parado, a 20 Hz (`IDLE_POLL`).
        // Antes se repintaba a 60-120 Hz siempre, incluso con la UI congelada.
        let wait = if app.game.is_active() {
            // El juego juzga y desplaza notas a 60 Hz, sin depender de `cfg.ui.fps`.
            Duration::from_secs_f32(1.0 / 60.0).saturating_sub(last.elapsed())
        } else if animating {
            // El reloj de efectos decide cuándo cambia el canvas; el bucle solo
            // tiene que llegar a tiempo para no perder ese frame. El tope de
            // 30 fps que había aquí hacía que V y zen fueran a tirones.
            budget.saturating_sub(last.elapsed())
        } else if let Some(hz) = app.idle_effect_hz() {
            // En pausa el efecto sigue avanzando: se espera a su siguiente
            // frame en vez de dormir el sondeo de reposo, que lo dejaba a
            // tirones.
            Duration::from_secs_f32(1.0 / hz.max(1.0)).saturating_sub(last.elapsed())
        } else {
            IDLE_POLL
        };
        if event::poll(wait)? {
            loop {
                match event::read()? {
                    Event::Key(key) => {
                        // `Repeat` es la repetición por mantener pulsada una
                        // tecla (Kitty y terminales modernos la mandan como
                        // evento propio): ignorarla rompía el autorepeat.
                        if matches!(
                            key.kind,
                            crossterm::event::KeyEventKind::Press
                                | crossterm::event::KeyEventKind::Repeat
                        ) {
                            app.on_key(key);
                        }
                    }
                    Event::Mouse(mouse) => app.on_mouse(mouse),
                    Event::Resize(_, _) => {
                        // No se borra el arte: se mantiene la imagen anterior
                        // escalada hasta que el worker entregue el tamaño nuevo.
                        app.hard_clear = true;
                        // Tras limpiar el terminal hay que volver a sellar el
                        // frame una vez; el resto de frames no lo necesitan.
                        app.needs_seal = true;
                    }
                    _ => {}
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }
}

fn init_tracing() {
    let path = config::cache_dir().join("spote.log");
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new("/tmp")));
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = tracing_subscriber::fmt()
            .with_writer(std::sync::Mutex::new(file))
            .with_env_filter(
                // Los hitos de `spote` van a INFO por defecto: cuando la UI no
                // llega a pintarse, el log tiene que decir dónde se quedó sin
                // pedirle a nadie que exporte variables antes.
                tracing_subscriber::EnvFilter::try_from_env("SPOTE_LOG").unwrap_or_else(|_| {
                    tracing_subscriber::EnvFilter::new("warn,spote=info,spote_core=info")
                }),
            )
            .with_ansi(false)
            .try_init();
    }
}

/// Limpia la pantalla y deja el buffer preparado para repintarlo todo.
///
/// No sirve `Terminal::clear`: en ratatui 0.30 pregunta la posición del cursor
/// (`ESC[6n`) para restaurarla después, y si el terminal no contesta —o stdin no
/// es la tty— el arranque muere con "The cursor position could not be read
/// within a normal duration". `resize` limpia el viewport y reinicia el buffer
/// sin preguntar nada.
fn clear_screen(terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>) -> Result<()> {
    let area = terminal.size()?.into();
    terminal.resize(area)?;
    Ok(())
}

fn restore_terminal() -> Result<()> {
    let mut stdout = std::io::stdout();
    // Si la salida ocurre entre Begin y End de un bloque sincronizado (panic a
    // mitad de frame, ctrl+c en el arranque), el terminal se queda mostrando el
    // frame viejo o en blanco. Cerrar el bloque siempre y antes de salir de la
    // pantalla alternativa deja el terminal usable.
    let _ = execute!(stdout, EndSynchronizedUpdate);
    let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    execute!(
        stdout,
        LeaveAlternateScreen,
        DisableMouseCapture,
        cursor::Show
    )?;
    disable_raw_mode()?;
    Ok(())
}

/// Prueba el Rich Presence: conecta, manda la actividad y la mantiene viva unos
/// segundos (al salir, Discord la borra).
fn run_discord(args: &Args) -> Result<()> {
    let id = args
        .discord_id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            let from_config = Config::load().discord.client_id;
            (!from_config.trim().is_empty()).then_some(from_config)
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "uso: spote discord --id <application-id>\n                 (o pon el ID en [discord] client_id de config.toml)"
            )
        })?;

    if args.save_discord {
        let mut cfg = Config::load();
        cfg.discord.client_id = id.trim().to_string();
        cfg.discord.enabled = true;
        cfg.save().context("no pude guardar config.toml")?;
        println!("id guardado en {}", config::config_path().display());
    }
    println!("conectando con Discord (app {id}) …");
    let mut ipc = spote_core::discord::DiscordIpc::connect(&id)?;

    let mut watcher = SpotifyWatcher::new();
    let activity = match watcher.poll().and_then(|state| state.track) {
        Some(track) => {
            let mut state = track.artist.clone();
            if let Some(album) = track.album.as_deref().filter(|album| !album.is_empty()) {
                state = format!("{state} · {album}");
            }
            spote_core::discord::Activity {
                details: track.title.clone(),
                state,
                start_ms: Some(
                    (std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|elapsed| elapsed.as_millis() as i64)
                        .unwrap_or(0))
                        - track.duration_ms as i64 / 3,
                ),
                end_ms: None,
                large_image: track.art_url.clone(),
                large_text: None,
                small_image: None,
                small_text: Some("spote".into()),
                buttons: track
                    .key
                    .strip_prefix("spotify:track:")
                    .map(|id| {
                        vec![(
                            "Abrir en Spotify".to_string(),
                            format!("https://open.spotify.com/track/{id}"),
                        )]
                    })
                    .unwrap_or_default(),
            }
        }
        None => spote_core::discord::Activity {
            details: "Prueba de spote".into(),
            state: "Rich Presence funcionando".into(),
            start_ms: None,
            end_ms: None,
            large_image: None,
            large_text: None,
            small_image: None,
            small_text: Some("spote".into()),
            buttons: vec![],
        },
    };
    ipc.set_activity(&activity)?;
    println!("enviado: {} — {}", activity.details, activity.state);

    let seconds = args.seconds.unwrap_or(12);
    println!("manteniendo {seconds}s (mira tu perfil de Discord)…");
    std::thread::sleep(Duration::from_secs(seconds));
    ipc.clear().ok();
    Ok(())
}
