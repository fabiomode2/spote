//! Reloj de la canción, rejilla de beats y PLL en vivo.
//!
//! Tres piezas con tres dueños distintos, a propósito:
//!
//! - `SongClock` es el **playhead** del juego. Integra el `dt` del bucle en vez
//!   de leer `display_position_ms()`, que va a escalones (suma como mucho 500 ms
//!   desde el último `time-pos` y luego se queda quieto): juzgar contra eso es
//!   juzgar contra un reloj roto. Al playhead solo se le corrige en suave.
//! - `BeatGrid` es la **rejilla** del chart. Se ajusta una vez contra el
//!   `SongMap` y se congela: si la rejilla se reajustara a mitad de canción, las
//!   notas ya dibujadas se moverían bajo los dedos del jugador.
//! - `BeatPll` es solo **estética** y respaldo: sigue los bombos cuando no hay
//!   mapa y da el pulso que brilla en el render. Nunca coloca notas.

use std::time::Instant;

use spote_core::audio::AudioFrame;
use spote_core::audio_map::SongMap;

/// Error que todavía se corrige en suave. Por encima no se toca el playhead.
const SOFT_LIMIT_MS: f64 = 250.0;
/// Fracción del error que se come cada corrección suave (~0.4 s de asiento).
const SOFT_GAIN: f64 = 0.16;
/// Techo del subtick que se suma al pulsar: `on_key` llega después del dibujo.
const SUBTICK_MAX_MS: f64 = 40.0;
/// Correcciones grandes seguidas (≈0.75 s a 60 fps) antes de dar el reloj por
/// perdido. Cubre un reenganche del reproductor sin `on_seek`.
const COARSE_FRAMES: u32 = 45;
/// Todo tempo se pliega en esta banda: por debajo suena a medios tiempos y por
/// encima el render vibra.
const MIN_BPM: f32 = 70.0;
const MAX_BPM: f32 = 160.0;
/// Bombo que abre la ventana de la PLL.
const KICK_MIN: f32 = 0.35;
/// Sin dos bombos más juntos que esto no hay tempo que sacar.
const KICK_LOCKOUT_MS: f64 = 120.0;
/// Por debajo de esta energía no hay música: la PLL se congela.
const SILENCE_ENERGY: f32 = 0.004;
/// Ventana de beats del mapa que se usa para ajustar la rejilla.
const BEAT_WINDOW_MS: u64 = 120_000;
const MAX_BEATS: usize = 256;
/// Confianza a partir de la cual se da el tempo por conocido.
const KNOWN_CONFIDENCE: f32 = 0.55;

/// Pega un tempo a la banda utilizable, doblando o partiendo por octavas.
fn fold_bpm(bpm: f32) -> f32 {
    if !bpm.is_finite() || bpm < 20.0 {
        return BeatGrid::DEFAULT_BPM;
    }
    let mut folded = bpm;
    // El estimador de `audio.rs` mide intervalos entre bombos: con bombos en
    // corcheas devuelve el doble y con medios tiempos la mitad.
    while folded > MAX_BPM {
        folded *= 0.5;
    }
    while folded < MIN_BPM {
        folded *= 2.0;
    }
    folded
}

/// Lo que se necesita de un `AudioFrame` para decidir. Copia pequeña: el frame
/// completo lleva 64 bandas y 256 muestras que aquí no se miran.
#[derive(Debug, Clone, Copy, Default)]
pub struct Probe {
    pub energy: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub beat: bool,
    pub kick_pulse: f32,
    pub bpm: f32,
    pub silent: bool,
}

impl Probe {
    pub fn from_frame(frame: &AudioFrame) -> Self {
        Self {
            energy: frame.energy,
            bass: frame.bass,
            mid: frame.mid,
            treble: frame.treble,
            beat: frame.beat,
            kick_pulse: frame.kick_pulse,
            bpm: frame.bpm,
            silent: frame.silent,
        }
    }
}

