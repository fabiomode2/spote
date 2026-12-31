//! Generador de charts por compases.
//!
//! La regla que hace que el juego se sienta justo: **las notas no se mueven**.
//! El compositor avanza compás a compás sobre una rejilla congelada al abrir la
//! partida y escribe notas en tiempo absoluto de canción; nunca recalcula lo ya
//! emitido. Un `SongMap` que llega tarde puede cambiar la densidad, las ráfagas
//! y el oro de los compases **futuros**, pero no la rejilla.
//!
//! Todo es determinista: la semilla de cada compás sale de
//! `(semilla, dificultad, índice de compás)`, así que un seek a la mitad de la
//! canción suena exactamente igual que haber llegado tocando.

use spote_core::audio_map::{OnsetKind, SongMap, SongOnset, SongSectionKind};
use spote_core::lyrics::{LyricLine, LyricsDoc, Word};

use super::beat::BeatGrid;
use super::motif::{Motif, MotifMemory, SplitMix64};
use super::note::{normalize_lanes, Difficulty, Note, NoteKind, LANES};

/// Tras un seek no se genera nada en este margen: el jugador necesita ver la
/// pista antes de que le caigan notas encima.
const GRACE_MS: f64 = 1200.0;
/// Hueco mayor que esto entre el puntero y el presente: se salta sin componer.
const SKIP_MS: f64 = 8000.0;
/// Compases que se componen como mucho en una llamada.
const MAX_BARS_PER_CALL: usize = 16;
/// Dos notas del mismo carril más juntas que esto son injugables: caen dentro
/// de la ventana `Good` la una de la otra y la primera se pierde sola.
const MIN_GAP_MS: f64 = 130.0;
/// Techo de notas por compás (un trino de dieciseisavos más adorno).
const MAX_NOTES_PER_BAR: usize = 24;
/// Compases de la "canción imaginaria" que se usa cuando no hay `SongMap`.
const IMAGINARY_BARS: i64 = 32;

/// Con qué se abre el juego.
#[derive(Debug, Clone, Copy)]
pub struct ChartParams {
    pub difficulty: Difficulty,
    pub lanes: u8,
    pub bpm_hint: f32,
}

impl Default for ChartParams {
    fn default() -> Self {
        Self {
            difficulty: Difficulty::Normal,
            lanes: 4,
            bpm_hint: 0.0,
        }
    }
}

impl ChartParams {
    /// Carriles que se van a usar de verdad (2, 4 o 6).
    fn lane_count(&self) -> u8 {
        normalize_lanes(self.lanes)
    }
}

/// Papel del tramo que se está componiendo. Se deduce del `SongMap`; cuando no
/// hay mapa se inventa a partir de la energía.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Intro,
    Verse,
    Build,
    Drop,
    Chorus,
    Bridge,
    Quiet,
    Outro,
}

impl Section {
    fn from_kind(kind: SongSectionKind) -> Self {
        match kind {
            SongSectionKind::Intro => Self::Intro,
            SongSectionKind::Verse => Self::Verse,
            SongSectionKind::Build => Self::Build,
            SongSectionKind::Drop => Self::Drop,
            SongSectionKind::Chorus => Self::Chorus,
            SongSectionKind::Bridge => Self::Bridge,
            SongSectionKind::Quiet => Self::Quiet,
            SongSectionKind::Outro => Self::Outro,
        }
    }

    fn from_energy(energy: f32) -> Self {
        if energy < 0.28 {
            Self::Quiet
        } else if energy < 0.45 {
            Self::Verse
        } else if energy < 0.62 {
            Self::Chorus
        } else if energy < 0.80 {
            Self::Build
        } else {
            Self::Drop
        }
    }

    /// Cuánta fiesta pide el tramo, 0..1. Decide el oro y los adornos.
    fn lift(self) -> f32 {
        match self {
            Self::Intro | Self::Quiet => 0.12,
            Self::Outro => 0.30,
            Self::Verse => 0.45,
            Self::Bridge => 0.55,
            Self::Build => 0.68,
            Self::Chorus => 0.82,
            Self::Drop => 1.0,
        }
    }
}

/// La curva del momento: lo que el compositor mira para decidir qué escribir.
#[derive(Debug, Clone, Copy)]
struct Voice {
    energy: f32,
    bass: f32,
    mid: f32,
    treble: f32,
    vocal: f32,
    section: Section,
}

impl Voice {
    /// Sin mapa no hay canción que mirar, pero sí una forma: 32 compases que
    /// pasan por intro, verso, subida, drop y salida. Así el chart respira
    /// también en modo demo.
    fn imaginary(bar: i64) -> Self {
        let cycle = bar.rem_euclid(IMAGINARY_BARS);
        let script = match cycle {
            0..=3 => 0.16,
            4..=15 => 0.42,
            16..=23 => 0.60,
            24..=27 => 0.90,
            _ => 0.55,
        };
        let b = bar as f32;
        let wobble = (b * 0.37).sin() * 0.05 + (b * 0.11).sin() * 0.03;
        let energy = (script + wobble).clamp(0.0, 1.0);
        let vocal = if (4..=23).contains(&cycle) {
            (energy * 0.9).clamp(0.0, 1.0)
        } else {
            0.10
        };
        Self {
            energy,
            bass: (energy * 1.15).clamp(0.0, 1.0),
            mid: (energy * 0.8 + 0.10).clamp(0.0, 1.0),
            treble: (energy * 0.6).clamp(0.0, 1.0),
            vocal,
            section: Section::from_energy(energy),
        }
    }
}

/// Qué fracción del motivo se toca en este tramo. Un intro enseña los carriles,
/// un drop los exige todos.
fn density_for(voice: Voice, difficulty: Difficulty) -> f32 {
    let base = match voice.section {
        Section::Intro | Section::Quiet => 0.55,
        Section::Outro => 0.70,
        Section::Verse => 0.88,
        Section::Bridge => 0.92,
        Section::Build | Section::Chorus | Section::Drop => 1.0,
    };
    let shaped = base * (0.55 + 0.45 * voice.energy.clamp(0.0, 1.0));
    // Chill toca menos de lo que el motivo propone; normal, todo; hyper añade
    // adornos en `flourish` en vez de tocar más del mismo motivo.
    let per_difficulty = if difficulty == Difficulty::Chill {
        0.85
    } else {
        1.0
    };
    (shaped * per_difficulty).clamp(0.0, 1.0)
}

/// Generador por ventanas. Determinista: mismas `(seed, params, grid, ms)` dan
/// exactamente las mismas notas.
#[derive(Debug)]
pub struct PhraseComposer {
    seed: u64,
    params: ChartParams,
    grid: BeatGrid,
    motif: MotifMemory,
    rng: SplitMix64,
    /// Siguiente compás que se compone (índice absoluto sobre la rejilla).
    next_bar: i64,
    next_id: u32,
    group: u16,
    /// Instante de la última nota emitida (0 si aún no hay ninguna).
    last_note_ms: f64,
    /// Final de la última nota de cada carril, **a través de los compases**:
    /// el hueco mínimo no se reinicia al cambiar de compás.
    last_end_ms: [f64; LANES],
    /// Suelo de generación: `start_ms + 1.2 s` tras un seek.
    floor_ms: f64,
}

