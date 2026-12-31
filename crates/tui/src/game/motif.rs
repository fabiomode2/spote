//! Azar propio y memoria de motivos.
//!
//! Sin `rand`: un SplitMix64 de 20 líneas da todo lo que hace falta y, sobre
//! todo, es reproducible. La misma semilla genera siempre el mismo chart; es lo
//! que permite decir que la partida es justa.

use super::note::Difficulty;

/// Avance del estado por paso (constante de oro del SplitMix).
const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
const MIX_A: u64 = 0xBF58_476D_1CE4_E5B9;
const MIX_B: u64 = 0x94D0_49BB_1331_11EB;
/// Semilla de `Default`: un número fijo y aburrido, a propósito.
const DEFAULT_SEED: u64 = 0x5EED_0BAD_C0FF_EE01;

/// SplitMix64: generador pequeño, sin dependencias y de periodo completo.
#[derive(Debug, Clone, Copy)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Siguiente número de 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GOLDEN);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(MIX_A);
        z = (z ^ (z >> 27)).wrapping_mul(MIX_B);
        z ^ (z >> 31)
    }

    /// Flotante en `0..1` con 24 bits de mantisa (los que aguanta un `f32`).
    pub fn f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        bits as f32 / 16_777_216.0
    }

    /// Flotante uniforme en `from..to`. Si el rango está invertido o vacío
    /// devuelve `from`, sin pánicos.
    pub fn range(&mut self, from: f32, to: f32) -> f32 {
        if to <= from || !from.is_finite() || !to.is_finite() {
            return from;
        }
        from + self.f32() * (to - from)
    }

    /// Índice en `0..n`. `0` si `n` es 0, para que nadie divida por cero.
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    /// Moneda cargada: `true` con probabilidad `p` (recortada a 0..1).
    pub fn chance(&mut self, p: f32) -> bool {
        if p <= 0.0 {
            return false;
        }
        self.f32() < p.min(1.0)
    }
}

impl Default for SplitMix64 {
    fn default() -> Self {
        Self::new(DEFAULT_SEED)
    }
}

/// La figura rítmica de un compás.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motif {
    /// Escalera que sube o baja carril a carril.
    Stairs,
    /// Un dibujo corto y su repetición desplazada medio compás.
    Echo,
    /// Pregunta en una mano, respuesta en la otra.
    CallResponse,
    /// Dos carriles en dieciseisavos.
    Trill,
    /// Acordes en los tiempos fuertes.
    Chords,
    /// Negras seguidas, primero tranquilas que en el drop.
    Pulse,
    /// Cascada de arriba abajo.
    Cascade,
}

/// Peso relativo de cada motivo según energía y dificultad. Cero lo descarta.
fn weight(motif: Motif, energy: f32, difficulty: Difficulty) -> f32 {
    let e = energy.clamp(0.0, 1.0);
    let base = match motif {
        Motif::Stairs => 1.0 + e * 1.1,
        Motif::Echo => 1.5 - e * 0.5,
        Motif::CallResponse => 1.3,
        Motif::Trill => (e - 0.30).max(0.0) * 3.2,
        Motif::Chords => 1.4,
        Motif::Pulse => 2.2 - e * 1.3,
        Motif::Cascade => (e - 0.45).max(0.0) * 3.6,
    };
    match difficulty {
        Difficulty::Chill => match motif {
            // El trino y la cascada son lo que más castiga en teclado pequeño.
            Motif::Trill | Motif::Cascade => base * 0.2,
            Motif::Pulse => base * 1.4,
            _ => base,
        },
        Difficulty::Normal => base,
        Difficulty::Hyper => match motif {
            Motif::Trill | Motif::Cascade => base * 2.6,
            Motif::Stairs => base * 1.3,
            Motif::Pulse => base * 0.35,
            _ => base,
        },
    }
    .max(0.0)
}

/// Memoria de frases: recuerda qué motivo sonó para no repetirlo hasta el
/// aburrimiento y para alternar denso con aire.
#[derive(Debug, Clone)]
pub struct MotifMemory {
    last: Option<Motif>,
    run: u8,
    bars: u32,
}

/// Cuántos compases seguidos aguanta el mismo motivo antes de prohibirlo.
const MAX_RUN: u8 = 2;

impl MotifMemory {
    pub fn new() -> Self {
        Self {
            last: None,
            run: 0,
            bars: 0,
        }
    }

    /// Vuelve al estado de una partida recién abierta (seek o cambio de pista).
    pub fn reset(&mut self) {
        self.last = None;
        self.run = 0;
        self.bars = 0;
    }