/// Reloj de la canción. Integra `dt`; `reconcile` solo corrige en suave.
#[derive(Debug, Clone)]
pub struct SongClock {
    playhead: f64,
    offset_ms: i32,
    /// Adelanto fijo del reloj, separado del offset del jugador: 30 ms absorben
    /// el viaje de ida y vuelta por el IPC de mpv más el frame que la TUI tarda
    /// en pintar. El offset del jugador sigue siendo cosa suya (calibración
    /// manual); esto es el sesgo del sistema.
    base_offset_ms: i32,
    playing: bool,
    drift: f64,
    snaps: u32,
    coarse: u32,
    instant: Instant,
    /// Última muestra del reproductor. Repetirla no es corregir.
    last_reported: u64,
}

/// Sesgo por defecto del reloj de juego (ms). Ver `SongClock::base_offset_ms`.
pub const DEFAULT_BASE_OFFSET_MS: i32 = 30;
/// Tope del sesgo: más que esto no es latencia, es un reloj roto.
const BASE_OFFSET_LIMIT_MS: i32 = 150;

impl SongClock {
    pub fn new(start_ms: f64) -> Self {
        Self {
            playhead: start_ms.max(0.0),
            offset_ms: 0,
            base_offset_ms: DEFAULT_BASE_OFFSET_MS,
            playing: true,
            drift: 0.0,
            snaps: 0,
            coarse: 0,
            instant: Instant::now(),
            last_reported: u64::MAX,
        }
    }

    /// Salto duro: seek, cambio de pista o reloj perdido.
    pub fn reset(&mut self, start_ms: f64) {
        self.playhead = start_ms.max(0.0);
        self.drift = 0.0;
        self.coarse = 0;
        self.snaps = self.snaps.saturating_add(1);
        self.instant = Instant::now();
        self.last_reported = u64::MAX;
    }

    pub fn set_playing(&mut self, playing: bool) {
        if self.playing == playing {
            return;
        }
        self.playing = playing;
        // El subtick se mide desde el último avance: al pausar se reinicia para
        // que la pausa no cuente como tiempo de tecleo.
        self.instant = Instant::now();
    }

    /// Un paso del bucle. Devuelve `now_ms()` ya con el subtick.
    pub fn advance(&mut self, dt: f32) -> f64 {
        // Un `dt` inválido no toca el playhead: un NaN se lo come para siempre
        // y el reloj ya no vuelve. El subtick sí se reancla, que un frame de
        // cero no es tiempo de tecleo.
        if !dt.is_finite() || dt <= 0.0 {
            self.instant = Instant::now();
            return self.now_ms();
        }
        let step = f64::from(dt.clamp(0.0, 0.1));
        if self.playing {
            self.playhead += step * 1000.0;
        }
        self.instant = Instant::now();
        self.now_ms()
    }

    /// Corrige contra el `position_ms` crudo del reproductor. Suave dentro de
    /// ±250 ms; fuera de ahí no se mueve ni un milímetro (un salto duro a mitad
    /// de canción haría fallar todas las notas alrededor).
    pub fn reconcile(&mut self, reported_ms: u64) {
        if !self.playing {
            return;
        }
        let reported = reported_ms as f64;
        // El error se mide contra el **playhead**, nunca contra `at()`: el
        // offset es del jugador (calibración de audio) y, metido en la resta,
        // una corrección suave lo cancelaría en un segundo dejándole sin ajuste.
        let err = reported - self.playhead;
        self.drift = err;
        if err.abs() <= SOFT_LIMIT_MS {
            // Solo se come el error con una muestra **nueva**: `position_ms` se
            // queda quieto entre eventos y repetirlo durante 300 ms haría que el
            // reloj se arrastrara hacia atrás sin que nadie lo empuje.
            self.coarse = 0;
            if reported_ms != self.last_reported {
                self.last_reported = reported_ms;
                self.playhead += err * SOFT_GAIN;
            }
        } else {
            // Insistente y grande: el reproductor se reenganchó sin avisar.
            self.coarse = self.coarse.saturating_add(1);
            if self.coarse >= COARSE_FRAMES {
                self.reset(reported);
            }
        }
    }

    /// Playhead más el subtick de la tecla, en ms de canción.
    pub fn now_ms(&self) -> f64 {
        let sub = if self.playing {
            (self.instant.elapsed().as_secs_f64() * 1000.0).min(SUBTICK_MAX_MS)
        } else {
            0.0
        };
        self.at() + sub
    }