impl PhraseComposer {
    pub fn new(seed: u64, params: ChartParams) -> Self {
        let mut composer = Self {
            seed,
            params,
            grid: BeatGrid::fixed(params.bpm_hint),
            motif: MotifMemory::new(),
            rng: SplitMix64::new(seed),
            next_bar: 0,
            next_id: 1,
            group: 0,
            last_note_ms: 0.0,
            last_end_ms: [f64::NEG_INFINITY; LANES],
            floor_ms: 0.0,
        };
        composer.reseed();
        // Aunque nadie llame a `reset`, la partida arranca con el margen puesto.
        composer.reset(0.0);
        composer
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn params(&self) -> ChartParams {
        self.params
    }

    /// Cambia densidad y dificultad **sin** mover la rejilla: las notas ya
    /// dibujadas siguen donde estaban.
    pub fn set_params(&mut self, params: ChartParams) {
        self.params = params;
        self.reseed();
        let bar = self.grid.bar_ms().max(1.0);
        let anchor = self.last_note_ms.max(self.floor_ms);
        let index = ((anchor - self.grid.anchor_ms) / bar).ceil();
        if index.is_finite() && index > self.next_bar as f64 {
            self.next_bar = index as i64;
        }
    }

    pub fn grid(&self) -> BeatGrid {
        self.grid
    }

    /// Congela la rejilla. Se llama una vez, al abrir la partida, cuando ya se
    /// sabe el tempo; después nadie la toca.
    pub fn set_grid(&mut self, grid: BeatGrid) {
        if !grid.bpm.is_finite() || grid.beat_ms() <= 1.0 {
            return;
        }
        self.grid = grid;
        // Rejilla nueva, línea temporal nueva: el hueco que quedó en el carril
        // pertenece a un chart que ya no se va a escribir.
        self.last_end_ms = [f64::NEG_INFINITY; LANES];
        let bar = self.grid.bar_ms().max(1.0);
        let anchor = self.last_note_ms.max(self.floor_ms);
        let index = ((anchor - self.grid.anchor_ms) / bar).ceil();
        if index.is_finite() {
            self.next_bar = (index as i64).max(0);
        }
    }

    /// Seek: 1.2 s de gracia y memoria de frases nueva.
    pub fn reset(&mut self, start_ms: f64) {
        let start = if start_ms.is_finite() {
            start_ms.max(0.0)
        } else {
            0.0
        };
        self.floor_ms = start + GRACE_MS;
        self.last_note_ms = 0.0;
        let bar = self.grid.bar_ms().max(1.0);
        let index = ((self.floor_ms - self.grid.anchor_ms) / bar).ceil();
        self.next_bar = if index.is_finite() {
            (index as i64).max(0)
        } else {
            0
        };
        self.reseed();
    }

    /// Instante de la última nota generada (0 si todavía no hay ninguna).
    pub fn horizon_ms(&self) -> f64 {
        self.last_note_ms
    }

    /// Compone todos los compases que empiezan antes de `up_to_ms` y devuelve
    /// las notas nuevas, ordenadas por tiempo.
    pub fn advance(&mut self, up_to_ms: f64, map: Option<&SongMap>) -> Vec<Note> {
        let mut out = Vec::new();
        if !self.grid.bpm.is_finite() || self.grid.beat_ms() <= 1.0 {
            self.grid = BeatGrid::default();
        }
        let limit = if up_to_ms.is_finite() {
            up_to_ms.max(0.0)
        } else {
            0.0
        };
        let bar_ms = self.grid.bar_ms().max(1.0);
        let mut guard = 0;
        loop {
            let start = self.grid.snap(4.0 * self.next_bar as f64);
            if !start.is_finite() || start >= limit || guard >= MAX_BARS_PER_CALL {
                break;
            }
            guard += 1;
            // Solo se salta cuando ya había música y el puntero se ha quedado
            // muy atrás: rellenar la primera ventana no es un salto, y un seek
            // sin avisar sí.
            if self.last_note_ms > 0.0 && start + bar_ms < limit - SKIP_MS {
                // El reloj se fue y nadie avisó: no se inventa música a
                // destiempo, se salta al presente.
                let target = ((limit - SKIP_MS - self.grid.anchor_ms) / bar_ms).ceil();
                let next = if target.is_finite() {
                    target.max(self.next_bar as f64 + 1.0)
                } else {
                    self.next_bar as f64 + 1.0
                };
                self.next_bar = next as i64;
                continue;
            }
            let voice = self.voice_at(start + bar_ms * 0.5, map);
            self.compose(start, bar_ms, voice, &mut out);
            self.next_bar += 1;
        }
        if out.len() > 1 {
            // Estable: con el mismo par (at_ms, lane) el orden no cambia nunca.
            out.sort_by(|a, b| a.at_ms.total_cmp(&b.at_ms).then(a.lane.cmp(&b.lane)));
        }
        out
    }

    /// Re-siembra la memoria de frases. La semilla del compás se deriva aparte,
    /// así que dos partidas iguales suenan igual aunque se hayan abierto por
    /// caminos distintos.
    fn reseed(&mut self) {
        self.motif.reset();
        // La memoria de huecos es del chart que se acaba de dejar atrás: si el
        // puntero vuelve atrás, unas notas viejas no pueden bloquear las nuevas.
        self.last_end_ms = [f64::NEG_INFINITY; LANES];
        let mut salt: u64 = match self.params.difficulty {
            Difficulty::Chill => 0x00A1,
            Difficulty::Normal => 0x00B2,
            Difficulty::Hyper => 0x00C3,
        };
        salt ^= u64::from(self.params.lane_count()) << 24;
        self.rng = SplitMix64::new(self.seed ^ salt);
    }

    /// Mira el mapa en mitad del compás que se va a componer: eso es el oráculo
    /// por adelantado. Sin mapa, se inventa la curva.
    fn voice_at(&self, ms: f64, map: Option<&SongMap>) -> Voice {
        if let Some(map) = map {
            if !map.is_empty() {
                let t = ms.max(0.0) as u64;
                let bucket = map.at(t).copied().unwrap_or_default();
                // La energía del bucket es instantánea; `intensity_at` la suaviza
                // ±0.5 s. Mezclar las dos evita que un compás salga de golpe el
                // doble de denso que el anterior.
                let energy = (bucket.energy * 0.55 + map.intensity_at(t) * 0.45).clamp(0.0, 1.0);
                let section = match map.section_at(t) {
                    Some(section) => Section::from_kind(section.kind),
                    None => Section::from_energy(energy),
                };
                return Voice {
                    energy,
                    bass: bucket.bass.clamp(0.0, 1.0),
                    mid: bucket.mid.clamp(0.0, 1.0),
                    treble: bucket.treble.clamp(0.0, 1.0),
                    vocal: bucket.vocal.clamp(0.0, 1.0),
                    section,
                };
            }
        }
        Voice::imaginary(self.next_bar)
    }

    /// Escribe un compás entero.
    fn compose(&mut self, start_ms: f64, bar_ms: f64, voice: Voice, out: &mut Vec<Note>) {
        let bar = self.next_bar;
        let difficulty = self.params.difficulty;
        // Semilla del compás: solo depende de (semilla, dificultad, compás). Es
        // lo que hace que un seek al compás 40 suene igual que llegar tocando.
        let bar_seed = self.seed
            ^ (bar as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (difficulty as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93)
            ^ u64::from(self.params.lane_count());
        let density = density_for(voice, difficulty);
        let mut writer = BarWriter {
            notes: Vec::with_capacity(MAX_NOTES_PER_BAR),
            next_id: self.next_id,
            group: self.group,
            start_ms,
            beat_ms: self.grid.beat_ms(),
            bar_ms,
            lanes: self.params.lane_count(),
            difficulty,
            density,
            rng: SplitMix64::new(bar_seed),
            last_lane: 0,
            lane_end: self.last_end_ms,
        };
        let motif = self.motif.next(&mut self.rng, voice.energy, difficulty);
        writer.write(motif, &voice);
        writer.decorate(&voice, bar);
        writer.flourish(&voice);

        for note in writer.notes {
            self.last_note_ms = self.last_note_ms.max(note.at_ms);
            let lane = usize::from(note.lane);
            if let Some(end) = self.last_end_ms.get_mut(lane) {
                *end = (*end).max(note.end_ms());
            }
            out.push(note);
        }
        self.next_id = writer.next_id;
        self.group = writer.group;
    }
}

// ---------------------------------------------------------------------------
// Chart de onsets reales
// ---------------------------------------------------------------------------

/// Golpes que puede generar un mismo onset (principal, pareja de acorde,
/// relleno de densidad). También es el hueco de ids por onset.
const MAX_NOTES_PER_ONSET: u32 = 4;
/// Sustento mínimo para que un golpe se toque como hold en Normal y Hyper.
const HOLD_MIN_SUSTAIN_MS: u16 = 220;
/// Un bajo sostenido pide más que una voz: una nota de bajo mantenida aguanta
/// ms y ms, y convertir cada bombo en un hold deja la pista sin notas.
const BASS_HOLD_MIN_SUSTAIN_MS: u16 = 320;
/// En Chill el hold se reserva a notas cantadas y bien largas.
const CHILL_HOLD_MIN_SUSTAIN_MS: u16 = 320;
/// Energía de voz que hace falta para creerse que el sustento es una nota.
const VOCAL_HOLD_ENERGY: f32 = 0.35;
/// Tope de la cola de un hold: más que esto ya no se lee como nota, se lee como
/// el carril ocupado.
const MAX_HOLD_MS: u16 = 1_400;
/// Hueco limpio entre la cola de un hold y la siguiente nota cantada.
const HOLD_TAIL_GAP_MS: u16 = 90;
/// Fuerza (0..1) a partir de la cual un golpe se dobla en acorde.
const CHORD_STRENGTH: f32 = 0.85;
/// Fuerza a partir de la cual la nota es dorada.
const GOLD_STRENGTH: f32 = 0.90;
/// Energía a partir de la cual un grupo manda dentro del golpe.
const STRONG_BAND: f32 = 0.45;
/// Margen que el grave le saca a la voz para mandar él.
const BASS_MARGIN: f32 = 1.15;
/// Energía de voz mínima para que la comparación voz-bajo signifique algo.
const VOCAL_FLOOR: f32 = 0.05;
/// Movimiento de altura que ya cuenta como otra nota (≈1,5 semitonos).
const MELODY_STEP: f32 = 0.025;
/// Salto que no se da con un paso: manda el registro absoluto.
const MELODY_LEAP: f32 = 0.14;
/// Notas seguidas que se admiten en el mismo carril antes de cambiar de mano.
const MAX_SAME_LANE: u8 = 2;

/// Ritmo que impone cada dificultad: notas por segundo (suelo y techo) y el
/// hueco mínimo entre dos notas del mismo carril.
fn onset_budget(difficulty: Difficulty) -> (f32, f32, f64) {
    match difficulty {
        Difficulty::Chill => (1.2, 2.2, 420.0),
        Difficulty::Normal => (2.5, 4.5, 200.0),
        Difficulty::Hyper => (4.5, 7.5, 115.0),
    }
}

/// ¿Este golpe merece una nota en esta dificultad?
///
/// La melodía se mide contra el percentil de la melodía, que siempre es más
/// flojo que el de la percusión: si se le pidiera la fuerza de un bombo no
/// sonaría ni una nota cantada y el chart volvería a ser un metrónomo.
fn worth_playing(kind: OnsetKind, strength: f32, difficulty: Difficulty) -> bool {
    let floor = match (kind, difficulty) {
        (OnsetKind::Melody, Difficulty::Chill) => 0.30,
        (OnsetKind::Melody, Difficulty::Normal) => 0.18,
        (OnsetKind::Melody, Difficulty::Hyper) => 0.10,
        (_, Difficulty::Chill) => 0.45,
        (_, Difficulty::Normal) => 0.30,
        (_, Difficulty::Hyper) => 0.15,
    };
    if strength < floor {
        return false;
    }
    match difficulty {
        // Chill se queda con lo que se oye sin pensar: bombos, melodía y acentos.
        Difficulty::Chill => matches!(
            kind,
            OnsetKind::Kick | OnsetKind::Melody | OnsetKind::Accent
        ),
        // Normal suma cajas: el golpe de una caja es el que se baila.
        Difficulty::Normal => matches!(
            kind,
            OnsetKind::Kick | OnsetKind::Snare | OnsetKind::Melody | OnsetKind::Accent
        ),
        // Hyper toca todo lo detectado, charles incluidos.
        Difficulty::Hyper => true,
    }
}

/// Carril espejo: el mismo sitio en la otra mano.
fn mirror(lane: u8, lanes: u8) -> u8 {
    lanes.saturating_sub(1).saturating_sub(lane)
}

/// Recorta un carril pedido al tablero real: la coreografía se pasa de borde a
/// propósito (un paso más allá del último carril) y se recorta aquí.
fn clamp_lane(lane: i16, lanes: u8) -> u8 {
    let last = i16::from(lanes.saturating_sub(1));
    u8::try_from(lane.clamp(0, last)).unwrap_or(0)
}

/// ¿La voz manda en este golpe? Es la sílaba cantada: no se cae por densidad y
/// puede sostener. La melodía instrumental no cuenta aquí.
fn is_voice_led(onset: &SongOnset) -> bool {
    onset.vocal >= VOCAL_HOLD_ENERGY && onset.vocal >= onset.bass
}

/// ¿Este golpe es una nota cantada?
///
/// La melodía y el acento lo son por definición, pero también cualquier golpe
/// con la voz por delante: una sílaba existe aunque el detector la llamara caja
/// porque el transitorio entró por la banda de la caja, y la letra la haya
/// subido después.
fn is_sung(onset: &SongOnset) -> bool {
    matches!(onset.kind, OnsetKind::Melody | OnsetKind::Accent) || is_voice_led(onset)
}

/// ¿Este golpe se mantiene, y cuánto?
///
/// Solo se sostiene lo que de verdad aguanta en el audio: la voz, un acento de
/// drop y un bajo que manda. El detector mide el sustento con el **nivel de la
/// banda** (no con el transitorio), así que una sílaba estirada o una nota de
/// bajo mantenida dan una cola real de 220-1400 ms.
///
/// `next_vocal_ms` recorta la cola para que acabe antes de la siguiente nota
/// cantada: un hold que se come la sílaba siguiente tapa la pista en vez de
/// lucirla.
fn hold_length(
    onset: &SongOnset,
    difficulty: Difficulty,
    next_vocal_ms: Option<f64>,
) -> Option<u16> {
    if onset.sustain_ms == 0 {
        return None;
    }
    let bass_led = onset.bass >= STRONG_BAND && onset.bass >= onset.vocal * BASS_MARGIN;
    let wanted = match difficulty {
        // En Chill un hold tiene que ser una nota cantada: aguantar un bombo
        // nunca ha sido más divertido que tocarlo.
        Difficulty::Chill => {
            is_sung(onset)
                && onset.vocal >= VOCAL_HOLD_ENERGY
                && onset.sustain_ms >= CHILL_HOLD_MIN_SUSTAIN_MS
        }
        _ => {
            if is_sung(onset) {
                onset.sustain_ms >= HOLD_MIN_SUSTAIN_MS
            } else {
                bass_led && onset.sustain_ms >= BASS_HOLD_MIN_SUSTAIN_MS
            }
        }
    };
    if !wanted {
        return None;
    }
    let mut length = onset.sustain_ms.min(MAX_HOLD_MS);
    if let Some(next) = next_vocal_ms {
        let room = (next - f64::from(onset.time_ms) - f64::from(HOLD_TAIL_GAP_MS)).max(0.0);
        let room = u16::try_from(room as u64).unwrap_or(u16::MAX);
        length = length.min(room);
    }
    // Una cola más corta que un toque no es un hold: es un toque con un borde.
    (length >= HOLD_MIN_SUSTAIN_MS).then_some(length)
}

// ---------------------------------------------------------------------------
// Letra sincronizada
// ---------------------------------------------------------------------------

/// Ventana en la que un golpe ya fechado **es** la misma sílaba cantada.
const LYRIC_MERGE_WINDOW_MS: u32 = 70;
/// Separación mínima entre dos sílabas para que sean dos notas distintas.
const LYRIC_SPACING_MS: u32 = 220;
/// Una sílaba que se estira al menos esto deja cola de hold.
const LYRIC_HOLD_MIN_MS: u64 = 350;
/// Voz que se le pone a la nota de una sílaba: ahí hay alguien cantando.
const LYRIC_VOCAL_ENERGY: f32 = 0.85;
/// Fuerza de una nota que existe porque la letra dice que se canta.
const LYRIC_STRENGTH: f32 = 0.62;
/// Paso de la altura de las notas sintéticas (proporción áurea): mueve el carril
/// como una melodía real sin plantar dos veces la nota en el mismo sitio.
const LYRIC_PITCH_STEP: f32 = 0.618_034;

/// Una sílaba cantada, deducida de la letra sincronizada.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LyricVocal {
    time_ms: u32,
    /// Cuánto se estira la sílaba; 0 si es corta.
    sustain_ms: u16,
    /// Altura de la nota sintética, 0..1.
    pitch: f32,
}

/// Saca de la letra los instantes en que **se canta**.
///
/// Con tiempos de palabra se usa cada sílaba fuerte; sin ellos, el principio de
/// cada verso. En los dos casos la sílaba que no tiene otra detrás se queda
/// sonando hasta el verso siguiente, y si eso pasa de 350 ms deja cola de hold:
/// la letra dice cuánto aguanta la nota sin volver a analizar el audio.
fn lyric_vocals(doc: &LyricsDoc) -> Vec<LyricVocal> {
    if !doc.synced || doc.instrumental || doc.lines.is_empty() {
        return Vec::new();
    }
    let mut vocals: Vec<LyricVocal> = Vec::with_capacity(doc.lines.len());
    let mut last_ms: Option<u32> = None;
    for (index, line) in doc.lines.iter().enumerate() {
        if line.text.trim().is_empty() {
            continue;
        }
        let next_line = doc.lines.get(index + 1).map(|next| next.start_ms);
        let line_end = lyric_line_end(line, next_line);
        let starts = sung_starts(line);
        for (slot, &start) in starts.iter().enumerate() {
            let next = starts.get(slot + 1).copied().unwrap_or(line_end);
            push_vocal(&mut vocals, &mut last_ms, start, next);
        }
    }
    vocals
}

/// Principios de las palabras que se cantan de verdad: ni adlibs entre
/// paréntesis ni huecos se cuentan como sílaba.
fn sung_starts(line: &LyricLine) -> Vec<u64> {
    let words: Vec<&Word> = line
        .words
        .iter()
        .filter(|word| !word.optional && !word.text.trim().is_empty())
        .collect();
    if words.is_empty() {
        return vec![line.start_ms];
    }
    words.iter().map(|word| word.start_ms).collect()
}

/// Final de un verso: el que trae el proveedor o, si no lo trae, el principio
/// del siguiente (la última sílaba aguanta hasta que entra el próximo).
fn lyric_line_end(line: &LyricLine, next_line: Option<u64>) -> u64 {
    if line.end_ms > line.start_ms {
        return line.end_ms;
    }
    next_line.unwrap_or(line.start_ms + LYRIC_HOLD_MIN_MS)
}

/// Añade una sílaba si no pisa a la anterior, con su cola estimada.
fn push_vocal(out: &mut Vec<LyricVocal>, last: &mut Option<u32>, start: u64, next: u64) {
    let time_ms = u32::try_from(start).unwrap_or(u32::MAX);
    if let Some(previous) = *last {
        if time_ms.saturating_sub(previous) < LYRIC_SPACING_MS {
            return;
        }
    }
    *last = Some(time_ms);
    let held = next.saturating_sub(start);
    let sustain_ms = if held >= LYRIC_HOLD_MIN_MS {
        u16::try_from(held.min(u64::from(MAX_HOLD_MS))).unwrap_or(MAX_HOLD_MS)
    } else {
        0
    };
    let pitch = 0.32 + 0.36 * ((out.len() as f32 * LYRIC_PITCH_STEP).fract());
    out.push(LyricVocal {
        time_ms,
        sustain_ms,
        pitch,
    });
}

/// Mete las sílabas cantadas en la lista de golpes.
///
/// Un golpe que cae a menos de 70 ms de una sílaba **es** esa sílaba: se le sube
/// la voz y el sustento en vez de duplicar la nota. Si no hay nada fechado ahí
/// (la base tapaba la voz, o el detector no la oyó), la sílaba entra como golpe
/// de melodía propio. Es lo que hace que la pista siga al cantante además de a
/// la batería.
fn merge_lyric_vocals(onsets: &[SongOnset], vocals: &[LyricVocal]) -> Vec<SongOnset> {
    if vocals.is_empty() {
        return onsets.to_vec();
    }
    let mut merged = onsets.to_vec();
    merged.sort_by_key(|onset| onset.time_ms);
    let mut synthetic = Vec::new();
    for vocal in vocals {
        let at = vocal.time_ms;
        let first = merged
            .partition_point(|onset| onset.time_ms.saturating_add(LYRIC_MERGE_WINDOW_MS) < at);
        let near = merged[first..]
            .iter()
            .take_while(|onset| onset.time_ms < at.saturating_add(LYRIC_MERGE_WINDOW_MS))
            .enumerate()
            .min_by_key(|(_, onset)| onset.time_ms.abs_diff(at))
            .map(|(slot, _)| first + slot);
        match near {
            Some(index) => {
                let onset = &mut merged[index];
                onset.vocal = onset.vocal.max(LYRIC_VOCAL_ENERGY);
                onset.sustain_ms = onset.sustain_ms.max(vocal.sustain_ms);
            }
            None => synthetic.push(SongOnset {
                time_ms: at,
                kind: OnsetKind::Melody,
                strength: LYRIC_STRENGTH,
                centroid: 0.55,
                pitch: vocal.pitch,
                sustain_ms: vocal.sustain_ms,
                bass: 0.0,
                vocal: LYRIC_VOCAL_ENERGY,
                treble: 0.1,
            }),
        }
    }
    merged.extend(synthetic);
    merged.sort_by_key(|onset| onset.time_ms);
    merged
}

/// Qué papel juega el golpe en la frase. Decide el carril y, sobre todo, qué
/// recuerda el chart para el golpe siguiente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Voz o melodía: el movimiento de la altura manda el carril.
    Melody,
    /// Agudos: escalera que barre el teclado.
    Sweep,
    /// Caja: respuesta en el centro.
    Snare,
    /// Bombo: ancla de la mano izquierda con swing.
    Bass,
    /// Coro con las dos manos: bajo a la izquierda, voz a la derecha.
    Split,
    /// Acento de drop: extremos del teclado y nota dorada.
    Accent,
}

