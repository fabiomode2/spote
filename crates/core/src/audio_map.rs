//! Mapa de "feeling" de una canción completa.
//!
//! `audio::Analyzer` está pensado para tiempo real; aquí se le pasa el fichero
//! entero decodificado por ffmpeg tan rápido como permita la CPU y se guarda un
//! resumen cada ~255 ms (≈4 muestras por segundo) más la lista de secciones
//! (intro, subida, drop, coro...). La TUI consulta por milisegundo y no toca el
//! hilo de dibujo: `analyze_file` es síncrono y quien lo llama decide lanzarlo
//! en un hilo aparte.

use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};

// `RATE` y `HOP` se importan del analizador en vez de duplicarlos con un
// comentario "coincide con": si allí cambian, aquí deja de compilar.
use crate::audio::{Analyzer, AudioFrame, BANDS, HOP, RATE, WINDOW};

/// 11 frames ≈ 255 ms → unas 4 muestras por segundo.
const FRAMES_PER_BUCKET: usize = 11;
/// Tope base del análisis de un fichero, más un margen por segundo de audio ya
/// decodificado (ver `DECODE_MS_PER_AUDIO_SEC`).
const DECODE_TIMEOUT_BASE: Duration = Duration::from_secs(30);
/// 50 ms de margen por segundo de audio ≈ 20× tiempo real: un ffmpeg colgado no
/// bloquea al llamante para siempre y un directo de 3 h conserva holgura.
const DECODE_MS_PER_AUDIO_SEC: u64 = 50;
/// Muestras que cubre un bucket.
const SAMPLES_PER_BUCKET: usize = HOP * FRAMES_PER_BUCKET;
/// Separación entre buckets en milisegundos (aproximada; los buckets reales
/// se etiquetan con `bucket_at_ms`, sin truncar).
pub const BUCKET_MS: u64 = SAMPLES_PER_BUCKET as u64 * 1000 / RATE as u64;

/// Milisegundos exactos en que empieza el bucket `index`. `BUCKET_MS` trunca
/// 255.46 ms a 255: usar `i * BUCKET_MS` acumula ~430 ms de desfase en 4 min.
pub fn bucket_at_ms(index: usize) -> u64 {
    (index as u64 * SAMPLES_PER_BUCKET as u64 * 1000) / RATE as u64
}

// Umbrales del detector de secciones, todos relativos a la energía media.
const MIN_SECTION_BUCKETS: usize = 8; // ~2 s: lo más corto se funde
const SMOOTH_BUCKETS: usize = 4; // ~1 s de media móvil centrada
const SLOPE_BUCKETS: usize = 8; // ~2 s para medir la pendiente
const SUSTAIN_BUCKETS: usize = 12; // ~3 s de energía sostenida
const DROP_WINDOW: usize = 16; // el drop dura como mucho ~4 s
const RISE_THRESHOLD: f32 = 0.12; // subida en "medias de canción"
const QUIET_LEVEL: f32 = 0.35;
const VERSE_LEVEL: f32 = 0.72;
const CHORUS_LEVEL: f32 = 0.95;
const DROP_LEVEL: f32 = 1.15;

/// Resumen de ~255 ms de canción. Todo 0..1 salvo el tiempo y el flag de golpe.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SongBucket {
    pub at_ms: u64,
    pub energy: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub vocal: f32,
    pub beat: bool,
}

impl SongBucket {
    fn from_frame(at_ms: u64, frame: &AudioFrame, beat: bool) -> Self {
        Self {
            at_ms,
            energy: frame.energy.clamp(0.0, 1.0),
            bass: frame.bass.clamp(0.0, 1.0),
            mid: frame.mid.clamp(0.0, 1.0),
            treble: frame.treble.clamp(0.0, 1.0),
            vocal: frame.vocal.clamp(0.0, 1.0),
            beat,
        }
    }
}

/// Papel de una sección dentro del tema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SongSectionKind {
    #[default]
    Intro,
    Verse,
    Build,
    Drop,
    Chorus,
    Bridge,
    Quiet,
    Outro,
}

impl SongSectionKind {
    /// Identificador estable para logs y caché (la UI decide cómo pintarlo).
    pub fn label(self) -> &'static str {
        match self {
            Self::Intro => "intro",
            Self::Verse => "verso",
            Self::Build => "subida",
            Self::Drop => "drop",
            Self::Chorus => "estribillo",
            Self::Bridge => "puente",
            Self::Quiet => "tranquilo",
            Self::Outro => "salida",
        }
    }
}

/// Tramo continuo con un mismo papel.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SongSection {
    pub start_ms: u64,
    pub end_ms: u64,
    pub kind: SongSectionKind,
    pub energy: f32,
}

/// Qué instrumento ha golpeado en un onset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnsetKind {
    #[default]
    Kick,
    Snare,
    Melody,
    Hat,
    /// Golpe destacado sobre toda la canción: el primer impacto de un drop, que
    /// es justo lo que la canción venía preparando.
    Accent,
}

impl OnsetKind {
    /// Identificador estable para logs y caché.
    pub fn label(self) -> &'static str {
        match self {
            Self::Kick => "bombo",
            Self::Snare => "caja",
            Self::Melody => "melodia",
            Self::Hat => "charles",
            Self::Accent => "acento",
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Kick => 0,
            Self::Snare => 1,
            Self::Melody => 2,
            Self::Hat => 3,
            Self::Accent => 4,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Kick),
            1 => Some(Self::Snare),
            2 => Some(Self::Melody),
            3 => Some(Self::Hat),
            4 => Some(Self::Accent),
            _ => None,
        }
    }
}

/// Un golpe real de la canción, con lo que hace falta para colocar una nota y
/// decidir en qué carril va.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SongOnset {
    /// Instante del golpe en ms, ya compensado el retardo del analizador.
    pub time_ms: u32,
    pub kind: OnsetKind,
    /// Fuerza relativa 0..1 (el percentil 98 de la canción vale 1).
    pub strength: f32,
    /// Centroide espectral 0..1: 0 = grave, 1 = agudo.
    pub centroid: f32,
    /// Altura relativa 0..1 dentro de la banda de melodía.
    pub pitch: f32,
    /// Cuánto siguió sonando el golpe (0..1500 ms): la longitud de un hold.
    pub sustain_ms: u16,
    /// Energía relativa del grave (bombo, bajo) en el instante del golpe, 0..1.
    pub bass: f32,
    /// Energía relativa de la voz y la melodía (≈300 Hz-3,5 kHz), 0..1.
    pub vocal: f32,
    /// Energía relativa del agudo (charles, platos, aire), 0..1.
    pub treble: f32,
}

// ---------------------------------------------------------------------------
// Detección de onsets
// ---------------------------------------------------------------------------

/// Retardo fijo del detector, en ms.
///
/// La ventana de la FFT (2048 muestras, 92.9 ms) hace que el **pico de nivel**
/// de un golpe caiga en el frame cuyo centro coincide con el golpe, es decir
/// `WINDOW/2 - HOP` muestras (≈23 ms) después de que el golpe haya entrado en
/// la ventana. Se descuenta al fechar el onset, que además se fecha por el pico
/// de nivel y no por el de flujo (ver `OnsetDetector::push`).
pub const ONSET_LATENCY_MS: u32 = 21;
/// Familias: bombo, caja, melodía y charles.
const ONSET_FAMILIES: usize = 4;
/// Bandas de cada familia sobre el espectro logarítmico de 64 bandas
/// (40 Hz..11 kHz con `RATE`).
const FAMILY_BANDS: [(usize, usize); ONSET_FAMILIES] = [
    (0, 9),      // bombo   ~40-90 Hz
    (18, 34),    // caja    ~200-800 Hz
    (23, 49),    // melodía ~300-3 kHz
    (55, BANDS), // charles ~5-11 kHz
];
/// Frames de historia para la media y la desviación de cada familia
/// (43 × 23 ms ≈ 1 s).
const FLUX_WINDOW: usize = 43;
/// Umbral adaptativo: media + `FLUX_SIGMAS` desviaciones.
const FLUX_SIGMAS: f32 = 1.5;
/// Un flujo por debajo de esto es ruido de fondo, no un golpe.
const ONSET_MIN_FLUX_DB: f32 = 2.5;
/// Sesgo por familia al desempatar: un golpe de banda ancha (un impulso, una
/// caja sin bombo) sube igual en todas y el que manda es el grave.
const FAMILY_BIAS: f32 = 0.05;
/// Separación mínima entre golpes, en ms.
const ONSET_GLOBAL_REFRACTORY_MS: f32 = 60.0;
const ONSET_FAMILY_REFRACTORY_MS: f32 = 45.0;
/// Tope de `sustain_ms`.
const ONSET_MAX_SUSTAIN_MS: f32 = 1500.0;
/// El golpe de flujo (caja, charles) sigue vivo mientras su flujo supere esta
/// fracción del pico.
const ONSET_SUSTAIN_RATIO: f32 = 0.25;
/// Un golpe cuya **banda** siga por encima de esta fracción de su pico es una
/// nota mantenida, y `sustain_ms` es cuánto aguanta: la voz de un verso que se
/// alarga, un pad, una nota de bajo. Medir el sustento con el flujo del
/// transitorio no servía: el flujo se apaga en un frame (~23 ms) y todo hold
/// salía con 0 ms, así que el chart no tenía ni una nota mantenida.
const ONSET_LEVEL_SUSTAIN_RATIO: f32 = 0.42;
/// Banda que sostiene a cada familia: el bombo vive del grave y la melodía de la
/// voz. Caja y charles no se miden por nivel: un charles no se sostiene, se
/// repite.
const FAMILY_SUSTAIN_GROUP: [Option<usize>; ONSET_FAMILIES] =
    [Some(BASS_GROUP), None, Some(VOICE_GROUP), None];