    /// Playhead más el offset del jugador y el sesgo del sistema, sin subtick.
    /// Los dos offsets son integrales (no forman parte del error del reloj) y
    /// solo se aplican al juzgar; `reconcile` sigue mirando el `playhead` puro.
    pub fn at(&self) -> f64 {
        self.playhead + f64::from(self.offset_ms) + f64::from(self.base_offset_ms)
    }

    pub fn set_offset_ms(&mut self, offset_ms: i32) {
        self.offset_ms = offset_ms.clamp(-250, 250);
    }

    pub fn offset_ms(&self) -> i32 {
        self.offset_ms
    }

    /// Sesgo fijo del reloj (IPC de mpv + frame de la TUI). Se acota a ±150 ms:
    /// por encima de eso ya no es latencia, es un reloj que no cuadra.
    pub fn set_base_offset_ms(&mut self, ms: i32) {
        self.base_offset_ms = ms.clamp(-BASE_OFFSET_LIMIT_MS, BASE_OFFSET_LIMIT_MS);
    }

    /// Último error medido contra el reproductor, en ms.
    pub fn drift_ms(&self) -> f64 {
        self.drift
    }

    /// Saltos duros aplicados. Uno por seek o cambio de pista; si sube solo, mal.
    pub fn snaps(&self) -> u32 {
        self.snaps
    }
}

/// Rejilla de beats ajustada offline contra `SongMap` (determinista).
#[derive(Debug, Clone, Copy)]
pub struct BeatGrid {
    pub bpm: f32,
    /// Instante del beat 0 de la rejilla, en ms de canción.
    pub anchor_ms: f64,
    /// 0..1: cuánto se cree la rejilla a sí misma.
    pub confidence: f32,
}

impl BeatGrid {
    pub const DEFAULT_BPM: f32 = 120.0;

    /// Rejilla de tempo fijo y fase 0: el punto de partida siempre disponible.
    pub fn fixed(bpm: f32) -> Self {
        Self {
            bpm: fold_bpm(bpm),
            anchor_ms: 0.0,
            confidence: 0.30,
        }
    }

    /// Ajusta tempo y fase contra los `beat` del mapa completo.
    ///
    /// Prueba el tempo del analizador, sus octavas y unos cuantos tempos de
    /// manual, y se queda con el que concentra mejor los golpes alrededor de la
    /// rejilla (media circular). Devuelve su propia confianza, así que quien la
    /// use puede decidir si fiarse.
    pub fn fit(map: &SongMap, bpm_hint: f32) -> Self {
        let mut beats: Vec<f64> = Vec::with_capacity(MAX_BEATS);
        for bucket in &map.buckets {
            if !bucket.beat || bucket.at_ms >= BEAT_WINDOW_MS {
                continue;
            }
            beats.push(bucket.at_ms as f64);
            if beats.len() >= MAX_BEATS {
                break;
            }
        }
        if beats.is_empty() {
            return Self {
                bpm: if bpm_hint >= 20.0 {
                    fold_bpm(bpm_hint)
                } else {
                    Self::DEFAULT_BPM
                },
                anchor_ms: 0.0,
                confidence: 0.25,
            };
        }

        let mut candidates: Vec<(f32, f32)> = Vec::with_capacity(12);
        if bpm_hint.is_finite() && bpm_hint >= 20.0 {
            let hinted = fold_bpm(bpm_hint);
            // El tempo del analizador es el que más se cree, pero solo por poco:
            // si sus octavas encajan mejor en el mapa, ganan ellas.
            candidates.push((hinted, 0.08));
            candidates.push((fold_bpm(hinted * 0.5), 0.02));
            candidates.push((fold_bpm(hinted * 2.0), 0.02));
        }
        for bpm in [88.0, 96.0, 100.0, 110.0, 120.0, 128.0, 140.0] {
            candidates.push((bpm, 0.0));
        }

        let mut best = (0.0_f32, Self::DEFAULT_BPM, 0.0_f64);
        for (bpm, bonus) in candidates {
            let (score, anchor) = beat_score(&beats, bpm);
            if score + bonus > best.0 {
                best = (score + bonus, bpm, anchor);
            }
        }
        Self {
            bpm: best.1,
            anchor_ms: best.2,
            confidence: best.0.clamp(0.0, 1.0),
        }
    }