/// Lo que pide un golpe: carril principal, compañero de acorde y papel.
#[derive(Debug, Clone, Copy)]
struct Placement {
    lane: i16,
    partner: Option<i16>,
    role: Role,
}

/// Chart hecho de golpes reales en vez de una rejilla supuesta.
///
/// `PhraseComposer` inventa compases sobre un tempo estimado; esto hace lo
/// contrario: cada nota cae exactamente donde suena un onset del `SongMap`, así
/// que la distancia entre nota y golpe es **cero por construcción** y no hay
/// jitter que corregir. Lo único que se decide es qué golpes se tocan
/// (dificultad) y en qué carril, y eso sale de comparar **voz, bajo y agudo**
/// en cada golpe más el movimiento de la altura: una melodía que sube se ve
/// subir por el teclado, un coro con bajo y voz se toca con las dos manos y un
/// drop barre los extremos. Todo depende solo del golpe y del estado del chart,
/// nunca de una semilla: un seek a cualquier punto suena igual que haber
/// llegado tocando.
#[derive(Debug)]
pub struct OnsetChart {
    params: ChartParams,
    onsets: Vec<SongOnset>,
    /// Sílabas cantadas que aporta la letra sincronizada. Vacío sin letra, y se
    /// guarda aparte para que cambiar de dificultad no se lleve por delante las
    /// notas del cantante.
    vocals: Vec<LyricVocal>,
    /// Siguiente onset que se puede emitir (siempre el primero tras el suelo).
    next: usize,
    /// Notas del último `advance`.
    emitted: Vec<Note>,
    /// Final de la última nota de cada carril, para el hueco mínimo.
    lane_end: [f64; LANES],
    last_note_ms: f64,
    /// Último instante visto por `advance`, para no duplicar ni retroceder.
    last_ms: f64,
    /// Suelo de emisión: `seek + GRACE_MS`.
    floor_ms: f64,
    group: u16,
    /// Altura de la última nota cantada: el Δpitch decide el paso.
    prev_pitch: f32,
    /// Carril de la última nota principal: el punto del que parte la melodía.
    prev_lane: u8,
    /// Carril de la última nota escrita, acordes incluidos: lo que se ve caer.
    press_lane: u8,
    /// Notas seguidas en `press_lane`, acordes incluidos.
    press_run: u8,
    /// ¿Se ha escrito ya alguna nota? Distingue el primer golpe del resto.
    started: bool,
    /// ¿La última nota escrita era melodía? Sin nota anterior no hay Δpitch.
    prev_melody: bool,
    /// Dirección del paso melódico: sube (+1) o baja (-1).
    melody_dir: i16,
    /// Carril del barrido de agudos y su dirección.
    sweep_pos: i16,
    sweep_dir: i16,
    /// Pasos del barrido: cada cuatro se abre el arco.
    sweep_steps: u32,
    /// Bombos colocados: el swing del ancla de la mano izquierda.
    bass_hits: u32,
    /// Respuestas de caja: el centro y el carril de al lado, alternando.
    snare_answer: bool,
}

impl OnsetChart {
    pub fn build(onsets: &[SongOnset], params: ChartParams) -> Self {
        Self::build_with_lyrics(onsets, None, params)
    }

    /// Igual que [`Self::build`], pero con la letra sincronizada delante: cada
    /// sílaba cantada que el detector no haya oído entra como nota de melodía, y
    /// el golpe que sí cae encima de una sílaba sube su voz y su sustento. Es lo
    /// que hace que la pista siga al cantante y no solo a la batería.
    pub fn build_with_lyrics(
        onsets: &[SongOnset],
        lyrics: Option<&LyricsDoc>,
        params: ChartParams,
    ) -> Self {
        let mut chart = Self::empty(params);
        chart.vocals = lyrics.map(lyric_vocals).unwrap_or_default();
        chart.onsets = merge_lyric_vocals(onsets, &chart.vocals);
        chart.seek(0.0);
        chart
    }