    /// Elige el motivo del siguiente compás.
    pub fn next(&mut self, rng: &mut SplitMix64, energy: f32, difficulty: Difficulty) -> Motif {
        let banned = if self.run >= MAX_RUN { self.last } else { None };
        let mut pick = pick_weighted(rng, energy, difficulty, banned).unwrap_or(Motif::Pulse);
        // El último compás de cada frase de cuatro deja caer las ráfagas: así la
        // frase aterriza en vez de quedarse colgada en el aire.
        if self.bars % 4 == 3 {
            pick = match pick {
                Motif::Trill | Motif::Cascade => {
                    if banned == Some(Motif::Chords) {
                        Motif::Pulse
                    } else {
                        Motif::Chords
                    }
                }
                other => other,
            };
        }

        if Some(pick) == self.last {
            self.run = self.run.saturating_add(1);
        } else {
            self.run = 1;
        }
        self.last = Some(pick);
        self.bars = self.bars.wrapping_add(1);
        pick
    }
}

impl Default for MotifMemory {
    fn default() -> Self {
        Self::new()
    }
}

/// Sorteo ponderado. Devuelve `None` solo si no queda ningún motivo con peso.
fn pick_weighted(
    rng: &mut SplitMix64,
    energy: f32,
    difficulty: Difficulty,
    banned: Option<Motif>,
) -> Option<Motif> {
    const ALL: [Motif; 7] = [
        Motif::Stairs,
        Motif::Echo,
        Motif::CallResponse,
        Motif::Trill,
        Motif::Chords,
        Motif::Pulse,
        Motif::Cascade,
    ];
    let mut total = 0.0_f32;
    for motif in ALL {
        if Some(motif) == banned {
            continue;
        }
        total += weight(motif, energy, difficulty);
    }
    if total <= 0.0 {
        return None;
    }
    let mut roll = rng.range(0.0, total);
    let mut fallback = None;
    for motif in ALL {
        if Some(motif) == banned {
            continue;
        }
        let w = weight(motif, energy, difficulty);
        if w <= 0.0 {
            continue;
        }
        fallback.get_or_insert(motif);
        if roll < w {
            return Some(motif);
        }
        roll -= w;
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_is_deterministic_and_seed_sensitive() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        let mut c = SplitMix64::new(43);
        let mut same = 0;
        for _ in 0..64 {
            let x = a.next_u64();
            assert_eq!(x, b.next_u64());
            if x != c.next_u64() {
                same += 1;
            }
        }
        // Con semillas distintas no puede salir la misma secuencia entera.
        assert!(same > 60);
        assert_eq!(
            SplitMix64::default().next_u64(),
            SplitMix64::default().next_u64()
        );
    }

    #[test]
    fn splitmix_helpers_stay_in_range() {
        let mut rng = SplitMix64::new(7);
        for _ in 0..1000 {
            let f = rng.f32();
            assert!((0.0..1.0).contains(&f));
            let r = rng.range(2.0, 5.0);
            assert!((2.0..5.0).contains(&r));
            assert!(rng.below(3) < 3);
        }
        assert_eq!(rng.below(0), 0);
        assert_eq!(rng.range(3.0, 3.0), 3.0);
        assert!(!rng.chance(0.0));
        assert!(rng.chance(1.0));
    }

    #[test]
    fn motif_never_three_in_a_row() {
        let mut rng = SplitMix64::new(2024);
        let mut mem = MotifMemory::new();
        let mut prev = None;
        let mut run = 0;
        for _ in 0..400 {
            let m = mem.next(&mut rng, 0.5, Difficulty::Normal);
            if Some(m) == prev {
                run += 1;
                assert!(run < 3, "el mismo motivo tres compases seguidos");
            } else {
                run = 1;
            }
            prev = Some(m);
        }
    }

    #[test]
    fn motif_shapes_with_energy_and_difficulty() {
        let mut rng = SplitMix64::new(11);
        let mut hard = 0;
        let mut calmer = 0;
        let mut mem = MotifMemory::new();
        for _ in 0..300 {
            let m = mem.next(&mut rng, 0.95, Difficulty::Hyper);
            if matches!(m, Motif::Trill | Motif::Cascade | Motif::Stairs) {
                hard += 1;
            }
        }
        let mut mem = MotifMemory::new();
        for _ in 0..300 {
            let m = mem.next(&mut rng, 0.1, Difficulty::Chill);
            if matches!(m, Motif::Pulse | Motif::Echo | Motif::Chords) {
                calmer += 1;
            }
        }
        assert!(hard > 130, "un drop en hyper debería pedir ráfagas: {hard}");
        assert!(
            calmer > 130,
            "un pasaje flojo debería ser tranquilo: {calmer}"
        );
    }

    #[test]
    fn motif_memory_resets_cleanly() {
        let mut rng = SplitMix64::new(5);
        let mut mem = MotifMemory::new();
        let first = mem.next(&mut rng, 0.5, Difficulty::Normal);
        mem.reset();
        let again = MotifMemory::new().next(&mut SplitMix64::new(5), 0.5, Difficulty::Normal);
        assert_eq!(first, again);
        assert_eq!(MotifMemory::default().last, None);
    }
}
