//! Chispas del juego: coordenadas normalizadas, gravedad y vida corta.
//!
//! El render es quien decide glifo y color a partir de `tone` y `life`; aquí
//! solo se mueven puntos en 0..1 para que el sistema sea independiente del
//! tamaño de la terminal.

use super::motif::SplitMix64;

/// Envolventes del tono: el render elige la paleta con este índice.
pub const TONES: u8 = 5;
/// Techo duro de partículas vivas. Es un juego de terminal: 640 glifos ya es
/// mucho y por encima de eso solo se pierden frames.
const MAX_PARTICLES: usize = 640;
/// Gravedad en unidades normalizadas por segundo al cuadrado.
const GRAVITY: f32 = 1.35;
/// Rozamiento horizontal por segundo (proporcional a la velocidad).
const DRAG: f32 = 2.2;
/// Vida por segundo: 2.2 deja una chispa viva ~0.45 s.
const LIFE_RATE: f32 = 2.2;

/// Una chispa. Coordenadas **normalizadas** 0..1: el render las escala a celdas.
#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    /// 1 → 0. El render la usa para atenuar y acortar el glifo.
    pub life: f32,
    /// 0..TONES; el render elige glifo y color.
    pub tone: u8,
}

/// Charco de partículas reutilizado entre frames: ni un `Vec` nuevo por golpe.
#[derive(Debug)]
pub struct Particles {
    items: Vec<Particle>,
    rng: SplitMix64,
}

impl Particles {
    pub fn new() -> Self {
        Self {
            items: Vec::with_capacity(64),
            rng: SplitMix64::new(0x5EED_5A17_0BAD_1234),
        }
    }

    /// Chispas hacia arriba desde un punto: el golpe de una nota.
    pub fn spark(&mut self, x: f32, y: f32, count: u8, tone: u8) {
        let tone = tone % TONES;
        for _ in 0..count {
            let vx = self.rng.range(-0.22, 0.22);
            let vy = self.rng.range(-1.05, -0.45);
            let life = self.rng.range(0.65, 1.0);
            self.push(Particle {
                x: x.clamp(0.0, 1.0),
                y: y.clamp(0.0, 1.0),
                vx,
                vy,
                life,
                tone,
            });
        }
    }

    /// Explosión radial: fiebre, drops y hitos de combo.
    pub fn burst(&mut self, x: f32, y: f32, count: u8, tone: u8) {
        let tone = tone % TONES;
        for _ in 0..count {
            // Un abanico uniforme; el desorden sale del rng del radio y del
            // ángulo, no de repetir siempre los mismos cuatro ejes.
            let angle = self.rng.range(0.0, std::f32::consts::TAU);
            let speed = self.rng.range(0.35, 1.15);
            let life = self.rng.range(0.7, 1.0);
            self.push(Particle {
                x: x.clamp(0.0, 1.0),
                y: y.clamp(0.0, 1.0),
                vx: angle.cos() * speed,
                vy: angle.sin() * speed,
                life,
                tone,
            });
        }
    }

    /// Un paso de simulación. `dt` se recorta para que un frame lento no mande
    /// las partículas a la otra punta de la pantalla.
    pub fn step(&mut self, dt: f32) {
        let step = dt.clamp(0.0, 0.1);
        if !step.is_finite() || step <= 0.0 || self.items.is_empty() {
            return;
        }
        for p in &mut self.items {
            p.vy += GRAVITY * step;
            p.vx *= (1.0 - DRAG * step).max(0.0);
            p.x += p.vx * step;
            p.y += p.vy * step;
            p.life -= LIFE_RATE * step;
        }
        self.items.retain(|p| p.life > 0.0);
    }

    pub fn items(&self) -> &[Particle] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Vacía el charco sin soltar la reserva de memoria.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Alta con techo: si se llena, se tira lo más viejo (lo que ya está
    /// apagado), que es justo lo que menos se nota.
    fn push(&mut self, particle: Particle) {
        if self.items.len() >= MAX_PARTICLES {
            self.items.remove(0);
        }
        self.items.push(particle);
    }
}

impl Default for Particles {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spark_spawns_the_requested_count_in_range() {
        let mut p = Particles::new();
        assert!(p.is_empty());
        p.spark(0.5, 1.0, 12, 2);
        assert_eq!(p.items().len(), 12);
        for item in p.items() {
            assert!((0.0..=1.0).contains(&item.x));
            assert!((0.0..=1.0).contains(&item.y));
            assert!((0.0..=1.0).contains(&item.life));
            assert_eq!(item.tone, 2);
        }
        // Hacia arriba: la velocidad inicial es negativa en y.
        assert!(p.items().iter().all(|i| i.vy < 0.0));
    }

    #[test]
    fn burst_it_out_and_never_exceeds_the_cap() {
        let mut p = Particles::new();
        // Tres explosiones seguidas pasan del techo: se tira lo más viejo y el
        // `Vec` no crece sin freno.
        for _ in 0..3 {
            p.burst(0.5, 0.5, 255, 9);
        }
        // `tone` se recorta al catálogo del render y el techo de memoria aguanta.
        assert_eq!(p.items().len(), MAX_PARTICLES);
        assert!(p.items().iter().all(|i| i.tone < TONES));
        p.clear();
        assert!(p.is_empty());
    }

    #[test]
    fn particles_fall_and_die() {
        let mut p = Particles::new();
        p.spark(0.5, 0.5, 8, 1);
        let start_y: f32 = p.items().iter().map(|i| i.y).sum();
        // Primero suben...
        for _ in 0..6 {
            p.step(1.0 / 60.0);
        }
        let up_y: f32 = p.items().iter().map(|i| i.y).sum();
        assert!(up_y < start_y);
        // ...y la gravedad acaba con todas.
        for _ in 0..120 {
            p.step(1.0 / 60.0);
        }
        assert!(p.is_empty());
        // Con `dt` inválido no se cuelga ni explota.
        p.step(0.0);
        p.step(f32::NAN);
        assert!(p.is_empty());
    }

    #[test]
    fn default_matches_new() {
        let a = Particles::default();
        let b = Particles::new();
        assert!(a.is_empty() && b.is_empty());
        assert_eq!(a.items().len(), b.items().len());
    }
}