    /// Chart vacío con la coreografía a cero, listo para recibir golpes.
    fn empty(params: ChartParams) -> Self {
        Self {
            params,
            onsets: Vec::new(),
            vocals: Vec::new(),
            next: 0,
            emitted: Vec::new(),
            lane_end: [f64::NEG_INFINITY; LANES],
            last_note_ms: f64::NEG_INFINITY,
            last_ms: 0.0,
            floor_ms: 0.0,
            group: 0,
            prev_pitch: 0.0,
            prev_lane: 0,
            press_lane: 0,
            press_run: 0,
            started: false,
            prev_melody: false,
            melody_dir: 1,
            sweep_pos: -1,
            sweep_dir: -1,
            sweep_steps: 0,
            bass_hits: 0,
            snare_answer: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.onsets.is_empty()
    }

    /// Emite las notas de los golpes que empiezan antes de `up_to_ms` y las
    /// devuelve. No repite: pedir por detrás de lo ya escrito no da nada.
    pub fn advance(&mut self, up_to_ms: f64) -> &[Note] {
        self.emitted.clear();
        if self.is_empty() || !up_to_ms.is_finite() || up_to_ms <= self.last_ms {
            return &self.emitted;
        }
        self.last_ms = up_to_ms;
        while let Some(onset) = self.onsets.get(self.next).copied() {
            if f64::from(onset.time_ms) > up_to_ms {
                break;
            }
            let index = self.next;
            self.next += 1;
            // El suelo lo pone el seek: por detrás de él no se escribe nada,
            // aunque el puntero llegue ahí por un salto del reloj.
            if f64::from(onset.time_ms) < self.floor_ms {
                continue;
            }
            self.place(index, onset, true);
        }
        &self.emitted
    }

    /// Vuelve a un punto de la canción con el mismo margen que `PhraseComposer`.
    ///
    /// La memoria se **reconstruye entera** releyendo los golpes anteriores al
    /// suelo sin escribir sus notas: la coreografía recuerda la última altura,
    /// el último carril y la dirección del barrido, y solo se garantiza que el
    /// chart que llega por un seek escribe las mismas notas que el que llegó
    /// tocando si esa memoria se rehace desde el principio. Cuesta un recorrido
    /// sobre los golpes de la canción, y solo ocurre al abrir, al reanudar o al
    /// cambiar de dificultad.
    pub fn seek(&mut self, ms: f64) {
        let start = if ms.is_finite() { ms.max(0.0) } else { 0.0 };
        self.emitted.clear();
        self.floor_ms = start + GRACE_MS;
        self.lane_end = [f64::NEG_INFINITY; LANES];
        self.last_note_ms = f64::NEG_INFINITY;
        self.group = 0;
        self.reset_roles();
        self.next = self
            .onsets
            .partition_point(|onset| f64::from(onset.time_ms) < self.floor_ms);
        for index in 0..self.next {
            let onset = self.onsets[index];
            // El margen de arranque es el suelo de la partida entera: por
            // detrás de él nunca se ha jugado nada, ni llegando tocando.
            if f64::from(onset.time_ms) >= GRACE_MS {
                self.place(index, onset, false);
            }
        }
        self.last_ms = start;
    }

    /// Cambia dificultad y golpes sin tocar lo ya jugado: la memoria se
    /// reconstruye desde `from_ms` y todo lo anterior se olvida.
    ///
    /// La letra que ya conocía el chart se conserva: bajar de Hyper a Chill no
    /// puede borrar las notas del cantante.
    pub fn set_params(&mut self, params: ChartParams, onsets: &[SongOnset], from_ms: f64) {
        self.params = params;
        self.onsets = merge_lyric_vocals(onsets, &self.vocals);
        self.seek(from_ms);
    }

    /// Igual que [`Self::set_params`], con la letra al día. `lyrics` a `None`
    /// conserva la que ya había: solo el documento nuevo cambia las sílabas.
    pub fn set_params_with_lyrics(
        &mut self,
        params: ChartParams,
        onsets: &[SongOnset],
        lyrics: Option<&LyricsDoc>,
        from_ms: f64,
    ) {
        if let Some(doc) = lyrics {
            self.vocals = lyric_vocals(doc);
        }
        self.params = params;
        self.onsets = merge_lyric_vocals(onsets, &self.vocals);
        self.seek(from_ms);
    }

    /// Decide qué pasa con un golpe. `emit == false` es el pre-roll de `seek`:
    /// se actualiza toda la memoria sin escribir ninguna nota.
    fn place(&mut self, index: usize, onset: SongOnset, emit: bool) {
        let difficulty = self.params.difficulty;
        let (min_nps, max_nps, min_gap) = onset_budget(difficulty);
        let time = f64::from(onset.time_ms);
        if !worth_playing(onset.kind, onset.strength, difficulty) {
            return;
        }
        // Techo de densidad: el hueco mínimo entre notas sale del techo de n/s.
        // La voz es la excepción: una sílaba cantada cae donde cae la frase, y
        // con una base de bombo y caja cada 500 ms el techo se la comía siempre
        // (200 ms contra 222 de suelo en Normal): de ahí venía la pista sin
        // notas de letra. Lo que suena canta; lo demás se reparte.
        if !is_voice_led(&onset) && time - self.last_note_ms < 1_000.0 / f64::from(max_nps) {
            return;
        }
        let lanes = self.params.lane_count();
        let placement = self.choreograph(&onset, lanes);
        let Some(lane) = self.pick_lane(placement.lane, time, min_gap, lanes) else {
            return; // todos los carriles pisados: el golpe se cae, no se fuerza
        };
        let gap_before = time - self.last_note_ms;
        let hold = hold_length(&onset, difficulty, self.next_vocal_ms(time));
        let kind = match hold {
            Some(_) => NoteKind::Hold,
            None if difficulty == Difficulty::Hyper && onset.kind == OnsetKind::Hat => {
                NoteKind::Burst
            }
            None => NoteKind::Tap,
        };
        let fever = onset.kind == OnsetKind::Accent || onset.strength >= GOLD_STRENGTH;
        // Un golpe fuerte se dobla aunque su papel no lo pida: en el drop todo
        // cae por parejas. Un hold no se dobla: su cola ya es el lucimiento.
        let partner = placement
            .partner
            .or_else(|| (onset.strength >= CHORD_STRENGTH).then(|| i16::from(mirror(lane, lanes))));
        let chord = kind != NoteKind::Hold && difficulty != Difficulty::Chill && partner.is_some();
        let main_kind = if chord { NoteKind::Chord } else { kind };
        let length = hold.map_or(0.0, f32::from);
        let group = if chord { self.next_group() } else { 0 };
        let mut slot = 0u8;
        let note = Note {
            id: self.note_id(index, slot),
            lane,
            kind: main_kind,
            at_ms: time,
            length_ms: length,
            fever,
            group,
        };
        self.write(note, emit);
        self.remember(&onset, lane, placement.role);
        slot += 1;
        if chord {
            if let Some(other) =
                partner.and_then(|wanted| self.partner_lane(lane, wanted, time, min_gap, lanes))
            {
                let note = Note {
                    id: self.note_id(index, slot),
                    lane: other,
                    kind: NoteKind::Chord,
                    at_ms: time,
                    length_ms: 0.0,
                    fever,
                    group,
                };
                self.write(note, emit);
                slot += 1;
            }
        }
        // Suelo de densidad: si el hueco se ha hecho largo (un puente, un
        // silencio), el golpe se dobla en otro carril para que la pista no se
        // muera. Chill no dobla: ahí menos es más.
        if difficulty != Difficulty::Chill
            && !chord
            && hold.is_none()
            && slot == 1
            && gap_before.is_finite()
            && gap_before >= 1_000.0 / f64::from(min_nps)
        {
            let partner = i16::from(mirror(lane, lanes));
            if let Some(other) = self.partner_lane(lane, partner, time, min_gap, lanes) {
                let group = self.next_group();
                let note = Note {
                    id: self.note_id(index, slot),
                    lane: other,
                    kind: NoteKind::Chord,
                    at_ms: time,
                    length_ms: 0.0,
                    fever,
                    group,
                };
                self.write(note, emit);
            }
        }
    }

    /// Decide qué pide un golpe comparando lo que suena de verdad: voz contra
    /// bajo contra agudo, el papel del instrumento y la altura.
    fn choreograph(&mut self, onset: &SongOnset, lanes: u8) -> Placement {
        let last = i16::from(lanes.saturating_sub(1));
        let half = i16::from((lanes / 2).max(1));
        let bass = onset.bass.clamp(0.0, 1.0);
        let vocal = onset.vocal.clamp(0.0, 1.0);
        let treble = onset.treble.clamp(0.0, 1.0);

        // Coro o drop con las dos manos: el bajo en la mano izquierda y la voz
        // en la derecha, a la vez. Es el acorde que se ve venir de lejos.
        if lanes >= 4
            && self.params.difficulty != Difficulty::Chill
            && bass > STRONG_BAND
            && vocal > STRONG_BAND
        {
            let left = self.next_bass_lane((half - 1).max(0));
            let span = (last - half).max(0);
            let right = half + (onset.pitch.clamp(0.0, 1.0) * f32::from(span)).round() as i16;
            return Placement {
                lane: left,
                partner: Some(right.clamp(half, last)),
                role: Role::Split,
            };
        }

        // Un acento de verdad: los extremos del teclado. Es el golpe que se
        // recuerda de la canción, y se juega con las dos manos.
        if onset.kind == OnsetKind::Accent {
            let lane = if onset.centroid < 0.5 { 0 } else { last };
            return Placement {
                lane,
                partner: Some(last - lane),
                role: Role::Accent,
            };
        }

        // Voz y melodía: la altura y su movimiento mandan el carril.
        if onset.kind == OnsetKind::Melody
            || (vocal >= VOCAL_FLOOR && vocal >= bass * 0.9 && vocal >= treble * 0.75)
        {
            return Placement {
                lane: self.melody_lane(onset, lanes),
                partner: None,
                role: Role::Melody,
            };
        }

        // Agudos: escalera que barre el teclado y da la vuelta en el borde.
        if onset.kind == OnsetKind::Hat || (treble > STRONG_BAND && treble > bass && treble > vocal)
        {
            return Placement {
                lane: self.next_sweep_lane(lanes),
                partner: None,
                role: Role::Sweep,
            };
        }

        // Bombo y bajo: el ancla de la mano izquierda, con swing. El grave
        // manda solo si le saca margen a la voz; si no, es un charles gordo.
        if onset.kind == OnsetKind::Kick || bass > vocal * BASS_MARGIN {
            return Placement {
                lane: self.next_bass_lane(half),
                partner: None,
                role: Role::Bass,
            };
        }

        // Caja y todo lo que no es nada claro: la respuesta, en el centro.
        Placement {
            lane: self.next_snare_lane(half, last),
            partner: None,
            role: Role::Snare,
        }
    }

    /// Carril de una nota de voz: la altura manda y, sobre todo, **cómo se
    /// mueve**. Sube hacia la derecha, baja hacia la izquierda y en los saltos
    /// grandes aterriza en el registro, que es lo que hace que un arpegio se
    /// vea recorrer el teclado en vez de martillear un carril.
    fn melody_lane(&mut self, onset: &SongOnset, lanes: u8) -> i16 {
        let last = i16::from(lanes.saturating_sub(1));
        let width = i16::from(lanes.max(1));
        let pitch = onset.pitch.clamp(0.0, 1.0);
        let absolute = (pitch * f32::from(last)).round() as i16;
        // Sin nota cantada anterior no hay movimiento que medir: manda el
        // registro, que siempre es musical.
        if !self.started || !self.prev_melody {
            return absolute;
        }
        let delta = pitch - self.prev_pitch;
        if !delta.is_finite() || delta.abs() > MELODY_LEAP {
            return absolute;
        }
        let base = i16::from(self.prev_lane);
        if (-MELODY_STEP..=MELODY_STEP).contains(&delta) {
            // Misma altura: trino con el carril vecino, alternando el sentido.
            // Repetir el carril cinco veces seguidas es el tic que aburre.
            self.melody_dir = -self.melody_dir;
        } else {
            self.melody_dir = if delta > 0.0 { 1 } else { -1 };
        }
        (base + self.melody_dir).rem_euclid(width)
    }

    /// Escalera de agudos: recorre el teclado de lado a lado y da la vuelta al
    /// llegar al borde. Cada cuatro pasos se salta un carril para abrir el arco
    /// en vez de dibujar el mismo serrucho de dos carriles.
    fn next_sweep_lane(&mut self, lanes: u8) -> i16 {
        let last = i16::from(lanes.saturating_sub(1));
        if self.sweep_pos < 0 {
            self.sweep_pos = last;
            self.sweep_dir = -1;
        } else {
            let step = if lanes >= 4 && self.sweep_steps % 4 == 3 {
                2
            } else {
                1
            };
            let mut next = self.sweep_pos + self.sweep_dir * step;
            if !(0..=last).contains(&next) {
                self.sweep_dir = -self.sweep_dir;
                next = (self.sweep_pos + self.sweep_dir * step).clamp(0, last);
            }
            self.sweep_pos = next;
        }
        self.sweep_steps = self.sweep_steps.wrapping_add(1);
        self.sweep_pos
    }

    /// Ancla del bombo: alterna el borde izquierdo con dos respuestas hacia el
    /// centro. Cuatro golpes dan una vuelta entera, así que nunca se queda en
    /// el carril 0 como una máquina.
    fn next_bass_lane(&mut self, ceiling: i16) -> i16 {
        let swing = [0i16, ceiling.saturating_sub(1).max(0), 0, ceiling.max(0)];
        let lane = swing[(self.bass_hits % 4) as usize];
        self.bass_hits = self.bass_hits.wrapping_add(1);
        lane
    }

    /// Respuesta de caja: el centro y el carril de al lado, alternando.
    fn next_snare_lane(&mut self, half: i16, last: i16) -> i16 {
        let answer = if half < last { half + 1 } else { half };
        let lane = if self.snare_answer { answer } else { half };
        self.snare_answer = !self.snare_answer;
        lane.clamp(0, last)
    }

    /// Apunta el golpe colocado: es lo que hace que el siguiente sepa si sube,
    /// baja, barre o alterna.
    fn remember(&mut self, onset: &SongOnset, lane: u8, role: Role) {
        if role == Role::Melody {
            self.prev_pitch = onset.pitch.clamp(0.0, 1.0);
        }
        self.prev_melody = role == Role::Melody;
        self.prev_lane = lane;
    }

    /// Devuelve la coreografía a cero: primera nota, primer barrido, manos
    /// quietas. Se llama al abrir el chart y en cada seek.
    fn reset_roles(&mut self) {
        self.prev_pitch = 0.0;
        self.prev_lane = 0;
        self.press_lane = 0;
        self.press_run = 0;
        self.started = false;
        self.prev_melody = false;
        self.melody_dir = 1;
        self.sweep_pos = -1;
        self.sweep_dir = -1;
        self.sweep_steps = 0;
        self.bass_hits = 0;
        self.snare_answer = false;
    }

    /// Carril definitivo de la nota principal: recorta el pedido, respeta el
    /// hueco mínimo y **nunca** deja un tercer golpe seguido en el mismo carril
    /// (se cambia de mano; es la única regla que se salta la coreografía).
    fn pick_lane(&self, preferred: i16, at_ms: f64, gap: f64, lanes: u8) -> Option<u8> {
        let wanted = clamp_lane(preferred, lanes);
        let lane = self.free_lane(wanted, at_ms, gap, lanes)?;
        if self.started && lane == self.press_lane && self.press_run >= MAX_SAME_LANE {
            let other = mirror(lane, lanes);
            if let Some(other) = self.free_lane(other, at_ms, gap, lanes) {
                if other != lane {
                    return Some(other);
                }
            }
        }
        Some(lane)
    }

    /// Carril del compañero de acorde: el pedido, y si está pisado, el espejo.
    fn partner_lane(&self, main: u8, partner: i16, at_ms: f64, gap: f64, lanes: u8) -> Option<u8> {
        for wanted in [partner, i16::from(mirror(main, lanes))] {
            let wanted = clamp_lane(wanted, lanes);
            if wanted == main {
                continue;
            }
            if let Some(lane) = self.free_lane(wanted, at_ms, gap, lanes) {
                if lane != main {
                    return Some(lane);
                }
            }
        }
        None
    }

    /// Id estable por `(onset, hueco)`: un seek renumera igual que haber
    /// llegado tocando, sin contadores que dependan del camino recorrido.
    fn note_id(&self, index: usize, slot: u8) -> u32 {
        (index as u32)
            .wrapping_mul(MAX_NOTES_PER_ONSET)
            .wrapping_add(u32::from(slot))
            .wrapping_add(1)
    }

    fn write(&mut self, note: Note, emit: bool) {
        if emit {
            self.emitted.push(note);
        }
        let end = note.end_ms();
        if let Some(slot) = self.lane_end.get_mut(usize::from(note.lane)) {
            *slot = (*slot).max(end);
        }
        self.last_note_ms = self.last_note_ms.max(note.at_ms);
        // La racha se cuenta sobre lo que de verdad cae en pantalla, acordes
        // incluidos: un compañero de acorde en el mismo carril del siguiente
        // golpe son tres notas seguidas en el mismo sitio.
        if self.started && note.lane == self.press_lane {
            self.press_run = self.press_run.saturating_add(1);
        } else {
            self.press_run = 1;
        }
        self.press_lane = note.lane;
        self.started = true;
    }

    fn next_group(&mut self) -> u16 {
        self.group = self.group.wrapping_add(1).max(1);
        self.group
    }

    /// Instante de la siguiente nota cantada (melodía o acento) después de
    /// `from_ms`. Sirve para recortar la cola de un hold y llevarse por delante
    /// lo mínimo. Lee la lista completa de golpes, no la ya emitida, así que da
    /// lo mismo llegar tocando que por un seek.
    fn next_vocal_ms(&self, from_ms: f64) -> Option<f64> {
        let from = u32::try_from(from_ms.max(0.0) as u64).unwrap_or(u32::MAX);
        let first = self.onsets.partition_point(|onset| onset.time_ms <= from);
        self.onsets[first..]
            .iter()
            .find(|onset| matches!(onset.kind, OnsetKind::Melody | OnsetKind::Accent))
            .map(|onset| f64::from(onset.time_ms))
    }

    /// Primer carril libre alrededor del pedido: `preferred`, `-1`, `+1`, `-2`,
    /// `+2`... El desplazamiento es lo que evita que dos golpes seguidos del
    /// mismo instrumento caigan en el mismo carril dentro del hueco mínimo.
    fn free_lane(&self, preferred: u8, at_ms: f64, gap: f64, lanes: u8) -> Option<u8> {
        for step in 0..u16::from(lanes) {
            let magnitude = step.div_ceil(2) as i16;
            let delta = if step % 2 == 1 { -magnitude } else { magnitude };
            let candidate = i16::from(preferred) + delta;
            if candidate < 0 || candidate >= i16::from(lanes) {
                continue;
            }
            let lane = candidate as u8;
            if at_ms - self.lane_end[usize::from(lane)] >= gap {
                return Some(lane);
            }
        }
        None
    }
}

/// Semilla estable por pista (FNV-1a de 64 bits sobre `TrackRef::key`).
pub fn track_seed(key: &str) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

/// Pizarra de un compás: coloca notas sin pisarse y sin repetir carril.
#[derive(Debug)]
struct BarWriter {
    notes: Vec<Note>,
    next_id: u32,
    group: u16,
    start_ms: f64,
    beat_ms: f64,
    bar_ms: f64,
    lanes: u8,
    difficulty: Difficulty,
    /// 0..1: cuánto del motivo se toca. Un intro o un puente no piden lo mismo
    /// que un drop.
    density: f32,
    rng: SplitMix64,
    last_lane: u8,
    /// Final de la última nota de cada carril en los compases anteriores.
    lane_end: [f64; LANES],
}

impl BarWriter {
    fn at(&self, beat: f64) -> f64 {
        self.start_ms + beat * self.beat_ms
    }