    /// Hay un tempo del que fiarse (no solo el 120 de fábrica).
    pub fn known(&self) -> bool {
        self.confidence >= KNOWN_CONFIDENCE
    }

    pub fn beat_ms(&self) -> f64 {
        let bpm = f64::from(self.bpm.max(20.0));
        60_000.0 / bpm
    }

    /// Un compás de 4/4.
    pub fn bar_ms(&self) -> f64 {
        self.beat_ms() * 4.0
    }

    /// Índice de beat fraccionario del instante dado (puede ser negativo).
    pub fn beat_at(&self, ms: f64) -> f64 {
        (ms - self.anchor_ms) / self.beat_ms()
    }

    /// Beat → ms absolutos.
    pub fn snap(&self, beat: f64) -> f64 {
        self.anchor_ms + beat * self.beat_ms()
    }

    /// Fase dentro del beat, 0..1.
    pub fn phase(&self, ms: f64) -> f32 {
        self.beat_at(ms).rem_euclid(1.0) as f32
    }
}

impl Default for BeatGrid {
    fn default() -> Self {
        Self::fixed(Self::DEFAULT_BPM)
    }
}

/// Concentración de los golpes alrededor de una rejilla de `bpm` y su fase.
/// Devuelve `(0..1, ancla en ms)`; el ancla cae dentro del primer beat.
fn beat_score(beats: &[f64], bpm: f32) -> (f32, f64) {
    let period = 60_000.0 / f64::from(bpm.max(20.0));
    if period.is_nan() || period <= 1.0 || beats.is_empty() {
        return (0.0, 0.0);
    }
    let mut sum_cos = 0.0_f64;
    let mut sum_sin = 0.0_f64;
    for &t in beats {
        let angle = std::f64::consts::TAU * (t / period).rem_euclid(1.0);
        sum_cos += angle.cos();
        sum_sin += angle.sin();
    }
    let count = beats.len() as f64;
    let mean_cos = sum_cos / count;
    let mean_sin = sum_sin / count;
    // Longitud del vector medio: 1 si todos los golpes caen en el mismo punto
    // del beat, 0 si están repartidos. Es exactamente la confianza que se busca.
    let r = (mean_cos * mean_cos + mean_sin * mean_sin).sqrt();
    let mut theta = mean_sin.atan2(mean_cos);
    if theta < 0.0 {
        theta += std::f64::consts::TAU;
    }
    let anchor = theta / std::f64::consts::TAU * period;
    (r as f32, anchor)
}

/// PLL en vivo: solo sin `SongMap` (respaldo) y para pulsos visuales.
#[derive(Debug, Clone, Copy, Default)]
pub struct BeatPll {
    bpm: f32,
    /// 0..1 dentro del beat actual.
    phase: f32,
    elapsed_ms: f64,
    last_kick_ms: f64,
    pulse: f32,
    beats: u64,
    lock: u8,
    locked: bool,
}

impl BeatPll {
    pub fn new() -> Self {
        Self {
            bpm: BeatGrid::DEFAULT_BPM,
            phase: 0.0,
            elapsed_ms: 0.0,
            // Negativo: el primer bombo entra sin esperar la ventana.
            last_kick_ms: -KICK_LOCKOUT_MS,
            pulse: 0.0,
            beats: 0,
            lock: 0,
            locked: false,
        }
    }