/// Suelo de dB para el logaritmo: el silencio digital no es `-inf`.
const DB_FLOOR: f32 = -90.0;

/// Familia de la melodía dentro de `FAMILY_BANDS`: es la que además escucha
/// cambios de altura, no solo subidas de nivel.
const MELODY_FAMILY: usize = 2;
/// Grupos de energía que se guardan de cada golpe, sobre el mismo espectro
/// logarítmico: grave, voz y agudo. No coinciden con `FAMILY_BANDS` porque
/// aquí interesa el timbre (qué suena) y no el transitorio (quién golpea).
const ONSET_GROUPS: [(usize, usize); 3] = [
    (0, 16),     // grave  ~40-160 Hz
    (23, 51),    // voz    ~300 Hz-3,5 kHz
    (55, BANDS), // agudo  ~5-11 kHz
];
/// Grave dentro de `ONSET_GROUPS`.
const BASS_GROUP: usize = 0;
/// Voz dentro de `ONSET_GROUPS`.
const VOICE_GROUP: usize = 1;
/// Agudo dentro de `ONSET_GROUPS`.
const TREBLE_GROUP: usize = 2;
/// Una nota dominante tiene que sobresalir sobre la media de su banda: en un
/// transitorio de banda ancha el máximo es ruido y no una altura. El listón es
/// bajo a propósito: una voz con vibrato y aire reparte la energía entre varias
/// bandas y con 1,6× se quedaba sin `pitch` justo en las frases cantadas.
const MELODY_PROMINENCE: f32 = 1.35;
/// Salto de altura que ya es otra nota (≈1 semitono: una banda del espectro).
const MELODY_MIN_STEP: f32 = 0.032;
/// Flujo mínimo (dB) del cambio de nota: el vibrato no llega aquí.
const MELODY_MIN_FLUX_DB: f32 = 0.8;
/// Nivel mínimo de voz para creerse un cambio de nota.
const MELODY_MIN_LEVEL: f32 = 5e-4;
/// La voz tiene que estar sonando **ahora**: al menos como su media reciente.
/// Un 0,55 dejaba pasar la cola de la nota anterior (aire, respiración) y
/// enterraba la sílaba que sí entraba.
const MELODY_LEVEL_RATIO: f32 = 0.95;
/// Refractario de la melodía: dos notas cantadas nunca están más juntas.
const MELODY_REFRACTORY_MS: f32 = 90.0;
/// Memoria de la media de voz (por frame, ≈1 s): la referencia de "¿suena?".
const MELODY_BASELINE_RATE: f32 = 0.02;

/// Golpe en curso, para medir cuánto dura.
#[derive(Debug, Clone, Copy)]
struct ActiveOnset {
    /// Índice en `OnsetDetector::onsets`.
    index: usize,
    start_ms: f32,
    peak_flux: f32,
    /// Pico de la banda que sostiene el golpe (voz o grave).
    peak_level: f32,
    /// Banda que lo sostiene; `None` en las familias que se miden por flujo.
    level_group: Option<usize>,
}

/// Estado de una familia entre frames: historial del flujo para el umbral
/// adaptativo, el refractario propio y el golpe que está sonando.
#[derive(Debug)]
struct Family {
    /// Flujo de los frames anteriores (media y desviación adaptativas).
    history: Vec<f32>,
    /// Último onset de esta familia (refractario propio).
    last_onset_ms: f32,
    active: Option<ActiveOnset>,
}

impl Family {
    fn new() -> Self {
        Self {
            history: Vec::with_capacity(FLUX_WINDOW),
            last_onset_ms: f32::NEG_INFINITY,
            active: None,
        }
    }
}

/// Lo que se guarda de cada frame para decidir un pico **con dos frames de
/// ventaja**: el futuro es justo lo que distingue un golpe de una subida.
#[derive(Debug, Clone, Copy)]
struct FrameRecord {
    frame: usize,
    /// Nivel medio del espectro en dB (sin AGC): decide *cuándo* fue el golpe.
    level: f32,
    flux: [f32; ONSET_FAMILIES],
    z: [f32; ONSET_FAMILIES],
    threshold: [f32; ONSET_FAMILIES],
    centroid: f32,
    pitch: f32,
    /// ¿Hay una nota dominante? El silencio devuelve 0.5, que no es una altura.
    pitch_valid: bool,
    /// Energía lineal por grupo: grave, voz y agudo.
    bands: [f32; 3],
}

/// Detector de onsets sobre bandas crudas. Se le mete un frame cada `HOP`.
///
/// La señal es el **flujo espectral** en dB (media de las subidas de cada banda,
/// rectificadas a media onda): un golpe es un salto de energía, no energía. El
/// umbral es adaptativo por familia (media + 1.5σ de ~1 s) porque una canción
/// masterizada a -8 dBFS y otra a -20 no pueden compartir un número fijo.
///
/// El flujo dice **que** hay un golpe; el instante lo pone el pico de nivel de
/// la ventana. Es la única forma de no irse 40 ms: la subida del flujo se
/// adelanta al golpe según dónde caiga dentro de la FFT, y el nivel no.
///
/// Además del transitorio se escucha el **cambio de nota**: si la voz está
/// sonando y su altura dominante salta de banda, hay un golpe melódico
/// (`OnsetKind::Melody`) aunque no haya percusión. Sin eso el chart solo veía
/// bombos y cajas, y de ahí venía la falta de variedad.
#[derive(Debug)]
pub struct OnsetDetector {
    onsets: Vec<SongOnset>,
    /// dB del frame anterior, para calcular el flujo.
    prev_db: [f32; BANDS],
    families: [Family; ONSET_FAMILIES],
    /// Últimos cuatro frames, del más viejo al más nuevo.
    recent: VecDeque<FrameRecord>,
    /// Instante del último onset aceptado (refractario global).
    last_onset_ms: f32,
    /// Media reciente de la energía de voz: dice si una nota está sonando.
    vocal_baseline: f32,
    hop_ms: f32,
}

impl Default for OnsetDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl OnsetDetector {
    pub fn new() -> Self {
        Self {
            onsets: Vec::new(),
            prev_db: [DB_FLOOR; BANDS],
            families: std::array::from_fn(|_| Family::new()),
            recent: VecDeque::with_capacity(4),
            last_onset_ms: f32::NEG_INFINITY,
            vocal_baseline: 0.0,
            hop_ms: HOP as f32 * 1000.0 / RATE as f32,
        }
    }