    /// Beats que caben en el compás (4 salvo que la rejilla mienta).
    fn beats(&self) -> f64 {
        (self.bar_ms / self.beat_ms).max(1.0)
    }

    /// Un carril al azar **al otro lado** del último, y que no esté ocupado por
    /// una cola: el ping-pong entre las dos manos es lo que hace que el compás
    /// se lea. Dos notas seguidas en el mismo carril con dos dedos son el tic
    /// más aburrido de un juego de ritmo.
    fn free_lane(&mut self) -> u8 {
        let n = self.lanes.max(2);
        let half = (n / 2).max(1);
        let mut picked = (self.last_lane + half) % n;
        for _ in 0..6 {
            if picked != self.last_lane && !self.lane_busy(picked) {
                self.last_lane = picked;
                return picked;
            }
            picked = self.rng.below(usize::from(n)) as u8;
        }
        if picked == self.last_lane {
            picked = (self.last_lane + 1) % n;
        }
        self.last_lane = picked;
        picked
    }

    /// ¿Sigue sonando la cola de una nota en ese carril desde el compás
    /// anterior? Entonces no es buen sitio para empezar el dibujo.
    fn lane_busy(&self, lane: u8) -> bool {
        self.lane_end
            .get(usize::from(lane))
            .is_some_and(|end| *end > self.start_ms)
    }

    /// ¿Pisa algo en ese carril? Los holds ocupan toda su cola, y el hueco
    /// mínimo cuenta también contra la última nota del compás anterior: a 160
    /// bpm un dieciseisavo son 94 ms, así que una nota al final de un compás
    /// queda pegada a la primera del siguiente.
    fn occupied(&self, lane: u8, at: f64, end: f64) -> bool {
        if let Some(&previous_end) = self.lane_end.get(usize::from(lane)) {
            if at < previous_end + MIN_GAP_MS {
                return true;
            }
        }
        self.notes.iter().any(|note| {
            note.lane == lane && at < note.end_ms() + MIN_GAP_MS && note.at_ms < end + MIN_GAP_MS
        })
    }

    fn emit(
        &mut self,
        beat: f64,
        lane: u8,
        kind: NoteKind,
        length_beats: f64,
        fever: bool,
        group: u16,
    ) -> bool {
        if lane >= self.lanes || self.notes.len() >= MAX_NOTES_PER_BAR {
            return false;
        }
        if beat < 0.0 || beat >= self.beats() {
            return false;
        }
        // En un tramo flojo el motivo propone y la densidad dispone: la intro
        // respira en vez de soltar seis notas por compás.
        if self.density < 1.0 && !self.rng.chance(self.density) {
            return false;
        }
        let at = self.at(beat);
        let length_ms = (length_beats * self.beat_ms).max(0.0);
        if self.occupied(lane, at, at + length_ms) {
            return false;
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.notes.push(Note {
            id,
            lane,
            kind,
            at_ms: at,
            length_ms: length_ms as f32,
            fever,
            group,
        });
        // El carril queda apuntado para que el motivo siguiente arranque al
        // otro lado del teclado en vez de repetir el dibujo.
        self.last_lane = lane;
        true
    }

    fn tap(&mut self, beat: f64, lane: u8, fever: bool) -> bool {
        self.emit(beat, lane, NoteKind::Tap, 0.0, fever, 0)
    }

    fn hold(&mut self, beat: f64, lane: u8, length_beats: f64, fever: bool) -> bool {
        self.emit(beat, lane, NoteKind::Hold, length_beats, fever, 0)
    }

    fn burst(&mut self, beat: f64, lane: u8, fever: bool) -> bool {
        self.emit(beat, lane, NoteKind::Burst, 0.0, fever, 0)
    }

    /// Acorde de dos o tres carriles. Solo cuenta si caen al menos dos: un
    /// "acorde" de una nota no es un acorde.
    fn chord(&mut self, beat: f64, wanted: &[u8], fever: bool) -> bool {
        if beat < 0.0 || beat >= self.beats() || self.notes.len() + 2 > MAX_NOTES_PER_BAR {
            return false;
        }
        let at = self.at(beat);
        let mut free = [0u8; LANES];
        let mut count = 0;
        for &lane in wanted {
            if lane < self.lanes && count < LANES && !self.occupied(lane, at, at) {
                free[count] = lane;
                count += 1;
            }
        }
        if count < 2 {
            return false;
        }
        self.group = self.group.wrapping_add(1).max(1);
        let group = self.group;
        for lane in free.iter().take(count) {
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1);
            self.notes.push(Note {
                id,
                lane: *lane,
                kind: NoteKind::Chord,
                at_ms: at,
                length_ms: 0.0,
                fever,
                group,
            });
        }
        true
    }

    fn write(&mut self, motif: Motif, voice: &Voice) {
        match motif {
            Motif::Stairs => self.stairs(voice),
            Motif::Echo => self.echo(voice),
            Motif::CallResponse => self.call_response(voice),
            Motif::Trill => self.trill(voice),
            Motif::Chords => self.chords(voice),
            Motif::Pulse => self.pulse(voice),
            Motif::Cascade => self.cascade(voice),
        }
    }

    /// Escalera que sube o baja carril a carril. Arranca donde acabó el compás
    /// anterior y elige el lado que tiene sitio: así dos compases seguidos no
    /// repiten el mismo dibujo. En un drop sube a dieciseisavos; en chill se
    /// salta un escalón de cada cuatro.
    fn stairs(&mut self, voice: &Voice) {
        let fast = self.difficulty == Difficulty::Hyper
            || (self.difficulty == Difficulty::Normal && voice.energy > 0.55);
        let step = if fast { 0.25 } else { 0.5 };
        let count = (self.beats() / step) as usize;
        let n = i32::from(self.lanes.max(2));
        let mut lane = i32::from(self.last_lane).clamp(0, n - 1);
        let mut dir = if lane >= n / 2 { -1 } else { 1 };
        // De vez en cuando la escalera va contra el lado que le tocaba: el
        // motivo se oye igual y el dibujo no se puede anticipar.
        if self.rng.chance(0.2) {
            dir = -dir;
        }
        for i in 0..count {
            if self.difficulty == Difficulty::Chill && i % 4 == 3 {
                lane = (lane + dir).rem_euclid(n);
                continue;
            }
            self.tap(step * i as f64, lane as u8, false);
            lane = (lane + dir).rem_euclid(n);
        }
    }

    /// Un dibujo corto y su repetición en la otra mano. Es lo que hace que el
    /// compás "conteste" solo; con la voz sostenida, la primera nota se mantiene
    /// (hold) y la respuesta llega a mitad de compás.
    fn echo(&mut self, voice: &Voice) {
        let n = self.lanes.max(2);
        let shift = if n >= 4 { n / 2 } else { 1 };
        let base = self.free_lane();
        let mirrored = (base + shift) % n;
        let sustained = voice.vocal > 0.55 && self.difficulty != Difficulty::Chill;
        if sustained {
            // Tres notas en el mismo carril no caben detrás de una cola: la
            // frase se escribe como pregunta larga y dos respuestas.
            self.hold(0.0, base, 1.5, false);
            self.tap(2.0, mirrored, false);
            self.tap(2.75, mirrored, false);
        } else {
            for beat in [0.0, 0.75, 1.5] {
                self.tap(beat, base, false);
            }
            for beat in [2.0, 2.75] {
                self.tap(beat, mirrored, false);
            }
        }
        if voice.energy > 0.8 {
            let close = self.free_lane();
            self.chord(3.5, &[close, (close + shift) % n], false);
        }
    }

    /// Pregunta en una mano, respuesta en la otra: el patrón más legible que
    /// existe con seis carriles.
    fn call_response(&mut self, voice: &Voice) {
        let n = self.lanes.max(2);
        let half = (n / 2).max(1);
        for i in 0..half {
            self.tap(0.5 * f64::from(i), i, false);
        }
        for i in 0..half {
            self.tap(2.0 + 0.5 * f64::from(i), half + i, false);
        }
        if voice.energy > 0.6 {
            let base = self.free_lane();
            self.chord(3.5, &[base, (base + half) % n], false);
        }
    }

    /// Dos carriles alternos a dieciseisavos, con un hueco en medio para que la
    /// muñeca no se quede agarrotada.
    fn trill(&mut self, voice: &Voice) {
        let a = self.free_lane();
        let b = if self.lanes >= 4 {
            (a + self.lanes / 2) % self.lanes
        } else {
            (a + 1) % self.lanes
        };
        let count: u8 = match self.difficulty {
            Difficulty::Chill => 8,
            Difficulty::Normal if voice.treble < 0.20 => 8,
            Difficulty::Normal => 12,
            Difficulty::Hyper => 16,
        };
        let mut left = true;
        for i in 0..count {
            // Un respiro en mitad del trino: continuo y perfecto aburre.
            if i == 7 {
                left = !left;
                continue;
            }
            let lane = if left { a } else { b };
            left = !left;
            self.burst(0.25 * f64::from(i), lane, false);
        }
    }

    /// Acordes en los tiempos fuertes, con una melodía encima en el
    /// contratiempo.
    fn chords(&mut self, voice: &Voice) {
        let n = self.lanes.max(2);
        let base = self.free_lane();
        let third = (base + 2) % n;
        let fifth = (base + 3) % n;
        let heavy = voice.energy > 0.6 || voice.bass > 0.72;
        let plan: &[f64] = if heavy { &[0.0, 1.5, 2.5] } else { &[0.0, 2.0] };
        for &beat in plan {
            if n >= 6 {
                self.chord(beat, &[base, third, fifth], false);
            } else if n >= 4 {
                self.chord(beat, &[base, third], false);
            } else {
                self.chord(beat, &[0, 1], false);
            }
        }
        if voice.energy > 0.5 {
            self.tap(3.5, (base + 1) % n, false);
        }
    }