    /// Un paso. Devuelve el tempo que está usando (plegado a 70..160).
    pub fn update(&mut self, probe: &Probe, dt: f32) -> f32 {
        if !self.bpm.is_finite() || self.bpm < MIN_BPM {
            self.bpm = BeatGrid::DEFAULT_BPM;
        }
        let step = dt.clamp(0.0, 0.1);
        if !step.is_finite() || step <= 0.0 {
            return self.bpm();
        }
        let silence = probe.silent || probe.energy < SILENCE_ENERGY;
        if silence {
            // Sin señal no hay tempo: se congela la fase y se apaga el pulso en
            // vez de dejar que se desboque solo.
            self.pulse = (self.pulse - step * 8.0).max(0.0);
            self.lock = 0;
            self.locked = false;
            return self.bpm();
        }

        self.elapsed_ms += f64::from(step) * 1000.0;

        // El analizador mide el tempo con la mediana de intervalos entre bombos;
        // cuando lo tiene, manda. Se persigue sin tirones.
        let measured = if probe.bpm.is_finite() && probe.bpm >= 20.0 {
            Some(fold_bpm(probe.bpm))
        } else {
            None
        };
        if let Some(target) = measured {
            let gain = if self.locked { 0.6 } else { 2.5 } * step;
            self.bpm += (target - self.bpm) * gain.min(0.5);
        }

        // La fase avanza con el reloj, no con el audio.
        let advanced = f64::from(step) * 1000.0 / self.beat_ms();
        self.phase += advanced as f32;
        if self.phase >= 1.0 {
            let whole = self.phase.floor();
            self.phase -= whole;
            self.beats = self.beats.saturating_add(whole as u64);
        }

        let since = self.elapsed_ms - self.last_kick_ms;
        if probe.kick_pulse > KICK_MIN && since >= KICK_LOCKOUT_MS {
            self.last_kick_ms = self.elapsed_ms;
            // El bombo es el beat 0: se corrige la fase hacia el más cercano.
            let error = if self.phase > 0.5 {
                self.phase - 1.0
            } else {
                self.phase
            };
            self.phase = (self.phase - error * 0.30).rem_euclid(1.0);
            if error.abs() < 0.08 {
                self.lock = self.lock.saturating_add(1).min(8);
            } else {
                self.lock = self.lock.saturating_sub(1);
            }
            self.locked = self.lock >= 4;
            self.pulse = 1.0;
            // Sin tempo del analizador, el intervalo entre bombos es la única
            // medida que queda.
            if measured.is_none() && (200.0..=1000.0).contains(&since) {
                let estimated = fold_bpm((60_000.0 / since) as f32);
                self.bpm += (estimated - self.bpm) * (step * 1.5).min(0.3);
            }
        }

        let decayed = (self.pulse - step * 6.0).max(0.0);
        self.pulse = decayed.max(probe.kick_pulse.clamp(0.0, 1.0));
        self.bpm()
    }

    pub fn bpm(&self) -> f32 {
        if self.bpm >= MIN_BPM && self.bpm.is_finite() {
            self.bpm
        } else {
            BeatGrid::DEFAULT_BPM
        }
    }

    pub fn phase(&self) -> f32 {
        self.phase.clamp(0.0, 1.0)
    }

    /// Envolvente del bombo, 1 → 0.
    pub fn pulse(&self) -> f32 {
        self.pulse.clamp(0.0, 1.0)
    }