    /// Un frame del analizador. `frame_index` es absoluto (0 en el arranque) y
    /// `raw` viene **sin AGC**: el AGC se come justo el salto que se busca.
    pub fn push(&mut self, frame_index: usize, raw: &[f32; BANDS]) {
        let hop = self.hop_ms;
        let now_ms = (frame_index as f32 * hop - ONSET_LATENCY_MS as f32).max(0.0);

        let mut db = [DB_FLOOR; BANDS];
        let mut level = 0.0f32;
        for (slot, value) in db.iter_mut().zip(raw.iter()) {
            *slot = if *value > 1e-7 {
                20.0 * value.log10()
            } else {
                DB_FLOOR
            };
            level += *slot;
        }
        level /= BANDS as f32;

        let (pitch, pitch_valid) = pitch(raw);
        let mut record = FrameRecord {
            frame: frame_index,
            level,
            flux: [0.0; ONSET_FAMILIES],
            z: [0.0; ONSET_FAMILIES],
            threshold: [ONSET_MIN_FLUX_DB; ONSET_FAMILIES],
            centroid: centroid(raw),
            pitch,
            pitch_valid,
            bands: band_energies(raw),
        };
        // Flujo por familia y su estadística (sin mirar el frame actual: el
        // umbral de un golpe se calcula con lo que había *antes* del golpe).
        for (family, (from, to)) in FAMILY_BANDS.iter().copied().enumerate() {
            let mut rise = 0.0f32;
            let mut count = 0usize;
            for (&cur, &prev) in db[from..to.min(BANDS)]
                .iter()
                .zip(&self.prev_db[from..to.min(BANDS)])
            {
                let delta = cur - prev;
                if delta > 0.0 {
                    rise += delta;
                }
                count += 1;
            }
            let flux = if count > 0 { rise / count as f32 } else { 0.0 };
            let (mean, sigma) = stats(&self.families[family].history);
            let threshold = (mean + FLUX_SIGMAS * sigma).max(ONSET_MIN_FLUX_DB);
            let z = if sigma > 1e-3 {
                (flux - mean) / sigma
            } else {
                0.0
            };
            record.flux[family] = flux;
            record.threshold[family] = threshold;
            record.z[family] = z;
        }

        self.recent.push_back(record);
        while self.recent.len() > 4 {
            let _ = self.recent.pop_front();
        }

        // Candidato con dos frames de retardo: el flujo del frame `f-2` tiene
        // que ser el máximo de su vecindad por los dos lados. Sin mirar el
        // futuro, cualquier subida lenta se leería como golpe.
        if self.recent.len() == 4 {
            let previous = self.recent[0];
            let candidate = self.recent[1];
            let next = self.recent[2].flux;
            let after = self.recent[3].flux;
            let mut best: Option<usize> = None;
            let mut best_score = f32::NEG_INFINITY;
            for family in 0..ONSET_FAMILIES {
                let flux = candidate.flux[family];
                if flux < candidate.threshold[family]
                    || flux < previous.flux[family]
                    || flux < next[family]
                    || flux < after[family]
                {
                    continue;
                }
                // El sesgo por familia desempata los golpes de banda ancha en
                // favor del grave sin descolocar los que sí tienen carácter.
                let score = candidate.z[family] - FAMILY_BIAS * family as f32;
                if score > best_score {
                    best = Some(family);
                    best_score = score;
                }
            }
            if let Some(family) = best {
                let mut peak = candidate;
                for record in &self.recent {
                    if record.level > peak.level {
                        peak = *record;
                    }
                }
                let time_ms = (peak.frame as f32 * hop - ONSET_LATENCY_MS as f32).max(0.0);
                let _ = self.emit(family, time_ms, candidate.flux[family], peak);
            }
            // Un golpe de percusión ya ha fechado el frame, pero la voz es otra
            // cosa: una sílaba cantada justo encima del bombo tiene que caer
            // igual. Antes se callaba toda melodía que compartiera frame con un
            // golpe, y en una canción con base eso era *todas*: por eso las
            // `lyrics` no tenían ni una nota suya. La melodía ya lleva su propio
            // refractario, así que no puede duplicarse.
            self.melody_change(previous, candidate);
        }

        let latest = self.recent.back().copied();
        let current = latest
            .map(|record| record.flux)
            .unwrap_or([0.0; ONSET_FAMILIES]);
        let voice = latest.map_or(0.0, |record| record.bands[VOICE_GROUP]);

        // Sostenido: la percusión sigue viva mientras aguante su flujo, pero la
        // voz y el bajo se miden por **nivel de banda**: una nota cantada, un
        // pad o un bajo largo siguen sonando (y siguen por encima de su pico)
        // mucho después de que el transitorio se haya apagado.
        for (family, state) in self.families.iter_mut().enumerate() {
            let Some(active) = state.active else {
                continue;
            };
            let alive = match active.level_group {
                Some(group) => latest.is_some_and(|record| {
                    record.bands[group] > active.peak_level * ONSET_LEVEL_SUSTAIN_RATIO
                }),
                None => current[family] > active.peak_flux * ONSET_SUSTAIN_RATIO,
            };
            if alive {
                let sustain = (now_ms - active.start_ms).clamp(0.0, ONSET_MAX_SUSTAIN_MS);
                if let Some(onset) = self.onsets.get_mut(active.index) {
                    onset.sustain_ms = sustain as u16;
                }
            } else {
                state.active = None;
            }
        }

        // Rotación del historial adaptativo.
        for (state, &flux) in self.families.iter_mut().zip(&current) {
            state.history.push(flux);
            if state.history.len() > FLUX_WINDOW {
                state.history.remove(0);
            }
        }
        self.vocal_baseline += (voice - self.vocal_baseline) * MELODY_BASELINE_RATE;
        self.prev_db = db;
    }

    /// ¿Ha cambiado la nota que suena? Un salto de altura en la banda de voz es
    /// un golpe melódico: el piano que sube, la frase que baja, el coro que
    /// entra. Sin esto el detector solo veía percusión y el chart repetía los
    /// mismos dos carriles.
    ///
    /// Solo mira frames con una nota clara y voz sonando: un charles o un
    /// transitorio de banda ancha también mueven el máximo de banda, y no son
    /// una nota.
    fn melody_change(&mut self, previous: FrameRecord, candidate: FrameRecord) {
        if !candidate.pitch_valid || !previous.pitch_valid {
            return;
        }
        if (candidate.pitch - previous.pitch).abs() < MELODY_MIN_STEP {
            return;
        }
        let voice = candidate.bands[VOICE_GROUP];
        if voice < MELODY_MIN_LEVEL || voice < self.vocal_baseline * MELODY_LEVEL_RATIO {
            return;
        }
        let flux = candidate.flux[MELODY_FAMILY];
        if flux < MELODY_MIN_FLUX_DB {
            return;
        }
        let time_ms = (candidate.frame as f32 * self.hop_ms - ONSET_LATENCY_MS as f32).max(0.0);
        let _ = self.emit(MELODY_FAMILY, time_ms, flux, candidate);
    }

    /// Acepta un golpe si no cae dentro del refractario global ni del suyo.
    /// Devuelve `true` si se ha aceptado.
    fn emit(&mut self, family: usize, time_ms: f32, flux: f32, record: FrameRecord) -> bool {
        // La percusión comparte un refractario global (un mismo transitorio
        // sube varias familias); la melodía solo compite consigo misma, para
        // que un bombo no se coma una nota cantada ni al revés.
        let melodic = family == MELODY_FAMILY;
        if !melodic && time_ms - self.last_onset_ms < ONSET_GLOBAL_REFRACTORY_MS {
            return false;
        }
        let refractory = if melodic {
            MELODY_REFRACTORY_MS
        } else {
            ONSET_FAMILY_REFRACTORY_MS
        };
        if time_ms - self.families[family].last_onset_ms < refractory {
            return false;
        }
        if !melodic {
            self.last_onset_ms = time_ms;
        }
        self.families[family].last_onset_ms = time_ms;
        let level_group = FAMILY_SUSTAIN_GROUP[family];
        let peak_level = level_group.map_or(record.bands[VOICE_GROUP], |group| record.bands[group]);
        let index = self.onsets.len();
        self.onsets.push(SongOnset {
            time_ms: time_ms.round().max(0.0) as u32,
            kind: match family {
                0 => OnsetKind::Kick,
                1 => OnsetKind::Snare,
                MELODY_FAMILY => OnsetKind::Melody,
                _ => OnsetKind::Hat,
            },
            strength: flux,
            centroid: record.centroid.clamp(0.0, 1.0),
            pitch: record.pitch.clamp(0.0, 1.0),
            sustain_ms: 0,
            bass: record.bands[BASS_GROUP].clamp(0.0, 1.0),
            vocal: record.bands[VOICE_GROUP].clamp(0.0, 1.0),
            treble: record.bands[TREBLE_GROUP].clamp(0.0, 1.0),
        });
        self.families[family].active = Some(ActiveOnset {
            index,
            start_ms: time_ms,
            peak_flux: flux,
            peak_level,
            level_group,
        });
        true
    }

    /// Cierra el análisis: ordena, normaliza fuerzas y bandas, y marca los
    /// acentos de los drops.
    ///
    /// `strength` se divide por el percentil 98 de su propio grupo (percusión
    /// por un lado, melodía por otro): la fuerza absoluta en dB no se puede
    /// comparar entre pistas, la relativa sí, y una nota cantada no puede
    /// desaparecer al lado de un bombo de drop.
    pub fn finish(&mut self, sections: &[SongSection]) {
        if self.onsets.is_empty() {
            return;
        }
        // La percusión fecha por el pico de nivel del transitorio y la melodía
        // por el frame del cambio de nota: pueden cruzarse unos milisegundos.
        self.onsets.sort_by_key(|onset| onset.time_ms);
        for melodic in [false, true] {
            normalize_field(
                &mut self.onsets,
                Some(melodic),
                |onset| onset.strength,
                |onset| &mut onset.strength,
            );
        }
        // Las tres bandas comparten referencia: si una canción no tiene agudos,
        // su agudo vale cero y no un "cero relativo" que engañe al chart.
        let mut reference = Vec::with_capacity(self.onsets.len() * 3);
        for onset in &self.onsets {
            reference.extend_from_slice(&[onset.bass, onset.vocal, onset.treble]);
        }
        if let Some(reference) = percentile98(reference.into_iter()) {
            for onset in &mut self.onsets {
                onset.bass = (onset.bass / reference).clamp(0.0, 1.0);
                onset.vocal = (onset.vocal / reference).clamp(0.0, 1.0);
                onset.treble = (onset.treble / reference).clamp(0.0, 1.0);
            }
        }
        for section in sections.iter().filter(|s| s.kind == SongSectionKind::Drop) {
            let start = section.start_ms.min(u64::from(u32::MAX)) as u32;
            let end = section.end_ms.min(u64::from(u32::MAX)) as u32;
            if let Some(onset) = self
                .onsets
                .iter_mut()
                .find(|onset| onset.time_ms >= start && onset.time_ms < end)
            {
                onset.kind = OnsetKind::Accent;
                onset.strength = 1.0;
            }
        }
    }