    /// Negras seguidas. Con voz sostenida o un pad gordo la negra se toca una
    /// vez y se mantiene: el hold que nunca castiga por soltar.
    fn pulse(&mut self, voice: &Voice) {
        let n = self.lanes.max(2);
        let start = self.free_lane();
        let sustained = voice.vocal > 0.55 || voice.mid > 0.62;
        for i in 0..4u8 {
            let beat = f64::from(i);
            let lane = (start + i) % n;
            if sustained && i == 0 {
                self.hold(beat, lane, 1.75, false);
            } else if sustained && i == 2 {
                self.hold(beat, lane, 1.5, false);
            } else {
                self.tap(beat, lane, false);
            }
        }
        if voice.energy > 0.8 {
            // En el drop la negra se dobla en el contratiempo.
            for i in 0..4u8 {
                self.tap(f64::from(i) + 0.5, (start + i + 2) % n, false);
            }
        }
    }

    /// Cascada de arriba abajo, en ráfaga, repitiendo el salto.
    fn cascade(&mut self, voice: &Voice) {
        let n = self.lanes.max(2);
        let count: u8 = match self.difficulty {
            Difficulty::Chill => 8,
            Difficulty::Normal => 12,
            Difficulty::Hyper => 16,
        };
        let mut lane = n - 1;
        for i in 0..count {
            self.burst(0.25 * f64::from(i), lane, false);
            lane = if lane == 0 { n - 1 } else { lane - 1 };
        }
        if voice.energy > 0.7 {
            let base = self.free_lane();
            self.chord(3.5, &[base, (base + 1) % n], false);
        }
    }

    /// Oro en los tramos altos, y solo al empezar frase: dos notas doradas por
    /// compás serían la mitad del chart, no una propina.
    fn decorate(&mut self, voice: &Voice, bar: i64) {
        if bar.rem_euclid(4) != 0 {
            return;
        }
        let lift = voice.section.lift();
        if lift > 0.95 {
            self.gild(2);
        } else if lift > 0.78 {
            self.gild(1);
        }
    }

    /// El adorno que separa hyper de "normal pero más rápido": dos ráfagas en el
    /// contratiempo que no vienen de ningún motivo.
    fn flourish(&mut self, voice: &Voice) {
        if self.difficulty != Difficulty::Hyper || voice.energy < 0.55 {
            return;
        }
        let first = self.free_lane();
        self.burst(1.5, first, false);
        let second = self.free_lane();
        self.burst(3.5, second, false);
    }

    /// Marca la nota más cercana al inicio del compás y, si toca, otra a mitad.
    /// Dos doradas pegadas no se distinguen.
    fn gild(&mut self, count: usize) {
        let Some(first) = self.nearest(self.start_ms) else {
            return;
        };
        let mut targets = [first, first];
        if count > 1 {
            if let Some(middle) = self.nearest(self.start_ms + self.bar_ms * 0.5) {
                targets[1] = middle;
            }
        }
        for index in targets.iter().take(count.max(1)) {
            if let Some(note) = self.notes.get_mut(*index) {
                note.fever = true;
            }
        }
    }

    /// Índice de la nota más cercana al instante dado.
    fn nearest(&self, ms: f64) -> Option<usize> {
        let mut best = f64::INFINITY;
        let mut found = None;
        for (index, note) in self.notes.iter().enumerate() {
            let distance = (note.at_ms - ms).abs();
            if distance < best {
                best = distance;
                found = Some(index);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::state::WINDOW_GOOD_MS;
    use spote_core::audio::RATE;
    use spote_core::audio_map::{SongBucket, SongSection};

    fn chart_for(seed: u64, difficulty: Difficulty, lanes: u8) -> PhraseComposer {
        PhraseComposer::new(
            seed,
            ChartParams {
                difficulty,
                lanes,
                bpm_hint: 0.0,
            },
        )
    }

    /// Avanza como el bucle del juego: en pasos de un segundo, no de un tirón.
    fn collect(composer: &mut PhraseComposer, up_to: f64, map: Option<&SongMap>) -> Vec<Note> {
        let mut all = Vec::new();
        let mut now = 1000.0;
        while now <= up_to {
            all.extend(composer.advance(now, map));
            now += 1000.0;
        }
        all
    }

    /// Mapa con estructura de canción de verdad: intro flojo, subida, cuerpo
    /// fuerte con drop y salida. Los cortes de sección salen de `SongMap`.
    fn song_map() -> SongMap {
        let mut buckets = Vec::new();
        for i in 0..400u64 {
            let energy = match i {
                0..=39 => 0.18,
                40..=119 => 0.18 + (i - 40) as f32 / 80.0 * 0.72,
                120..=299 => 0.94,
                _ => 0.20,
            };
            buckets.push(SongBucket {
                at_ms: i * 255,
                energy,
                bass: (energy * 1.1).min(1.0),
                mid: (energy * 0.8 + 0.1).min(1.0),
                treble: energy * 0.6,
                vocal: if (60..=260).contains(&i) { 0.7 } else { 0.15 },
                // Negras a ~120 bpm: un golpe cada dos buckets de 255 ms.
                beat: (i * 255) % 500 < 255,
            });
        }
        let mut map = SongMap::from_buckets(400 * 255, buckets);
        // Las secciones se fijan a mano: el detector del núcleo tiene su propia
        // heurística y aquí lo que se prueba es qué hace el compositor con un
        // tramo fuerte, no si el detector acierta.
        map.sections = vec![
            SongSection {
                start_ms: 0,
                end_ms: 30_000,
                kind: SongSectionKind::Intro,
                energy: 0.18,
            },
            SongSection {
                start_ms: 30_000,
                end_ms: 40_000,
                kind: SongSectionKind::Build,
                energy: 0.50,
            },
            SongSection {
                start_ms: 40_000,
                end_ms: 60_000,
                kind: SongSectionKind::Drop,
                energy: 0.94,
            },
            SongSection {
                start_ms: 60_000,
                end_ms: 102_000,
                kind: SongSectionKind::Chorus,
                energy: 0.94,
            },
        ];
        map
    }

    #[test]
    fn track_seed_is_stable_and_distinct() {
        assert_eq!(
            track_seed("spotify:track:abc"),
            track_seed("spotify:track:abc")
        );
        assert_ne!(
            track_seed("spotify:track:abc"),
            track_seed("spotify:track:abd")
        );
        assert_ne!(track_seed(""), track_seed("a"));
        // FNV arranca de un primo fijo: la clave vacía también da algo.
        assert!(track_seed("") > 0);
    }

    #[test]
    fn same_seed_gives_the_same_notes() {
        let mut a = chart_for(0xDEAD_BEEF, Difficulty::Normal, 4);
        let mut b = chart_for(0xDEAD_BEEF, Difficulty::Normal, 4);
        let first = collect(&mut a, 30_000.0, None);
        let second = collect(&mut b, 30_000.0, None);
        assert!(first.len() > 20, "el generador no está escribiendo nada");
        assert_eq!(first.len(), second.len());
        for (x, y) in first.iter().zip(second.iter()) {
            assert_eq!(x.id, y.id);
            assert_eq!(x.lane, y.lane);
            assert_eq!(x.kind, y.kind);
            assert_eq!(x.group, y.group);
            assert!((x.at_ms - y.at_ms).abs() < f64::EPSILON);
        }
        // Otra semilla tiene que dar otro dibujo.
        let mut c = chart_for(0xDEAD_BEE0, Difficulty::Normal, 4);
        let third = collect(&mut c, 30_000.0, None);
        let same = first.len() == third.len()
            && first
                .iter()
                .zip(third.iter())
                .all(|(x, y)| x.lane == y.lane && (x.at_ms - y.at_ms).abs() < 0.001);
        assert!(!same, "dos semillas distintas no pueden dar el mismo chart");
    }

    #[test]
    fn advance_is_monotonic_and_repeatable() {
        let mut composer = chart_for(7, Difficulty::Normal, 6);
        let mut previous = f64::NEG_INFINITY;
        let mut total = 0;
        let mut now = 2000.0;
        while now <= 60_000.0 {
            let batch = composer.advance(now, None);
            for note in &batch {
                assert!(note.at_ms >= previous - 0.001, "las notas volvieron atrás");
                previous = note.at_ms;
                total += 1;
            }
            now += 500.0;
        }
        assert!(total > 100, "muy pocas notas: {total}");
        assert!(composer.horizon_ms() > 50_000.0);
        // Pedir por detrás de lo ya escrito no duplica nada.
        let before = composer.horizon_ms();
        assert!(composer.advance(now - 1000.0, None).is_empty());
        assert!((composer.horizon_ms() - before).abs() < f64::EPSILON);
    }

    #[test]
    fn seek_keeps_a_grace_margin() {
        let mut composer = chart_for(11, Difficulty::Hyper, 6);
        composer.reset(45_000.0);
        let notes = collect(&mut composer, 60_000.0, None);
        assert!(!notes.is_empty());
        let floor = 45_000.0 + GRACE_MS;
        for note in &notes {
            assert!(
                note.at_ms >= floor,
                "nota en {} con suelo {floor}",
                note.at_ms
            );
        }
        // Y el suelo también aguanta con la rejilla ajustada contra un mapa.
        let map = song_map();
        let grid = BeatGrid::fit(&map, 120.0);
        let mut composer = chart_for(13, Difficulty::Normal, 4);
        composer.set_grid(grid);
        composer.reset(90_000.0);
        assert_eq!(composer.grid().anchor_ms, grid.anchor_ms);
        let notes = collect(&mut composer, 100_000.0, Some(&map));
        assert!(!notes.is_empty());
        for note in &notes {
            assert!(note.at_ms >= 90_000.0 + GRACE_MS);
        }
    }

    #[test]
    fn every_note_is_playable() {
        let map = song_map();
        for lanes in [2u8, 4, 6] {
            for difficulty in Difficulty::ALL {
                let mut composer = chart_for(99, difficulty, lanes);
                let notes = collect(&mut composer, 120_000.0, Some(&map));
                assert!(!notes.is_empty(), "{lanes} carriles sin notas");
                let max_lane = normalize_lanes(lanes);
                let mut last = vec![f64::NEG_INFINITY; usize::from(max_lane)];
                for note in &notes {
                    assert!(
                        note.lane < max_lane,
                        "carril {} fuera de {max_lane}",
                        note.lane
                    );
                    // Dos notas del mismo carril tienen que caber entre ventanas
                    // de juicio, o la primera se pierde sola.
                    let gap = note.at_ms - last[usize::from(note.lane)];
                    assert!(
                        gap >= f64::from(WINDOW_GOOD_MS),
                        "carril {} con {gap:.0} ms entre notas",
                        note.lane
                    );
                    last[usize::from(note.lane)] = note.at_ms;
                    // Solo los holds llevan cola, y siempre hacia delante.
                    if note.kind.is_hold() {
                        assert!(note.length_ms > 0.0);
                        assert!(note.end_ms() > note.at_ms);
                    } else {
                        assert!(note.length_ms.abs() < f32::EPSILON);
                    }
                    if note.kind == NoteKind::Chord {
                        assert!(note.group > 0, "acorde sin grupo");
                    }
                }
            }
        }
    }

    /// Pizarra suelta con la memoria de carriles ya puesta, para mirar el hueco
    /// entre compases sin pelearse con el azar del motivo.
    fn bare_writer(start_ms: f64, lane_end: [f64; LANES]) -> BarWriter {
        BarWriter {
            notes: Vec::new(),
            next_id: 1,
            group: 0,
            start_ms,
            // 160 bpm: 375 ms por negra y 1500 por compás.
            beat_ms: 375.0,
            bar_ms: 1500.0,
            lanes: 6,
            difficulty: Difficulty::Hyper,
            density: 1.0,
            rng: SplitMix64::new(0x1234),
            last_lane: 0,
            lane_end,
        }
    }

    #[test]
    fn a_bar_respects_the_end_of_the_previous_bar() {
        let mut ends = [f64::NEG_INFINITY; LANES];
        // El compás anterior cerró el carril 0 a 1406.25: la primera nota del
        // siguiente caería 94 ms después, dentro de la ventana `Good`.
        ends[0] = 1406.25;
        let mut writer = bare_writer(1500.0, ends);
        assert!(
            !writer.tap(0.0, 0, false),
            "el hueco no puede reiniciarse al cambiar de compás"
        );
        // Los demás carriles no están bloqueados.
        assert!(writer.tap(0.0, 1, false));
        // Y el mismo carril sí cabe en cuanto pasa el hueco mínimo.
        assert!(writer.tap(MIN_GAP_MS / 375.0, 0, false));
    }

    #[test]
    fn min_gap_holds_across_bar_boundaries_at_160_bpm() {
        // A 160 bpm el compás dura 1500 ms y un dieciseisavo 93.75: si el hueco
        // solo mira dentro del compás, la última nota de uno y la primera del
        // siguiente se comen la una a la otra.
        for seed in [3u64, 17, 41, 99] {
            for difficulty in [Difficulty::Normal, Difficulty::Hyper] {
                let mut composer = chart_for(seed, difficulty, 6);
                composer.set_grid(BeatGrid {
                    bpm: 160.0,
                    anchor_ms: 0.0,
                    confidence: 0.9,
                });
                let notes = collect(&mut composer, 40_000.0, None);
                assert!(notes.len() > 100, "semilla {seed}: {}", notes.len());
                let mut last = [f64::NEG_INFINITY; LANES];
                for note in &notes {
                    let lane = usize::from(note.lane);
                    let gap = note.at_ms - last[lane];
                    assert!(
                        gap >= MIN_GAP_MS - 1e-6,
                        "semilla {seed} carril {} con {gap:.2} ms entre notas",
                        note.lane
                    );
                    last[lane] = note.end_ms();
                }
            }
        }
    }

    #[test]
    fn difficulty_scales_density() {
        let map = song_map();
        let mut chill = chart_for(21, Difficulty::Chill, 4);
        let mut hyper = chart_for(21, Difficulty::Hyper, 4);
        let calm = collect(&mut chill, 90_000.0, Some(&map)).len();
        let frantic = collect(&mut hyper, 90_000.0, Some(&map)).len();
        assert!(calm > 60, "chill no escribe nada: {calm}");
        assert!(
            frantic > calm + calm / 4,
            "hyper {frantic} debería meter bastante más que chill {calm}"
        );
    }

    #[test]
    fn params_and_grid_do_not_move_written_notes() {
        let mut composer = chart_for(31, Difficulty::Normal, 4);
        let early = composer.advance(20_000.0, None);
        assert!(!early.is_empty());
        let tail = composer.horizon_ms();
        // Cambiar dificultad a mitad no puede reescribir el pasado.
        composer.set_params(ChartParams {
            difficulty: Difficulty::Hyper,
            lanes: 6,
            bpm_hint: 128.0,
        });
        assert!(composer.advance(20_000.0, None).is_empty());
        assert!((composer.horizon_ms() - tail).abs() < f64::EPSILON);
        assert_eq!(composer.params().lanes, 6);
        assert_eq!(composer.seed(), 31);
        // Una rejilla nueva recoloca el puntero hacia el futuro, nunca al pasado.
        composer.set_grid(BeatGrid {
            bpm: 150.0,
            anchor_ms: 0.0,
            confidence: 0.9,
        });
        let later = composer.advance(30_000.0, None);
        assert!(!later.is_empty());
        for note in &later {
            assert!(note.at_ms >= tail - 0.001);
        }
    }

    #[test]
    fn drops_get_gold_notes_and_huge_gaps_are_skipped() {
        let map = song_map();
        let mut composer = chart_for(41, Difficulty::Hyper, 4);
        // Compases dentro del cuerpo fuerte del mapa.
        composer.reset(40_000.0);
        let notes = collect(&mut composer, 70_000.0, Some(&map));
        assert!(!notes.is_empty());
        assert!(notes.iter().any(|n| n.fever), "no hay ni una nota dorada");
        // Un salto de una hora no compone el hueco: se salta al presente.
        let mut composer = chart_for(41, Difficulty::Normal, 4);
        assert!(!composer.advance(5_000.0, None).is_empty());
        let jump = composer.advance(3_600_000.0, None);
        assert!(
            jump.len() < 200,
            "se ha compuesto el hueco entero: {}",
            jump.len()
        );
        assert!(
            composer.horizon_ms() > 3_590_000.0,
            "el puntero no ha llegado al presente: {}",
            composer.horizon_ms()
        );
    }

    // -----------------------------------------------------------------
    // Chart de onsets reales
    // -----------------------------------------------------------------

    /// Golpes sintéticos a `per_second` durante `seconds`, rotando familias.
    fn onsets_for(seconds: f64, per_second: f64, kinds: &[OnsetKind]) -> Vec<SongOnset> {
        let step = 1_000.0 / per_second;
        let count = (seconds * per_second) as usize;
        (0..count)
            .map(|i| SongOnset {
                time_ms: (i as f64 * step).round() as u32,
                kind: kinds[i % kinds.len()],
                strength: 0.8,
                centroid: 0.5,
                pitch: ((i * 7) % 10) as f32 / 9.0,
                sustain_ms: 0,
                bass: 0.0,
                vocal: 0.0,
                treble: 0.0,
            })
            .collect()
    }

    fn onset_params(difficulty: Difficulty, lanes: u8) -> ChartParams {
        ChartParams {
            difficulty,
            lanes,
            bpm_hint: 0.0,
        }
    }

    /// Avanza como el bucle del juego y devuelve todas las notas.
    fn play_onsets(chart: &mut OnsetChart, from: f64, up_to: f64) -> Vec<Note> {
        let mut all = Vec::new();
        let mut now = from;
        while now <= up_to {
            all.extend_from_slice(chart.advance(now));
            now += 250.0;
        }
        all
    }

    #[test]
    fn onset_chart_notes_land_on_real_onsets() {
        let onsets = onsets_for(
            20.0,
            8.0,
            &[
                OnsetKind::Kick,
                OnsetKind::Snare,
                OnsetKind::Melody,
                OnsetKind::Hat,
            ],
        );
        let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Normal, 4));
        assert!(!chart.is_empty());
        let notes = play_onsets(&mut chart, 0.0, 20_000.0);
        assert!(notes.len() > 40, "muy pocas notas: {}", notes.len());

        // La distancia entre cada nota y el golpe más cercano es cero: la nota
        // *es* el golpe, no una aproximación sobre una rejilla.
        let mut distances: Vec<f64> = notes
            .iter()
            .map(|note| {
                onsets
                    .iter()
                    .map(|onset| (f64::from(onset.time_ms) - note.at_ms).abs())
                    .fold(f64::INFINITY, f64::min)
            })
            .collect();
        distances.sort_by(f64::total_cmp);
        let median = distances[distances.len() / 2];
        assert!(median.abs() < 0.001, "mediana {median} ms");
        assert!(distances.iter().all(|d| d.abs() < 0.001));
    }

    #[test]
    fn onset_chart_lanes_follow_the_musical_contour() {
        let onsets = vec![
            SongOnset {
                time_ms: 2_000,
                kind: OnsetKind::Kick,
                strength: 0.9,
                ..SongOnset::default()
            },
            SongOnset {
                time_ms: 2_400,
                kind: OnsetKind::Snare,
                strength: 0.9,
                ..SongOnset::default()
            },
            SongOnset {
                time_ms: 2_800,
                kind: OnsetKind::Hat,
                strength: 0.9,
                ..SongOnset::default()
            },
            SongOnset {
                time_ms: 3_200,
                kind: OnsetKind::Melody,
                strength: 0.9,
                pitch: 1.0,
                ..SongOnset::default()
            },
            SongOnset {
                time_ms: 3_600,
                kind: OnsetKind::Melody,
                strength: 0.9,
                pitch: 0.0,
                ..SongOnset::default()
            },
        ];
        let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Hyper, 4));
        let notes = play_onsets(&mut chart, 0.0, 5_000.0);
        let lane_at = |ms: u32| {
            notes
                .iter()
                .find(|note| (note.at_ms - f64::from(ms)).abs() < 0.5)
                .map(|note| note.lane)
        };
        // Bombo a la izquierda, caja al centro, charles a la derecha.
        assert_eq!(lane_at(2_000), Some(0));
        assert_eq!(lane_at(2_400), Some(2));
        assert_eq!(lane_at(2_800), Some(3));
        // Melodía: aguda a la derecha, grave a la izquierda.
        assert_eq!(lane_at(3_200), Some(3));
        assert_eq!(lane_at(3_600), Some(0));
    }