    pub fn beat_index(&self) -> u64 {
        self.beats
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn beat_ms(&self) -> f64 {
        60_000.0 / f64::from(self.bpm())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spote_core::audio_map::SongBucket;

    fn bucket(at_ms: u64, beat: bool) -> SongBucket {
        SongBucket {
            at_ms,
            energy: 0.5,
            bass: 0.5,
            mid: 0.3,
            treble: 0.2,
            vocal: 0.2,
            beat,
        }
    }

    fn kick() -> Probe {
        Probe {
            energy: 0.5,
            bass: 0.6,
            mid: 0.3,
            treble: 0.2,
            beat: true,
            kick_pulse: 1.0,
            bpm: 120.0,
            silent: false,
        }
    }

    #[test]
    fn clock_integrates_dt_and_freezes_when_paused() {
        let mut clock = SongClock::new(0.0);
        // Estos tests miden el playhead: el sesgo del sistema se apaga aquí y
        // se prueba aparte en `clock_base_offset_shifts_at_without_touching_reconcile`.
        clock.set_base_offset_ms(0);
        clock.advance(0.05);
        assert!((clock.at() - 50.0).abs() < 0.5);
        clock.advance(0.05);
        assert!((clock.at() - 100.0).abs() < 0.5);
        clock.set_playing(false);
        clock.advance(0.05);
        assert!((clock.at() - 100.0).abs() < 0.5, "en pausa no avanza");
        clock.set_playing(true);
        clock.advance(0.02);
        assert!((clock.at() - 120.0).abs() < 0.5);
        // El subtick existe y está acotado: es lo que salva la tecla que llega
        // después del dibujo.
        let now = clock.now_ms();
        assert!(now - clock.at() <= SUBTICK_MAX_MS);
        assert!(now >= clock.at());
    }

    #[test]
    fn clock_soft_correction_stays_inside_the_window() {
        let mut clock = SongClock::new(0.0);
        clock.set_base_offset_ms(0);
        clock.advance(0.0);
        // 200 ms de desfase: entra en suave y se come como mucho un 16 %.
        clock.reconcile(200);
        let after = clock.at();
        assert!(after > 0.0, "tiene que acercarse");
        assert!(
            after <= SOFT_LIMIT_MS * SOFT_GAIN + 1.0,
            "de golpe no: {after}"
        );
        assert!((clock.drift_ms() - 200.0).abs() < 1.0);

        // Repetir la misma muestra no arrastra el reloj: es un valor viejo.
        let held = clock.at();
        for _ in 0..30 {
            clock.reconcile(200);
        }
        assert!(
            (clock.at() - held).abs() < 0.001,
            "la muestra repetida no corrige"
        );

        // Con muestras que avanzan como en la vida real, el error se cierra.
        let mut reported = 200u64;
        for _ in 0..600 {
            clock.advance(1.0 / 60.0);
            reported += 17;
            clock.reconcile(reported);
        }
        assert!(
            clock.drift_ms().abs() < 20.0,
            "desfase {}",
            clock.drift_ms()
        );
        assert_eq!(clock.snaps(), 0, "una corrección suave no es un salto");
    }

    #[test]
    fn clock_ignores_a_single_huge_error_and_snaps_when_insistent() {
        let mut clock = SongClock::new(0.0);
        clock.set_base_offset_ms(0);
        clock.advance(0.0);
        clock.reconcile(9_000);
        assert!(
            clock.at() < 1.0,
            "un salto de 9 s no se aplica de uno en uno"
        );
        assert_eq!(clock.snaps(), 0);
        for _ in 1..COARSE_FRAMES {
            clock.reconcile(9_000);
        }
        assert_eq!(clock.snaps(), 1, "insistente sí: el reloj se había perdido");
        assert!((clock.at() - 9_000.0).abs() < 1.0);
        // Y `reset` es el salto explícito de seek.
        clock.reset(1_234.0);
        assert_eq!(clock.snaps(), 2);
        assert!((clock.at() - 1_234.0).abs() < 0.001);
    }

    #[test]
    fn clock_offset_is_clamped_and_applied() {
        let mut clock = SongClock::new(1000.0);
        clock.set_base_offset_ms(0);
        clock.set_offset_ms(40);
        assert!((clock.at() - 1040.0).abs() < 0.001);
        clock.set_offset_ms(-9_000);
        assert_eq!(clock.offset_ms(), -250);
        // En pausa no se corrige contra el reproductor.
        let mut paused = SongClock::new(500.0);
        paused.set_base_offset_ms(0);
        paused.set_playing(false);
        paused.reconcile(0);
        assert!((paused.at() - 500.0).abs() < 0.001);
    }

    #[test]
    fn clock_base_offset_shifts_at_without_touching_reconcile() {
        let mut clock = SongClock::new(1_000.0);
        // El sesgo por defecto compensa el IPC de mpv y el frame de la TUI.
        assert_eq!(DEFAULT_BASE_OFFSET_MS, 30);
        assert!((clock.at() - 1_030.0).abs() < 0.001);
        clock.set_base_offset_ms(-90);
        assert!((clock.at() - 910.0).abs() < 0.001);
        // Acotado a ±150: más allá no es latencia.
        clock.set_base_offset_ms(9_000);
        assert!((clock.at() - 1_150.0).abs() < 0.001);
        clock.set_base_offset_ms(-9_000);
        assert!((clock.at() - 850.0).abs() < 0.001);
        // `reconcile` sigue midiendo contra el playhead puro: si el sesgo
        // entrara en la resta, la corrección suave se lo comería en un segundo.
        let mut clock = SongClock::new(0.0);
        clock.set_playing(true);
        assert!((clock.at() - 30.0).abs() < 0.001);
        clock.advance(0.0);
        clock.reconcile(0);
        assert!(
            (clock.playhead - 0.0).abs() < 0.001,
            "el playhead no puede saltar por el sesgo: {}",
            clock.playhead
        );
        assert!((clock.drift_ms() - 0.0).abs() < 0.001);
        // Y sobrevive al seek: es del sistema, no del tramo.
        clock.reset(5_000.0);
        assert!((clock.at() - 5_030.0).abs() < 0.001);
    }

    #[test]
    fn clock_offset_survives_soft_correction() {
        let mut clock = SongClock::new(0.0);
        clock.set_base_offset_ms(0);
        clock.set_offset_ms(60);
        // Dos segundos de muestras que avanzan como el `time-pos` real: 16 ms
        // por frame contra los 16.6 del playhead.
        let mut reported = 0u64;
        for _ in 0..120 {
            clock.advance(1.0 / 60.0);
            reported += 16;
            clock.reconcile(reported);
        }
        // El offset del jugador sigue en pie: si `reconcile` lo metiera en la
        // resta, se lo habría comido y esto valdría ~0.
        let ahead = clock.now_ms() - reported as f64;
        assert!(
            ahead > 50.0,
            "la corrección suave se ha comido el offset: {ahead}"
        );
        assert!(
            ahead <= 60.0 + SUBTICK_MAX_MS,
            "el offset no puede crecer con las correcciones: {ahead}"
        );
        // Y el playhead, sin el offset dentro, va pegado al reproductor.
        assert!(
            (clock.playhead - reported as f64).abs() < 10.0,
            "playhead {} contra {reported}",
            clock.playhead
        );
        assert!(
            clock.drift_ms().abs() < 10.0,
            "desfase medido {}",
            clock.drift_ms()
        );
        assert_eq!(clock.snaps(), 0, "una corrección suave no es un salto");
    }

    #[test]
    fn grid_folds_the_octave_both_ways() {
        assert!((BeatGrid::fixed(240.0).bpm - 120.0).abs() < 0.001);
        assert!((BeatGrid::fixed(60.0).bpm - 120.0).abs() < 0.001);
        assert!((BeatGrid::fixed(45.0).bpm - 90.0).abs() < 0.001);
        assert!((BeatGrid::fixed(128.0).bpm - 128.0).abs() < 0.001);
        assert!((BeatGrid::fixed(0.0).bpm - BeatGrid::DEFAULT_BPM).abs() < 0.001);
        assert!((BeatGrid::fixed(f32::NAN).bpm - BeatGrid::DEFAULT_BPM).abs() < 0.001);
        assert!((BeatGrid::default().bpm - BeatGrid::DEFAULT_BPM).abs() < 0.001);
        assert!(!BeatGrid::default().known());
    }

    #[test]
    fn grid_beat_math_round_trips() {
        let grid = BeatGrid {
            bpm: 120.0,
            anchor_ms: 250.0,
            confidence: 0.9,
        };
        assert!((grid.beat_ms() - 500.0).abs() < 0.001);
        assert!((grid.bar_ms() - 2000.0).abs() < 0.001);
        assert!((grid.snap(0.0) - 250.0).abs() < 0.001);
        assert!((grid.snap(2.0) - 1250.0).abs() < 0.001);
        assert!((grid.beat_at(1250.0) - 2.0).abs() < 0.001);
        assert!((grid.beat_at(0.0) + 0.5).abs() < 0.001);
        assert!(grid.known());
        let phase = grid.phase(1250.0);
        assert!(phase.abs() < 0.001 || (phase - 1.0).abs() < 0.001);
        // La fase está normalizada aunque el instante sea anterior al ancla.
        let early = grid.phase(-250.0);
        assert!((0.0..=1.0).contains(&early));
    }

    #[test]
    fn grid_fit_finds_the_beats_of_the_map() {
        // 60 bombos a 120 bpm clavados: la rejilla tiene que salir sola.
        let buckets = (0..60).map(|i| bucket(i * 500, true)).collect::<Vec<_>>();
        let map = SongMap::from_buckets(30_000, buckets);
        let grid = BeatGrid::fit(&map, 0.0);
        assert!((grid.bpm - 120.0).abs() < 0.5, "bpm {}", grid.bpm);
        assert!(grid.confidence > 0.8, "confianza {}", grid.confidence);
        assert!(grid.known());
        // El ancla cae dentro del primer beat.
        assert!(grid.anchor_ms >= 0.0 && grid.anchor_ms < grid.beat_ms());
        // Y también cuando el analizador miente una octava.
        let grid = BeatGrid::fit(&map, 240.0);
        assert!((grid.bpm - 120.0).abs() < 0.5, "bpm {}", grid.bpm);
        let grid = BeatGrid::fit(&map, 60.0);
        assert!((grid.bpm - 120.0).abs() < 0.5, "bpm {}", grid.bpm);
        // Mapa vacío: el respaldo del hint, sin pánico.
        let empty = SongMap::default();
        let grid = BeatGrid::fit(&empty, 0.0);
        assert!((grid.bpm - BeatGrid::DEFAULT_BPM).abs() < 0.001);
        assert!(!grid.known());
    }

    #[test]
    fn pll_locks_on_kicks_and_folds_the_octave() {
        let mut pll = BeatPll::new();
        assert!(!pll.locked());
        // 8 s a 120 bpm con el bombo justo en cada beat.
        let mut t = 0.0_f64;
        let mut next_kick = 0.0_f64;
        let mut probe = Probe {
            kick_pulse: 0.0,
            beat: false,
            ..kick()
        };
        for _ in 0..480 {
            probe.kick_pulse = if t >= next_kick {
                next_kick += 500.0;
                1.0
            } else {
                0.0
            };
            probe.beat = probe.kick_pulse > 0.5;
            pll.update(&probe, 1.0 / 60.0);
            t += 1000.0 / 60.0;
        }
        assert!((pll.bpm() - 120.0).abs() < 3.0, "bpm {}", pll.bpm());
        assert!(pll.locked(), "debería haber enganchado");
        assert!(pll.beat_index() > 4);
        assert!((0.0..=1.0).contains(&pll.phase()));
        assert!((0.0..=1.0).contains(&pll.pulse()));

        // Un 210 doblado se queda en su octava, no en 210.
        let mut pll = BeatPll::new();
        let mut fast = kick();
        fast.bpm = 210.0;
        for _ in 0..240 {
            pll.update(&fast, 1.0 / 60.0);
        }
        assert!(pll.bpm() <= MAX_BPM + 0.01, "bpm {}", pll.bpm());
        assert!(pll.bpm() > MIN_BPM);
    }

    #[test]
    fn pll_freezes_on_silence() {
        let mut pll = BeatPll::new();
        let quiet = Probe {
            energy: 0.0,
            silent: true,
            kick_pulse: 0.0,
            bpm: 0.0,
            beat: false,
            ..kick()
        };
        for _ in 0..120 {
            pll.update(&quiet, 1.0 / 60.0);
        }
        assert!(pll.phase().abs() < 0.0001, "en silencio no corre la fase");
        assert_eq!(pll.beat_index(), 0);
        assert!(pll.pulse().abs() < 0.0001);
        pll.reset();
        assert!(!pll.locked());
        assert!((pll.bpm() - BeatGrid::DEFAULT_BPM).abs() < 0.001);
    }

    #[test]
    fn probe_copies_the_frame() {
        let frame = AudioFrame {
            energy: 0.4,
            bass: 0.6,
            mid: 0.5,
            treble: 0.3,
            beat: true,
            kick_pulse: 0.8,
            bpm: 98.0,
            silent: false,
            ..AudioFrame::default()
        };
        let probe = Probe::from_frame(&frame);
        assert!((probe.bpm - 98.0).abs() < 0.001);
        assert!((probe.kick_pulse - 0.8).abs() < 0.001);
        assert!(probe.beat);
        assert!(!probe.silent);
        assert_eq!(Probe::default().energy, 0.0);
    }
}