    pub fn into_onsets(self) -> Vec<SongOnset> {
        self.onsets
    }
}

/// Media y desviación típica de un historial corto.
fn stats(values: &[f32]) -> (f32, f32) {
    if values.is_empty() {
        return (0.0, 0.0);
    }
    let mean = mean(values);
    let variance = values
        .iter()
        .map(|value| {
            let delta = value - mean;
            delta * delta
        })
        .sum::<f32>()
        / values.len() as f32;
    (mean, variance.max(0.0).sqrt())
}

/// Percentil 98 de una lista de fuerzas: la referencia contra la que se mide
/// una canción. `None` si no hay nada que medir.
fn percentile98(values: impl Iterator<Item = f32>) -> Option<f32> {
    let mut sorted: Vec<f32> = values.filter(|value| value.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(f32::total_cmp);
    let index = (((sorted.len() - 1) as f32) * 0.98).round() as usize;
    Some(sorted[index.min(sorted.len() - 1)].max(1e-3))
}

/// Divide un campo de los golpes por el percentil 98 de su grupo y lo recorta
/// a 0..1. Con `group` a `None` se mide contra la canción entera.
fn normalize_field(
    onsets: &mut [SongOnset],
    group: Option<bool>,
    read: fn(&SongOnset) -> f32,
    write: fn(&mut SongOnset) -> &mut f32,
) {
    let wanted = |onset: &SongOnset| match group {
        Some(melodic) => (onset.kind == OnsetKind::Melody) == melodic,
        None => true,
    };
    let mut values: Vec<f32> = Vec::with_capacity(onsets.len());
    for onset in onsets.iter().filter(|onset| wanted(onset)) {
        values.push(read(onset));
    }
    let Some(reference) = percentile98(values.into_iter()) else {
        return;
    };
    for onset in onsets.iter_mut().filter(|onset| wanted(onset)) {
        *write(onset) = (read(onset) / reference).clamp(0.0, 1.0);
    }
}

/// Media de cada grupo del espectro: grave, voz y agudo. Sin AGC y sin
/// normalizar; `finish` es quien los pone en 0..1.
fn band_energies(raw: &[f32; BANDS]) -> [f32; 3] {
    ONSET_GROUPS.map(|(from, to)| mean(&raw[from..to.min(BANDS)]))
}

/// Centroide espectral sobre el índice de banda (que ya es logarítmico).
fn centroid(raw: &[f32; BANDS]) -> f32 {
    let total: f32 = raw.iter().sum();
    if total <= 1e-6 {
        return 0.5;
    }
    let weighted: f32 = raw
        .iter()
        .enumerate()
        .map(|(index, value)| index as f32 * value)
        .sum();
    (weighted / total / (BANDS - 1) as f32).clamp(0.0, 1.0)
}

/// Banda dominante de la melodía, como posición relativa 0..1, y si esa nota
/// existe de verdad: en el silencio o en un transitorio de banda ancha el
/// máximo de una banda es ruido, no una altura.
fn pitch(raw: &[f32; BANDS]) -> (f32, bool) {
    let (from, to) = FAMILY_BANDS[MELODY_FAMILY];
    let to = to.min(BANDS);
    let band = &raw[from..to];
    let spread = mean(band);
    let mut best = 0.0f32;
    let mut found = None;
    for (offset, value) in band.iter().enumerate() {
        if *value > best {
            best = *value;
            found = Some(offset);
        }
    }
    match found {
        Some(offset) if best > 1e-6 && best >= spread * MELODY_PROMINENCE => {
            (offset as f32 / (to - from - 1).max(1) as f32, true)
        }
        _ => (0.5, false),
    }
}

/// Nivel objetivo (RMS aproximado) para igualar el volumen entre pistas.
/// No es un LUFS certificado, pero sí un mismo punto de referencia para todo
/// lo que analiza el reproductor.
pub const TARGET_RMS_DB: f32 = -16.0;
/// Margen de pico que se deja libre al subir una pista floja.
pub const TARGET_PEAK_DB: f32 = -1.5;

/// Mapa precalculado de una canción.
#[derive(Debug, Clone, Default)]
pub struct SongMap {
    pub duration_ms: u64,
    pub buckets: Vec<SongBucket>,
    pub sections: Vec<SongSection>,
    /// Golpes reales de la canción, en orden. Es la materia prima del chart de
    /// onsets: las notas caen donde suena algo, no donde una rejilla supone que
    /// debería sonar.
    pub onsets: Vec<SongOnset>,
    /// dB de RMS medido en la pista completa (aproximación de sonoridad).
    pub rms_db: f32,
    /// dB del pico absoluto de la pista.
    pub peak_db: f32,
    /// Ganancia recomendada para dejar esta pista al mismo nivel que las demás.
    pub loudness_gain_db: f32,
}

impl SongMap {
    /// Construye el mapa desde buckets ya calculados (tests, caché en disco).
    pub fn from_buckets(duration_ms: u64, buckets: Vec<SongBucket>) -> Self {
        // Si no nos dan duración, la deducimos del último bucket.
        let duration_ms = if duration_ms == 0 {
            buckets
                .last()
                .map(|_| bucket_at_ms(buckets.len()))
                .unwrap_or_default()
        } else {
            duration_ms
        };
        let sections = detect_sections(&buckets, duration_ms);
        Self {
            duration_ms,
            buckets,
            sections,
            onsets: Vec::new(),
            rms_db: 0.0,
            peak_db: 0.0,
            loudness_gain_db: 0.0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    /// Bucket que cubre `ms`; si se pasa del final devuelve el último.
    pub fn at(&self, ms: u64) -> Option<&SongBucket> {
        self.index_at(ms).map(|i| &self.buckets[i])
    }

    pub fn energy_at(&self, ms: u64) -> f32 {
        self.at(ms).map(|b| b.energy).unwrap_or(0.0)
    }

    pub fn section_at(&self, ms: u64) -> Option<&SongSection> {
        if self.sections.is_empty() {
            return None;
        }
        let next = self.sections.partition_point(|s| s.start_ms <= ms);
        let section = self.sections.get(next.saturating_sub(1))?;
        (ms >= section.start_ms && ms < section.end_ms).then_some(section)
    }

    /// Energía suavizada (±0.5 s) del momento, 0..1.
    pub fn intensity_at(&self, ms: u64) -> f32 {
        let Some(index) = self.index_at(ms) else {
            return 0.0;
        };
        let lo = index.saturating_sub(2);
        let hi = (index + 3).min(self.buckets.len());
        let window = &self.buckets[lo..hi];
        let sum: f32 = window.iter().map(|b| b.energy).sum();
        (sum / window.len() as f32).clamp(0.0, 1.0)
    }

    fn index_at(&self, ms: u64) -> Option<usize> {
        if self.buckets.is_empty() {
            return None;
        }
        let next = self.buckets.partition_point(|b| b.at_ms <= ms);
        Some(next.saturating_sub(1).min(self.buckets.len() - 1))
    }
}

// ---------------------------------------------------------------------------
// Análisis de un fichero
// ---------------------------------------------------------------------------

/// Analiza `path` de principio a fin. Bloquea: úsalo desde un hilo de trabajo.
///
/// El resultado se guarda en caché (ver `charts_dir`): un fichero de 4 minutos
/// tarda segundos en decodificarse y el mapa no cambia mientras no cambie el
/// fichero. Cualquier problema con la caché es silencioso: se analiza y ya.
pub fn analyze_file(path: &Path) -> Result<SongMap> {
    if path.as_os_str().is_empty() {
        bail!("ruta de audio vacía");
    }
    let key = cache_key(path);
    if let Some(key) = key.as_deref() {
        if let Some(map) = load_cached(&charts_dir(), key) {
            return Ok(map);
        }
    }
    let map = decode_and_analyze(path)?;
    if let Some(key) = key.as_deref() {
        let _ = store_cached(&charts_dir(), key, &map);
    }
    Ok(map)
}

/// Decodifica el fichero con ffmpeg y lo analiza. Sin caché.
fn decode_and_analyze(path: &Path) -> Result<SongMap> {
    let child = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-map",
            "a:0",
            "-f",
            "s16le",
            "-acodec",
            "pcm_s16le",
            "-ac",
            "1",
            "-ar",
            &RATE.to_string(),
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("no se pudo lanzar ffmpeg ({})", path.display()))?;

    // Guard: cualquier `?` de aquí abajo (stdout ausente, lectura fallida)
    // dejaba antes el ffmpeg vivo con un pipe sin lector y, al morir, de zombi
    // porque nadie hacía `wait`.
    let mut guard = ChildGuard {
        child,
        reaped: false,
    };
    let mut stdout = guard
        .child_mut()
        .stdout
        .take()
        .context("ffmpeg sin stdout")?;
    // ffmpeg escribe poco por stderr, pero si el fichero está roto puede soltar
    // bastante: se drena en paralelo para no bloquear el pipe.
    let stderr = guard
        .child_mut()
        .stderr
        .take()
        .map(|stderr| std::thread::spawn(move || drain(stderr)));

    let mut collector = Collector::new();
    let mut decoder = PcmDecoder::default();
    let mut buffer = [0u8; 16 * 1024];
    let mut total: u64 = 0;
    let started = Instant::now();
    loop {
        let read = stdout
            .read(&mut buffer)
            .with_context(|| format!("leyendo PCM de {}", path.display()))?;
        if read == 0 {
            break;
        }
        let samples = decoder.push(&buffer[..read]);
        total += samples.len() as u64;
        collector.push(samples);
        // Presupuesto proporcional al audio ya decodificado (≈20× tiempo real):
        // un ffmpeg atascado con un fichero raro no bloquea al llamante para
        // siempre, y un directo de 3 h conserva margen de sobra.
        let audio_ms = total.saturating_mul(1000) / u64::from(RATE);
        let budget =
            DECODE_TIMEOUT_BASE + Duration::from_millis(audio_ms * DECODE_MS_PER_AUDIO_SEC);
        if started.elapsed() > budget {
            return Err(anyhow!(
                "ffmpeg llevaba {:?} decodificando {} ({:.0} s de audio); se aborta",
                started.elapsed(),
                path.display(),
                audio_ms as f64 / 1000.0
            ));
        }
    }

    let status = guard.wait().context("ffmpeg no terminó")?;
    let detail = stderr
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    if !status.success() {
        let detail = detail.trim();
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!(": {detail}")
        };
        return Err(anyhow!(
            "ffmpeg falló con {status} ({}){suffix}",
            path.display()
        ));
    }
    if total == 0 {
        bail!("ffmpeg no devolvió audio para {}", path.display());
    }
    Ok(collector.finish(total))
}

// ---------------------------------------------------------------------------
// Caché en disco
// ---------------------------------------------------------------------------

/// Versión del formato. Cualquier cambio en el análisis o en el binario sube
/// esto y tira las cachés viejas en vez de servir datos rancios.
pub const MAP_VERSION: u32 = 4;
/// Firma del fichero: sin ella, un `.map` corrupto se confundiría con datos.
const CACHE_MAGIC: &[u8; 8] = b"SPOTMAP\0";

/// Directorio de los mapas cacheados.
fn charts_dir() -> PathBuf {
    crate::config::cache_dir().join("charts")
}

/// Clave de caché: ruta + tamaño + fecha de modificación. Un fichero reescrito
/// cambia y no se sirve el mapa viejo; uno que no se puede `stat` no se cachea.
fn cache_key(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta.modified().ok()?;
    let stamp = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let mut hash = fnv1a(path.to_string_lossy().as_bytes(), 0xCBF2_9CE4_8422_2325);
    hash = fnv1a(&stamp.to_le_bytes(), hash);
    hash = fnv1a(&meta.len().to_le_bytes(), hash);
    Some(format!("{hash:016x}.map"))
}

/// FNV-1a de 64 bits: la misma que usa el chart para la semilla de la pista.
fn fnv1a(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

/// Lee un mapa cacheado. Ante cualquier duda (no está, versión distinta, se
/// corta a medias, datos imposibles) devuelve `None` y se analiza de nuevo.
fn load_cached(dir: &Path, key: &str) -> Option<SongMap> {
    let bytes = std::fs::read(dir.join(key)).ok()?;
    let mut reader = ByteReader::new(&bytes);
    if reader.take(CACHE_MAGIC.len())? != CACHE_MAGIC {
        return None;
    }
    if reader.u32()? != MAP_VERSION
        || reader.u32()? != RATE
        || reader.u32()? != HOP as u32
        || reader.u32()? != WINDOW as u32
    {
        return None;
    }
    let duration_ms = reader.u64()?;
    let rms_db = reader.f32()?;
    let peak_db = reader.f32()?;
    let loudness_gain_db = reader.f32()?;

    let bucket_count = reader.u32()? as usize;
    // Un mapa de 4 min tiene ~940 buckets: 10 M es imposible y evita reservar
    // memoria a lo loco si el fichero está corrupto.
    if bucket_count > 10_000_000 {
        return None;
    }
    let mut buckets = Vec::with_capacity(bucket_count);
    let mut previous = 0u64;
    for index in 0..bucket_count {
        let at_ms = reader.u64()?;
        if index > 0 && at_ms <= previous {
            return None;
        }
        previous = at_ms;
        let energy = reader.f32()?;
        let bass = reader.f32()?;
        let mid = reader.f32()?;
        let treble = reader.f32()?;
        let vocal = reader.f32()?;
        let beat = reader.u8()? != 0;
        buckets.push(SongBucket {
            at_ms,
            energy,
            bass,
            mid,
            treble,
            vocal,
            beat,
        });
    }

    let onset_count = reader.u32()? as usize;
    if onset_count > 1_000_000 {
        return None;
    }
    let mut onsets = Vec::with_capacity(onset_count);
    for _ in 0..onset_count {
        let time_ms = reader.u32()?;
        let kind = OnsetKind::from_code(reader.u8()?)?;
        let strength = reader.f32()?;
        let centroid = reader.f32()?;
        let pitch = reader.f32()?;
        let bass = reader.f32()?;
        let vocal = reader.f32()?;
        let treble = reader.f32()?;
        let sustain_ms = reader.u16()?;
        onsets.push(SongOnset {
            time_ms,
            kind,
            strength,
            centroid,
            pitch,
            sustain_ms,
            bass,
            vocal,
            treble,
        });
    }

    let mut map = SongMap::from_buckets(duration_ms, buckets);
    map.onsets = onsets;
    map.rms_db = rms_db;
    map.peak_db = peak_db;
    map.loudness_gain_db = loudness_gain_db;
    Some(map)
}

/// Guarda un mapa. Escribe a `.tmp` y renombra: un `kill -9` a mitad deja el
/// fichero viejo (o ninguno), nunca uno truncado que parezca válido.
fn store_cached(dir: &Path, key: &str, map: &SongMap) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(key);
    let temp = dir.join(format!("{key}.tmp"));
    let mut bytes = Vec::with_capacity(32 + map.buckets.len() * 25 + map.onsets.len() * 44);
    bytes.extend_from_slice(CACHE_MAGIC);
    for value in [MAP_VERSION, RATE, HOP as u32, WINDOW as u32] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&map.duration_ms.to_le_bytes());
    for value in [map.rms_db, map.peak_db, map.loudness_gain_db] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&(map.buckets.len() as u32).to_le_bytes());
    for bucket in &map.buckets {
        bytes.extend_from_slice(&bucket.at_ms.to_le_bytes());
        for value in [
            bucket.energy,
            bucket.bass,
            bucket.mid,
            bucket.treble,
            bucket.vocal,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.push(u8::from(bucket.beat));
    }
    bytes.extend_from_slice(&(map.onsets.len() as u32).to_le_bytes());
    for onset in &map.onsets {
        bytes.extend_from_slice(&onset.time_ms.to_le_bytes());
        bytes.push(onset.kind.code());
        for value in [
            onset.strength,
            onset.centroid,
            onset.pitch,
            onset.bass,
            onset.vocal,
            onset.treble,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&onset.sustain_ms.to_le_bytes());
    }
    std::fs::write(&temp, &bytes)?;
    std::fs::rename(&temp, &path)
}