    #[test]
    fn onset_chart_density_stays_inside_the_difficulty_band() {
        let onsets = onsets_for(
            30.0,
            6.0,
            &[
                OnsetKind::Kick,
                OnsetKind::Snare,
                OnsetKind::Melody,
                OnsetKind::Hat,
            ],
        );
        let span = (30_000.0 - GRACE_MS) / 1_000.0;
        for difficulty in Difficulty::ALL {
            let mut chart = OnsetChart::build(&onsets, onset_params(difficulty, 4));
            let notes = play_onsets(&mut chart, 0.0, 30_000.0);
            let nps = notes.len() as f64 / span;
            let (min_nps, max_nps, _) = onset_budget(difficulty);
            assert!(
                nps >= f64::from(min_nps) - 0.4,
                "{difficulty:?}: {nps:.2} n/s por debajo de {min_nps}"
            );
            assert!(
                nps <= f64::from(max_nps) + 0.4,
                "{difficulty:?}: {nps:.2} n/s por encima de {max_nps}"
            );
        }
    }

    #[test]
    fn onset_chart_respects_the_min_gap_per_lane() {
        let onsets = onsets_for(
            30.0,
            6.0,
            &[
                OnsetKind::Kick,
                OnsetKind::Snare,
                OnsetKind::Melody,
                OnsetKind::Hat,
            ],
        );
        for lanes in [2u8, 4, 6] {
            for difficulty in Difficulty::ALL {
                let mut chart = OnsetChart::build(&onsets, onset_params(difficulty, lanes));
                let notes = play_onsets(&mut chart, 0.0, 30_000.0);
                assert!(!notes.is_empty(), "{difficulty:?} sin notas");
                let (_, _, min_gap) = onset_budget(difficulty);
                let mut last = [f64::NEG_INFINITY; LANES];
                for note in &notes {
                    assert!(
                        note.lane < normalize_lanes(lanes),
                        "carril {} fuera de {lanes}",
                        note.lane
                    );
                    let lane = usize::from(note.lane);
                    let gap = note.at_ms - last[lane];
                    assert!(
                        gap >= min_gap - 1e-6,
                        "{difficulty:?} carril {} con {gap:.1} ms entre notas",
                        note.lane
                    );
                    last[lane] = note.end_ms();
                }
            }
        }
    }

    #[test]
    fn onset_chart_uses_real_sustain_for_holds_and_chords_accents() {
        let onsets = vec![
            SongOnset {
                time_ms: 2_000,
                kind: OnsetKind::Melody,
                strength: 0.5,
                pitch: 0.4,
                sustain_ms: 420,
                ..SongOnset::default()
            },
            SongOnset {
                time_ms: 3_000,
                kind: OnsetKind::Accent,
                strength: 1.0,
                centroid: 0.2,
                ..SongOnset::default()
            },
        ];
        let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Normal, 4));
        let notes = play_onsets(&mut chart, 0.0, 4_000.0);
        let hold = notes
            .iter()
            .find(|note| note.kind == NoteKind::Hold)
            .expect("el sustento de 420 ms tiene que ser un hold");
        assert!((hold.length_ms - 420.0).abs() < f32::EPSILON);
        assert!((hold.end_ms() - hold.at_ms - 420.0).abs() < 0.001);
        // El acento de fuerza 1 se dobla en acorde (dos carriles, mismo grupo).
        let chord: Vec<&Note> = notes
            .iter()
            .filter(|note| note.kind == NoteKind::Chord)
            .collect();
        assert_eq!(chord.len(), 2, "el acento no se ha doblado");
        assert!(chord[0].group > 0 && chord[0].group == chord[1].group);
        assert!((chord[0].at_ms - chord[1].at_ms).abs() < 0.001);
        assert_ne!(chord[0].lane, chord[1].lane);
        // Chill no lleva holds ni acordes: ahí menos es más.
        let mut chill = OnsetChart::build(&onsets, onset_params(Difficulty::Chill, 4));
        let calm = play_onsets(&mut chill, 0.0, 4_000.0);
        assert!(calm.iter().all(|note| note.kind == NoteKind::Tap));
    }

    #[test]
    fn onset_chart_seek_matches_arriving_by_playing() {
        let onsets = onsets_for(
            30.0,
            6.0,
            &[
                OnsetKind::Kick,
                OnsetKind::Snare,
                OnsetKind::Melody,
                OnsetKind::Hat,
            ],
        );
        let params = onset_params(Difficulty::Hyper, 4);
        let mut played = OnsetChart::build(&onsets, params);
        let all = play_onsets(&mut played, 0.0, 30_000.0);
        assert!(all.len() > 60);

        let seek_ms = 12_000.0;
        let mut sought = OnsetChart::build(&onsets, params);
        sought.seek(seek_ms);
        let tail = play_onsets(&mut sought, seek_ms, 30_000.0);
        // Nada antes del suelo: el jugador necesita ver la pista.
        for note in &tail {
            assert!(
                note.at_ms >= seek_ms + GRACE_MS,
                "nota en {} con suelo {}",
                note.at_ms,
                seek_ms + GRACE_MS
            );
        }
        let expected: Vec<&Note> = all
            .iter()
            .filter(|note| note.at_ms >= seek_ms + GRACE_MS)
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(tail.len(), expected.len(), "el seek pierde o añade notas");
        for (seeked, played) in tail.iter().zip(expected.iter()) {
            assert!((seeked.at_ms - played.at_ms).abs() < 0.001);
            assert_eq!(seeked.lane, played.lane, "carril distinto tras el seek");
            assert_eq!(seeked.kind, played.kind);
            assert_eq!(seeked.id, played.id, "el id no puede depender del camino");
        }
    }

    #[test]
    fn onset_chart_advance_never_duplicates() {
        let onsets = onsets_for(20.0, 6.0, &[OnsetKind::Kick, OnsetKind::Snare]);
        let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Normal, 4));
        let first = play_onsets(&mut chart, 0.0, 10_000.0);
        assert!(!first.is_empty());
        let written = first.len();
        // Pedir por detrás de lo ya escrito no devuelve nada...
        assert!(chart.advance(5_000.0).is_empty());
        assert!(chart.advance(9_999.0).is_empty());
        // ...y lo que queda por delante sale una sola vez.
        let mut seen = Vec::new();
        let mut now = 10_000.0;
        while now <= 20_000.0 {
            seen.extend_from_slice(chart.advance(now));
            now += 250.0;
        }
        let mut ids: Vec<u32> = first.iter().map(|note| note.id).collect();
        ids.extend(seen.iter().map(|note| note.id));
        let unique: std::collections::HashSet<u32> = ids.iter().copied().collect();
        assert_eq!(unique.len(), ids.len(), "hay notas repetidas");
        assert!(written > 10);
        // `set_params` con otra dificultad recoloca y sigue sin repetir.
        chart.set_params(onset_params(Difficulty::Chill, 4), &onsets, 20_000.0);
        assert!(chart.advance(20_000.0).is_empty());
    }

    #[test]
    fn onset_chart_without_onsets_is_inert() {
        let mut chart = OnsetChart::build(&[], onset_params(Difficulty::Normal, 4));
        assert!(chart.is_empty());
        assert!(chart.advance(10_000.0).is_empty());
        chart.seek(4_000.0);
        assert!(chart.advance(20_000.0).is_empty());
    }

    /// Una voz que sube tiene que verse subir por el teclado y una que baja,
    /// bajar. Es la diferencia entre "una nota más" y un arpegio de verdad.
    #[test]
    fn a_rising_melody_climbs_and_a_falling_one_descends() {
        // Paso de dos semitonos, por debajo del salto: la mano se desplaza un
        // carril por nota en vez de aterrizar en el registro.
        let pitches = [0.00f32, 0.05, 0.10, 0.15, 0.20, 0.15, 0.10, 0.05, 0.00];
        let onsets: Vec<SongOnset> = pitches
            .iter()
            .enumerate()
            .map(|(i, pitch)| SongOnset {
                time_ms: 2_000 + i as u32 * 150,
                kind: OnsetKind::Melody,
                strength: 0.6,
                pitch: *pitch,
                vocal: 0.9,
                ..SongOnset::default()
            })
            .collect();
        let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Hyper, 6));
        let notes = play_onsets(&mut chart, 0.0, 5_000.0);
        let lanes: Vec<u8> = notes.iter().map(|note| note.lane).collect();
        assert_eq!(
            lanes,
            vec![0, 1, 2, 3, 4, 3, 2, 1, 0],
            "el dibujo no sube y baja"
        );
    }

    /// Coro con bajo y voz a la vez: mano izquierda para el bajo, derecha para
    /// la voz, en el mismo instante y en el mismo acorde.
    #[test]
    fn strong_bass_and_vocal_split_the_keyboard_between_the_hands() {
        let onsets = vec![SongOnset {
            time_ms: 2_000,
            // El detector puede llamarlo bombo: la energía es la que manda.
            kind: OnsetKind::Kick,
            strength: 0.7,
            pitch: 0.8,
            bass: 0.75,
            vocal: 0.70,
            ..SongOnset::default()
        }];
        let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Normal, 6));
        let notes = play_onsets(&mut chart, 0.0, 3_000.0);
        assert_eq!(notes.len(), 2, "el coro suena con las dos manos");
        let (left, right) = (notes[0].lane, notes[1].lane);
        assert!(left < 3, "la mano izquierda es el bajo: {left}");
        assert!(right >= 3, "la mano derecha es la voz: {right}");
        assert!(notes.iter().all(|note| note.kind == NoteKind::Chord));
        assert!(notes[0].group > 0 && notes[0].group == notes[1].group);
        assert!((notes[0].at_ms - notes[1].at_ms).abs() < f64::EPSILON);
    }

    /// Veinte golpes idénticos seguidos: el chart tiene que usar varios carriles
    /// y no puede dejar tres notas seguidas en el mismo. Es justo lo que hacía
    /// que el generador pareciera hecho con una plantilla.
    #[test]
    fn twenty_identical_onsets_never_hammer_the_same_lane() {
        let onsets: Vec<SongOnset> = (0..20)
            .map(|i| SongOnset {
                time_ms: 1_500 + i as u32 * 160,
                kind: OnsetKind::Kick,
                strength: 0.6,
                bass: 0.8,
                ..SongOnset::default()
            })
            .collect();
        for lanes in [4u8, 6] {
            let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Hyper, lanes));
            let notes = play_onsets(&mut chart, 0.0, 6_000.0);
            assert!(notes.len() >= 16, "{lanes} carriles: {}", notes.len());
            let mut used = [0usize; LANES];
            let mut run = 0u8;
            let mut previous = u8::MAX;
            for note in &notes {
                used[usize::from(note.lane)] += 1;
                if note.lane == previous {
                    run += 1;
                    assert!(
                        run <= MAX_SAME_LANE,
                        "tres notas en el carril {}",
                        note.lane
                    );
                } else {
                    run = 1;
                    previous = note.lane;
                }
            }
            let distinct = used.iter().filter(|hits| **hits > 0).count();
            assert!(
                distinct >= 3,
                "{lanes} carriles y solo se usan {distinct}: {used:?}"
            );
        }
    }

    /// Una canción con de todo (bombos, cajas, melodía y charles) no puede dejar
    /// carriles muertos: el chart barre el teclado entero.
    #[test]
    fn a_mixed_song_uses_every_lane() {
        let onsets = onsets_for(
            20.0,
            6.0,
            &[
                OnsetKind::Kick,
                OnsetKind::Snare,
                OnsetKind::Melody,
                OnsetKind::Hat,
            ],
        );
        for lanes in [4u8, 6] {
            let mut chart = OnsetChart::build(&onsets, onset_params(Difficulty::Hyper, lanes));
            let notes = play_onsets(&mut chart, 0.0, 20_000.0);
            let mut used = [0usize; LANES];
            for note in &notes {
                used[usize::from(note.lane)] += 1;
            }
            let count = usize::from(normalize_lanes(lanes));
            assert!(
                used[..count].iter().all(|hits| *hits > 0),
                "{lanes} carriles con huecos: {used:?}"
            );
        }
    }

    fn lyric_word(start_ms: u64, end_ms: u64, text: &str) -> Word {
        Word {
            start_ms,
            end_ms,
            text: text.to_string(),
            optional: false,
        }
    }

    fn lyric_line(start_ms: u64, end_ms: u64, words: &[(u64, u64, &str)]) -> LyricLine {
        LyricLine {
            start_ms,
            end_ms,
            text: words
                .iter()
                .map(|(_, _, text)| *text)
                .collect::<Vec<&str>>()
                .join(" "),
            words: words
                .iter()
                .map(|(from, to, text)| lyric_word(*from, *to, text))
                .collect(),
            words_exact: true,
        }
    }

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

    /// La cadena entera: audio mantenido → `sustain_ms` real → `NoteKind::Hold`.
    /// Es el fallo del playtest: los golpes estaban, pero no había una sola tile
    /// de mantener porque el sostén se medía con el transitorio y valía 0.
    #[test]
    fn sustained_vocal_audio_becomes_hold_notes() {
        // El silencio inicial pasa el margen de arranque del chart (`GRACE_MS`).
        let map = spote_core::audio_map::analyze_samples(&sung_phrase(1_400));
        let melody = map
            .onsets
            .iter()
            .find(|onset| onset.kind == OnsetKind::Melody)
            .expect("la frase cantada no ha dado melodía");
        assert!(
            melody.sustain_ms >= 250,
            "el detector deja {} ms de sostén",
            melody.sustain_ms
        );

        let mut chart = OnsetChart::build(&map.onsets, onset_params(Difficulty::Normal, 4));
        let notes = play_onsets(&mut chart, 0.0, map.duration_ms as f64);
        let hold = notes
            .iter()
            .find(|note| note.kind == NoteKind::Hold)
            .unwrap_or_else(|| {
                panic!(
                    "{} notas y ni un hold: {:?}",
                    notes.len(),
                    notes
                        .iter()
                        .map(|note| (note.at_ms, note.kind))
                        .collect::<Vec<_>>()
                )
            });
        assert!(hold.length_ms >= 250.0, "cola de {} ms", hold.length_ms);
        assert!(hold.end_ms() > hold.at_ms);
    }

    /// Una letra sincronizada es una partitura vocal: si la letra dice que ahí
    /// se canta, hay nota y hold aunque el audio de fondo no dé ni un golpe.
    #[test]
    fn lyrics_drive_vocal_tiles_and_holds_even_without_audio() {
        let doc = LyricsDoc {
            synced: true,
            lines: vec![
                lyric_line(2_000, 3_000, &[(2_000, 2_900, "respiro")]),
                lyric_line(
                    3_500,
                    5_600,
                    &[
                        (3_500, 3_800, "largo"),
                        (3_900, 4_200, "y"),
                        (4_300, 5_500, "ancho"),
                    ],
                ),
            ],
            ..LyricsDoc::default()
        };
        // Fondo flojo y lejos de las sílabas: no puede tapar ni adelantar nada.
        let quiet = vec![
            SongOnset {
                time_ms: 1_500,
                kind: OnsetKind::Kick,
                strength: 0.10,
                ..SongOnset::default()
            },
            SongOnset {
                time_ms: 6_200,
                kind: OnsetKind::Hat,
                strength: 0.10,
                ..SongOnset::default()
            },
        ];
        let mut chart =
            OnsetChart::build_with_lyrics(&quiet, Some(&doc), onset_params(Difficulty::Normal, 4));
        assert!(!chart.is_empty(), "sin golpes de audio el chart sigue vivo");
        let notes = play_onsets(&mut chart, 0.0, 6_500.0);
        for start in [2_000.0, 3_500.0, 3_900.0, 4_300.0] {
            assert!(
                notes.iter().any(|note| (note.at_ms - start).abs() < 1.0),
                "la sílaba en {start} ms no tiene nota: {:?}",
                notes.iter().map(|note| note.at_ms).collect::<Vec<_>>()
            );
        }
        // La primera sílaba aguanta hasta el verso siguiente: hold de un segundo.
        let first = notes
            .iter()
            .find(|note| (note.at_ms - 2_000.0).abs() < 1.0)
            .expect("hay nota en la primera sílaba");
        assert_eq!(first.kind, NoteKind::Hold);
        assert!(
            (first.length_ms - 1_000.0).abs() < 1.0,
            "cola de {} ms",
            first.length_ms
        );

        // Y un golpe que sí existe justo debajo de una sílaba no se duplica: la
        // nota es la del cantante, con la cola que pide la letra.
        let drum = vec![SongOnset {
            time_ms: 2_010,
            kind: OnsetKind::Kick,
            strength: 0.9,
            bass: 0.30,
            ..SongOnset::default()
        }];
        let mut boosted =
            OnsetChart::build_with_lyrics(&drum, Some(&doc), onset_params(Difficulty::Normal, 4));
        let notes = play_onsets(&mut boosted, 0.0, 6_500.0);
        let near: Vec<&Note> = notes
            .iter()
            .filter(|note| (note.at_ms - 2_000.0).abs() < 120.0)
            .collect();
        assert_eq!(
            near.len(),
            1,
            "la sílaba se ha duplicado: {:?}",
            near.iter().map(|note| note.at_ms).collect::<Vec<_>>()
        );
        assert_eq!(
            near[0].kind,
            NoteKind::Hold,
            "el golpe cantado no se sostiene"
        );
        assert!(
            near[0].length_ms >= 900.0,
            "cola de {} ms",
            near[0].length_ms
        );
    }
}