/// Lector de campos little-endian que **nunca** se sale del buffer.
struct ByteReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let slice = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|slice| slice[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)
            .and_then(|slice| <[u8; 2]>::try_from(slice).ok())
            .map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
            .map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .and_then(|slice| <[u8; 8]>::try_from(slice).ok())
            .map(u64::from_le_bytes)
    }

    fn f32(&mut self) -> Option<f32> {
        self.take(4)
            .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
            .map(f32::from_le_bytes)
    }
}

/// Hijo de `ffmpeg` que **siempre** se mata y se recolecta al salir, aunque el
/// análisis aborte a medias por un `?`.
struct ChildGuard {
    child: Child,
    reaped: bool,
}

impl ChildGuard {
    fn child_mut(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Espera al hijo y marca que ya está recolectado para que `Drop` no repita.
    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        let status = self.child.wait();
        self.reaped = status.is_ok();
        status
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Análisis puro sobre muestras mono ya decodificadas a 22050 Hz (-1..1).
pub fn analyze_samples(samples: &[f32]) -> SongMap {
    let mut collector = Collector::new();
    collector.push(samples);
    collector.finish(samples.len() as u64)
}

/// Acumula frames del analizador y los cierra en buckets de ~255 ms.
struct Collector {
    analyzer: Analyzer,
    onsets: OnsetDetector,
    buckets: Vec<SongBucket>,
    frames: usize,
    /// Frames analizados desde el principio: el detector fecha por índice
    /// absoluto, no por el frame dentro del bucket.
    total_frames: usize,
    beat: bool,
    last: AudioFrame,
    sum_sq: f64,
    peak: f32,
    samples: u64,
}

impl Collector {
    fn new() -> Self {
        Self {
            analyzer: Analyzer::new(RATE),
            onsets: OnsetDetector::new(),
            buckets: Vec::new(),
            frames: 0,
            total_frames: 0,
            beat: false,
            last: AudioFrame::default(),
            sum_sq: 0.0,
            peak: 0.0,
            samples: 0,
        }
    }

    /// Acepta cualquier longitud; lo que no complete frame queda en el analizador.
    fn push(&mut self, samples: &[f32]) {
        for &sample in samples {
            if sample.is_finite() {
                self.sum_sq += f64::from(sample) * f64::from(sample);
                self.peak = self.peak.max(sample.abs());
                self.samples += 1;
            }
        }
        for chunk in samples.chunks(HOP) {
            if !self.analyzer.push(chunk) {
                continue; // todavía no hay frame completo
            }
            // El detector de onsets trabaja con el espectro sin AGC y a ritmo de
            // frame: un golpe es un salto entre dos frames consecutivos.
            let index = self.total_frames;
            self.total_frames += 1;
            let raw = *self.analyzer.raw_bands();
            self.onsets.push(index, &raw);
            self.frames += 1;
            let frame = self.analyzer.frame();
            self.beat |= frame.beat;
            self.last = frame;
            if self.frames >= FRAMES_PER_BUCKET {
                self.close();
            }
        }
    }

    fn close(&mut self) {
        let at_ms = bucket_at_ms(self.buckets.len());
        self.buckets
            .push(SongBucket::from_frame(at_ms, &self.last, self.beat));
        self.frames = 0;
        self.beat = false;
    }

    fn finish(mut self, total_samples: u64) -> SongMap {
        if self.frames > 0 {
            self.close();
        }
        let duration_ms = total_samples * 1000 / RATE as u64;
        let mut map = SongMap::from_buckets(duration_ms, self.buckets);
        // Los onsets se cierran después de las secciones: el acento de un drop
        // se marca mirando dónde cayó la sección, no el flujo.
        self.onsets.finish(&map.sections);
        map.onsets = self.onsets.into_onsets();
        if self.samples > 0 {
            let rms = (self.sum_sq / self.samples as f64).sqrt() as f32;
            map.rms_db = db(rms);
            map.peak_db = db(self.peak);
            // Ganancia para igualar el nivel, sin subir el pico por encima del
            // margen: primero se respeta el headroom y luego el objetivo. Un
            // fichero en silencio no se amplifica.
            if map.rms_db > -60.0 {
                let target = TARGET_RMS_DB - map.rms_db;
                let headroom = TARGET_PEAK_DB - map.peak_db;
                map.loudness_gain_db = target.min(headroom).clamp(-18.0, 18.0);
            } else {
                map.loudness_gain_db = 0.0;
            }
            if !map.loudness_gain_db.is_finite() {
                map.loudness_gain_db = 0.0;
            }
        }
        map
    }
}

/// dBFS de una amplitud lineal 0..1 (silencio incluido).
fn db(amplitude: f32) -> f32 {
    if amplitude <= 1e-7 {
        -90.0
    } else {
        20.0 * amplitude.log10()
    }
}

/// Convierte s16le a f32 arrastrando el byte impar entre lecturas.
#[derive(Default)]
struct PcmDecoder {
    carry: Option<u8>,
    samples: Vec<f32>,
}

impl PcmDecoder {
    fn push(&mut self, bytes: &[u8]) -> &[f32] {
        self.samples.clear();
        let mut bytes = bytes;
        if let Some(low) = self.carry.take() {
            match bytes.split_first() {
                Some((&high, rest)) => {
                    self.samples.push(scale(i16::from_le_bytes([low, high])));
                    bytes = rest;
                }
                None => {
                    self.carry = Some(low);
                    return &self.samples;
                }
            }
        }
        for pair in bytes.chunks(2) {
            match pair {
                [low, high] => self.samples.push(scale(i16::from_le_bytes([*low, *high]))),
                // Byte suelto: se arrastra al siguiente bloque.
                [last] => self.carry = Some(*last),
                _ => {}
            }
        }
        &self.samples
    }
}

fn scale(sample: i16) -> f32 {
    sample as f32 / 32_768.0
}

fn drain(mut stderr: impl Read) -> String {
    let mut out = Vec::new();
    let mut buffer = [0u8; 4096];
    while let Ok(read) = stderr.read(&mut buffer) {
        if read == 0 {
            break;
        }
        if out.len() < 8 * 1024 {
            out.extend_from_slice(&buffer[..read]);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------
// Detección de secciones
// ---------------------------------------------------------------------------

/// Etiqueta cada bucket comparando su energía con la media de la canción y
/// funde los tramos cortos hasta dejar secciones de al menos ~2 s.
fn detect_sections(buckets: &[SongBucket], duration_ms: u64) -> Vec<SongSection> {
    if buckets.is_empty() {
        return Vec::new();
    }
    let energies: Vec<f32> = buckets.iter().map(|b| b.energy.clamp(0.0, 1.0)).collect();
    let average = mean(&energies).max(0.01); // una canción en silencio no divide por cero
    let smooth = smooth(&energies, SMOOTH_BUCKETS);

    let mut runs: Vec<(SongSectionKind, usize)> = Vec::new();
    for i in 0..smooth.len() {
        let kind = classify(&smooth, i, average);
        match runs.last_mut() {
            Some((last, len)) if *last == kind => *len += 1,
            _ => runs.push((kind, 1)),
        }
    }

    let mut runs = merge_runs(runs);
    // Solo tiene sentido llamar intro/outro a los extremos si hay algo en medio.
    if runs.len() > 1 {
        runs[0].0 = SongSectionKind::Intro;
        let last = runs.len() - 1;
        runs[last].0 = SongSectionKind::Outro;
    }

    let mut sections = Vec::with_capacity(runs.len());
    let mut cursor = 0usize;
    for (kind, len) in runs {
        let start = cursor;
        let end = (cursor + len).min(buckets.len());
        if end <= start {
            break;
        }
        cursor = end;
        let start_ms = buckets[start].at_ms;
        let end_ms = buckets
            .get(end)
            .map(|b| b.at_ms)
            .unwrap_or(duration_ms)
            .max(start_ms);
        sections.push(SongSection {
            start_ms,
            end_ms,
            kind,
            energy: mean(&energies[start..end]),
        });
    }
    sections
}

fn classify(smooth: &[f32], i: usize, average: f32) -> SongSectionKind {
    let relative = smooth[i] / average;
    let back = smooth[i.saturating_sub(SLOPE_BUCKETS)];
    let slope = (smooth[i] - back) / average;
    let sustained = mean(&smooth[i.saturating_sub(SUSTAIN_BUCKETS)..=i]) / average;
    let rising = slope > RISE_THRESHOLD;
    // El drop es corto: alta energía justo después de una subida.
    let rose_recently = (i.saturating_sub(DROP_WINDOW)..i).any(|j| {
        let back = smooth[j.saturating_sub(SLOPE_BUCKETS)];
        (smooth[j] - back) / average > RISE_THRESHOLD
    });

    if relative < QUIET_LEVEL {
        SongSectionKind::Quiet
    } else if rising && relative < DROP_LEVEL {
        SongSectionKind::Build
    } else if relative >= DROP_LEVEL && rose_recently {
        SongSectionKind::Drop
    } else if sustained >= CHORUS_LEVEL {
        SongSectionKind::Chorus
    } else if relative >= VERSE_LEVEL {
        SongSectionKind::Verse
    } else {
        SongSectionKind::Bridge
    }
}

/// Funde tramos cortos con el vecino anterior y une vecinos del mismo tipo.
fn merge_runs(runs: Vec<(SongSectionKind, usize)>) -> Vec<(SongSectionKind, usize)> {
    let mut out: Vec<(SongSectionKind, usize)> = Vec::with_capacity(runs.len());
    for (kind, len) in runs {
        match out.last_mut() {
            Some((prev, prev_len)) if *prev == kind || len < MIN_SECTION_BUCKETS => {
                *prev_len += len
            }
            _ => out.push((kind, len)),
        }
    }
    // El primero no tiene anterior: si es corto se lo come el siguiente.
    while out.len() > 1 && out[0].1 < MIN_SECTION_BUCKETS {
        let (_, len) = out.remove(0);
        out[0].1 += len;
    }
    out
}

/// Media móvil centrada, recortada en los extremos.
fn smooth(values: &[f32], window: usize) -> Vec<f32> {
    let half = window / 2;
    (0..values.len())
        .map(|i| {
            let lo = i.saturating_sub(half);
            let hi = (i + half + 1).min(values.len());
            mean(&values[lo..hi])
        })
        .collect()
}

fn mean(values: &[f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f32>() / values.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(at_ms: u64, energy: f32) -> SongBucket {
        SongBucket {
            at_ms,
            energy,
            bass: energy * 0.5,
            mid: energy * 0.3,
            treble: energy * 0.2,
            vocal: energy * 0.4,
            beat: false,
        }
    }

    fn map_of(energies: &[f32]) -> SongMap {
        let buckets: Vec<SongBucket> = energies
            .iter()
            .enumerate()
            .map(|(i, energy)| bucket(i as u64 * BUCKET_MS, *energy))
            .collect();
        let duration = buckets.len() as u64 * BUCKET_MS;
        SongMap::from_buckets(duration, buckets)
    }

    fn kinds(map: &SongMap) -> Vec<SongSectionKind> {
        map.sections.iter().map(|s| s.kind).collect()
    }

    #[test]
    fn bucket_timestamps_do_not_accumulate_truncation() {
        // El bucket real dura 5632/22050 s ≈ 255.46 ms. Etiquetar con
        // `i * BUCKET_MS` (255) adelantaba ~430 ms al final de una canción.
        let index = 900usize;
        let drift = bucket_at_ms(index) - index as u64 * BUCKET_MS;
        assert!(drift >= 350, "drift={drift}");
        assert_eq!(
            bucket_at_ms(index),
            index as u64 * SAMPLES_PER_BUCKET as u64 * 1000 / RATE as u64
        );
    }

    #[test]
    fn empty_map_is_inert() {
        let map = SongMap::default();
        assert!(map.is_empty());
        assert!(map.at(0).is_none());
        assert_eq!(map.energy_at(1_000), 0.0);
        assert_eq!(map.intensity_at(1_000), 0.0);
        assert!(map.section_at(0).is_none());
        assert!(map.sections.is_empty());
    }

    #[test]
    fn at_returns_the_covering_bucket_and_clamps() {
        let map = map_of(&[0.1, 0.2, 0.3, 0.4]);
        assert_eq!(map.at(0).unwrap().energy, 0.1);
        assert_eq!(map.at(BUCKET_MS - 1).unwrap().energy, 0.1);
        assert_eq!(map.at(BUCKET_MS).unwrap().energy, 0.2);
        assert_eq!(map.at(BUCKET_MS * 3).unwrap().energy, 0.4);
        // Más allá del último bucket se queda en el último.
        assert_eq!(map.at(60_000).unwrap().energy, 0.4);
        assert_eq!(map.energy_at(BUCKET_MS * 2), 0.3);
    }

    #[test]
    fn intensity_is_smoothed_and_clamped() {
        // Un pico aislado se reparte entre vecinos y no llega a 1.
        let map = map_of(&[0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
        let peak = map.intensity_at(BUCKET_MS * 2);
        assert!(peak > 0.0 && peak < 0.5, "peak {peak}");

        // Energías fuera de rango se recortan.
        assert_eq!(map_of(&[2.0, 2.0, 2.0, 2.0]).intensity_at(0), 1.0);
        assert_eq!(map_of(&[-1.0, -1.0]).intensity_at(0), 0.0);
    }

    #[test]
    fn sections_cover_the_whole_song() {
        let energies: Vec<f32> = [0.10f32; 20]
            .into_iter()
            .chain(std::iter::repeat_n(0.50, 25))
            .chain((0..15).map(|i| 0.50 + i as f32 * 0.04))
            .chain(std::iter::repeat_n(1.00, 10))
            .chain(std::iter::repeat_n(0.90, 30))
            .chain(std::iter::repeat_n(0.12, 20))
            .collect();
        let map = map_of(&energies);

        assert_eq!(map.sections.first().unwrap().start_ms, 0);
        assert_eq!(map.sections.last().unwrap().end_ms, map.duration_ms);
        for pair in map.sections.windows(2) {
            assert_eq!(pair[0].end_ms, pair[1].start_ms);
        }
        assert_eq!(map.sections[0].kind, SongSectionKind::Intro);
        assert_eq!(map.sections.last().unwrap().kind, SongSectionKind::Outro);
        assert!(map.sections[0].energy < 0.3, "intro floja");
        for section in &map.sections {
            assert!((0.0..=1.0).contains(&section.energy));
            assert!(section.end_ms > section.start_ms);
        }

        let kinds = kinds(&map);
        assert!(kinds.contains(&SongSectionKind::Chorus), "{kinds:?}");
        assert!(kinds.contains(&SongSectionKind::Build), "{kinds:?}");
        assert!(kinds.len() >= 4, "{kinds:?}");
    }

    #[test]
    fn rising_energy_then_plateau_marks_a_drop() {
        let energies: Vec<f32> = std::iter::repeat_n(0.10, 20)
            .chain((0..30).map(|i| 0.20 + i as f32 * 0.03))
            .chain(std::iter::repeat_n(1.00, 12))
            .chain(std::iter::repeat_n(0.10, 16))
            .collect();
        let map = map_of(&energies);
        let kinds = kinds(&map);
        assert!(kinds.contains(&SongSectionKind::Build), "{kinds:?}");
        assert!(kinds.contains(&SongSectionKind::Drop), "{kinds:?}");
        assert_eq!(kinds.first(), Some(&SongSectionKind::Intro));
        assert_eq!(kinds.last(), Some(&SongSectionKind::Outro));
    }

    #[test]
    fn section_at_covers_the_timeline() {
        let map = map_of(&[0.1f32; 60]);
        let mid = map.duration_ms / 2;
        let section = map.section_at(mid).unwrap();
        assert!(section.start_ms <= mid && mid < section.end_ms);
        assert!(map.section_at(map.duration_ms + BUCKET_MS).is_none());
    }

    #[test]
    fn analyze_samples_builds_buckets_without_ffmpeg() {
        let tone: Vec<f32> = (0..RATE as usize * 2)
            .map(|i| (std::f32::consts::TAU * 110.0 * i as f32 / RATE as f32).sin() * 0.5)
            .chain(std::iter::repeat_n(0.0, RATE as usize))
            .collect();
        let map = analyze_samples(&tone);

        assert!(!map.is_empty());
        assert!(
            (map.duration_ms as i64 - 3_000).abs() <= 5,
            "{}",
            map.duration_ms
        );
        // ~4 buckets por segundo (±2 por el arranque del analizador).
        assert!(
            (map.buckets.len() as i64 - 12).abs() <= 2,
            "{}",
            map.buckets.len()
        );
        assert!(map.buckets.iter().all(|b| (0.0..=1.0).contains(&b.energy)));
        assert!(map.buckets.windows(2).all(|w| w[0].at_ms < w[1].at_ms));
        assert!(!map.sections.is_empty());
    }

    #[test]
    fn quiet_tracks_get_a_positive_leveling_gain() {
        let quiet: Vec<f32> = (0..RATE as usize)
            .map(|i| (std::f32::consts::TAU * 220.0 * i as f32 / RATE as f32).sin() * 0.05)
            .collect();
        let map = analyze_samples(&quiet);
        assert!(
            map.loudness_gain_db > 3.0,
            "gain {} (rms {})",
            map.loudness_gain_db,
            map.rms_db
        );
        assert!(map.loudness_gain_db <= 18.0);
    }

    #[test]
    fn silence_is_not_amplified() {
        let map = analyze_samples(&vec![0.0f32; RATE as usize]);
        assert_eq!(map.loudness_gain_db, 0.0);
    }

    /// Impulsos de banda ancha cada `every_ms`, empezando un golpe después del
    /// silencio inicial: la señal más honesta para comprobar el detector sin
    /// depender de cómo suene una canción.
    fn impulses(every_ms: f64, total_ms: f64) -> Vec<f32> {
        let mut samples = vec![0.0f32; (RATE as f64 * total_ms / 1000.0) as usize];
        let step = ((RATE as f64 * every_ms / 1000.0) as usize).max(1);
        // El primero no cae en la muestra 0: un golpe en la primera muestra no
        // tiene frame anterior y el detector no puede verlo subir.
        let mut at = step;
        while at < samples.len() {
            samples[at] = 0.9;
            at += step;
        }
        samples
    }

    #[test]
    fn impulses_every_500ms_are_detected_as_kicks() {
        let map = analyze_samples(&impulses(500.0, 4_200.0));
        assert!(
            map.onsets.len() >= 8,
            "el detector se ha dejado golpes: {}",
            map.onsets.len()
        );
        for step in 1..=8u32 {
            let expected = f64::from(step) * 500.0;
            let onset = map
                .onsets
                .iter()
                .min_by(|a, b| {
                    let left = (f64::from(a.time_ms) - expected).abs();
                    let right = (f64::from(b.time_ms) - expected).abs();
                    left.total_cmp(&right)
                })
                .expect("hay onsets");
            let distance = f64::from(onset.time_ms) - expected;
            assert!(
                distance.abs() <= 25.0,
                "golpe en {expected:.0} ms detectado en {} ({distance:+.0} ms)",
                onset.time_ms
            );
            // Un impulso es banda ancha y sube igual en todas las familias: el
            // desempate por familia tiene que dar bombo. Un acento es un bombo
            // promocionado por el drop, no otro instrumento.
            assert!(
                matches!(onset.kind, OnsetKind::Kick | OnsetKind::Accent),
                "golpe en {expected:.0} ms clasificado como {}",
                onset.kind.label()
            );
        }
        // Y como mucho un golpe puede ser el acento del drop.
        let kicks = map
            .onsets
            .iter()
            .filter(|onset| onset.kind == OnsetKind::Kick)
            .count();
        assert!(kicks >= 7, "solo {kicks} bombos de 8 golpes");
        // La fuerza normalizada se queda dentro de 0..1.
        assert!(map.onsets.iter().all(|o| (0.0..=1.0).contains(&o.strength)));
        assert!(map.onsets.windows(2).all(|w| w[0].time_ms <= w[1].time_ms));
    }

    #[test]
    fn silence_has_no_onsets() {
        let silence = vec![0.0f32; RATE as usize];
        let map = analyze_samples(&silence);
        assert!(
            map.onsets.is_empty(),
            "{} onsets en silencio",
            map.onsets.len()
        );
    }

    /// Dos notas mantenidas, la segunda una octava arriba: el cambio de altura
    /// tiene que leerse como golpe melódico aunque no haya percusión alguna.
    #[test]
    fn a_pitch_step_in_the_voice_range_is_a_melody_onset() {
        let mut samples = vec![0.0f32; RATE as usize / 2];
        for frequency in [400.0f32, 800.0] {
            let count = RATE as usize * 2 / 5; // 400 ms
            samples.extend(
                (0..count).map(|i| {
                    (std::f32::consts::TAU * frequency * i as f32 / RATE as f32).sin() * 0.5
                }),
            );
        }
        let map = analyze_samples(&samples);
        let melody = map
            .onsets
            .iter()
            .find(|onset| onset.kind == OnsetKind::Melody)
            .unwrap_or_else(|| {
                panic!(
                    "el salto de 400 a 800 Hz no ha dado melodía: {:?}",
                    map.onsets.iter().map(|o| o.kind).collect::<Vec<_>>()
                )
            });
        // El cambio ocurre a los 500 ms de silencio + 400 ms de nota: la
        // ventana de la FFT lo reparte, así que se admite margen.
        assert!(
            (700..=1_150).contains(&melody.time_ms),
            "melodía en {} ms",
            melody.time_ms
        );
        // La nota está en la banda de voz, no en el agudo.
        assert!(
            melody.vocal > melody.treble,
            "voz {} contra agudo {}",
            melody.vocal,
            melody.treble
        );
        assert!(melody.bass <= melody.vocal, "graves por encima de la nota");
    }

    /// Una nota cantada que se mantiene tiene que dejar un `sustain_ms` de
    /// verdad. Antes se medía con el flujo del transitorio, que se apaga en un
    /// frame: todo hold salía con 0 ms y el chart no tenía ni uno.
    /// Frase cantada: notas de 350 ms que suben y una última que aguanta 900 ms.
    /// Un solo salto de altura puede caer entero dentro de una ventana de la FFT
    /// y perderse; cuatro saltos no.
    fn sung_phrase(lead_ms: usize) -> Vec<f32> {
        let mut samples = vec![0.0f32; RATE as usize * lead_ms / 1_000];
        for (frequency, ms) in [
            (300.0f32, 350usize),
            (450.0, 350),
            (600.0, 350),
            (900.0, 900),
        ] {
            let count = RATE as usize * ms / 1_000;
            samples.extend(
                (0..count).map(|i| {
                    (std::f32::consts::TAU * frequency * i as f32 / RATE as f32).sin() * 0.5
                }),
            );
        }
        samples
    }

    #[test]
    fn a_held_note_keeps_a_real_sustain() {
        let map = analyze_samples(&sung_phrase(1_400));
        let melody = map
            .onsets
            .iter()
            .find(|onset| onset.kind == OnsetKind::Melody)
            .unwrap_or_else(|| {
                panic!(
                    "la frase cantada no ha dado melodía: {:?}",
                    map.onsets
                        .iter()
                        .map(|onset| (onset.time_ms, onset.kind))
                        .collect::<Vec<_>>()
                )
            });
        assert!(
            melody.sustain_ms >= 250,
            "sostén de {} ms en una nota de 900 ms",
            melody.sustain_ms
        );

        // El bajo también se mide por su banda: una nota grave de un segundo
        // sigue sonando mucho después del ataque.
        let mut bass = vec![0.0f32; RATE as usize / 2];
        bass.extend(
            (0..RATE as usize)
                .map(|i| (std::f32::consts::TAU * 70.0 * i as f32 / RATE as f32).sin() * 0.5),
        );
        bass.extend(std::iter::repeat_n(0.0, RATE as usize / 4));
        let map = analyze_samples(&bass);
        let held = map
            .onsets
            .iter()
            .map(|onset| onset.sustain_ms)
            .max()
            .unwrap_or_default();
        assert!(held >= 250, "el bajo largo sale con {held} ms de sostén");
    }

    #[test]
    fn cached_maps_round_trip_and_broken_files_fall_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let map = analyze_samples(&impulses(500.0, 2_000.0));
        assert!(!map.onsets.is_empty());
        assert!(!map.buckets.is_empty());
        store_cached(dir.path(), "mapa.map", &map).expect("se escribe");

        let loaded = load_cached(dir.path(), "mapa.map").expect("se lee");
        assert_eq!(loaded.duration_ms, map.duration_ms);
        assert_eq!(loaded.buckets.len(), map.buckets.len());
        assert_eq!(loaded.onsets.len(), map.onsets.len());
        assert!((loaded.loudness_gain_db - map.loudness_gain_db).abs() < f32::EPSILON);
        for (new, old) in loaded.buckets.iter().zip(map.buckets.iter()) {
            assert_eq!(new.at_ms, old.at_ms);
            assert_eq!(new.beat, old.beat);
            assert!((new.energy - old.energy).abs() < f32::EPSILON);
        }
        for (new, old) in loaded.onsets.iter().zip(map.onsets.iter()) {
            assert_eq!(new.time_ms, old.time_ms);
            assert_eq!(new.kind, old.kind);
            assert_eq!(new.sustain_ms, old.sustain_ms);
            assert!((new.strength - old.strength).abs() < f32::EPSILON);
            // Las tres bandas viajan en el binario: sin ellas el chart no puede
            // comparar voz contra bajo sin volver a analizar la canción.
            assert!((new.bass - old.bass).abs() < f32::EPSILON);
            assert!((new.vocal - old.vocal).abs() < f32::EPSILON);
            assert!((new.treble - old.treble).abs() < f32::EPSILON);
        }

        // Un fichero cortado a la mitad no puede pasar por bueno.
        let path = dir.path().join("mapa.map");
        let bytes = std::fs::read(&path).expect("se relee");
        std::fs::write(&path, &bytes[..bytes.len() / 2]).expect("se trunca");
        assert!(load_cached(dir.path(), "mapa.map").is_none());
        // Y una clave que no existe tampoco.
        assert!(load_cached(dir.path(), "fantasma.map").is_none());
        // Basura con la firma correcta: el lector se sale del buffer y se rinde.
        std::fs::write(&path, CACHE_MAGIC).expect("se escribe basura");
        assert!(load_cached(dir.path(), "mapa.map").is_none());
    }
}
