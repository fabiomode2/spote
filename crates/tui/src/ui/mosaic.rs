//! Fondo de portada en mosaico.
//!
//! Se pinta antes que cualquier panel y se compone con alfa sobre la celda:
//! así el mosaico sigue viéndose a través de la UI, de la franja de efectos y
//! de los paneles translúcidos. La baldosa se cachea en el propio `CoverArt`
//! del modo elegido; el frame solo hace lookup y mezcla lineal.

use super::*;

pub(super) fn draw(app: &mut App, buf: &mut Buffer, area: Rect, pal: &Palette) {
    // Antes se clonaba el `FxCfg` entero (una docena de `String`) una vez por
    // frame. Solo se leen estos campos; los dos textos se copian porque el
    // préstamo choca con las mutaciones de `app` de más abajo.
    let (motion_cfg, tile_cfg, auto_on, speed_cfg, beat_on, opacity_cfg) = {
        let fx = &app.cfg.ui.fx;
        if fx.backdrop == "off" || fx.backdrop == "gradient" {
            return;
        }
        (
            fx.mosaic_motion.clone(),
            fx.mosaic_tile.clone(),
            fx.mosaic_auto,
            fx.mosaic_speed,
            fx.mosaic_beat,
            fx.mosaic_opacity,
        )
    };
    let opacity = (opacity_cfg.clamp(5, 50) as f32 / 100.0).clamp(0.05, 0.50);
    if app.art_size_hint.0 < 4 || app.art_size_hint.1 < 2 {
        // En vistas sin portada grande (biblioteca, ajustes) el mosaico pide
        // su propia miniatura; no debe depender de que otra vista la pida.
        app.set_art_size_hint(48, 24);
    }
    app.ensure_art();
    app.ensure_ambient_art();
    let Some(art) = app.ambient_art.as_ref().or(app.art.as_ref()) else {
        return;
    };
    if art.is_empty() || art.w == 0 || art.h == 0 {
        return;
    }
    let area_buf = *buf.area();
    let clip = area.intersection(area_buf);
    if clip.width == 0 || clip.height == 0 {
        return;
    }

    let motion = motion_cfg.as_str();
    let auto = auto_on && motion == "auto";
    let energy = ((app.song_intensity * 0.72 + app.audio.bass * 0.28).clamp(0.0, 1.0)
        * 10.0)
        .round()
        / 10.0;
    // Auto: deriva en calma, filas/columnas al subir y diagonal en el drop.
    let motion = if auto {
        if energy > 0.62 || app.audio.kick_pulse > 0.78 {
            "diagonal"
        } else if energy > 0.28 {
            "rows"
        } else {
            "drift"
        }
    } else {
        motion
    };

    let speed =
        speed_cfg.clamp(1, 10) as f32 * 0.11 * if auto { 1.0 + energy * 1.8 } else { 1.0 };
    // 30 fps: el mosaico cambia todas las celdas; 60 fps solo hace que la
    // terminal no pueda seguir el ritmo.
    let step = 1.0 / 30.0;
    let t = ((app.mosaic_time / step).floor() * step) * speed;

    // Salto al bombo con histéresis: solo en el ataque, no durante todo el
    // pulso. Evita el parpadeo cuando el valor oscila alrededor del umbral.
    let kick = app.audio.kick_pulse;
    if beat_on {
        if kick > 0.70 && !app.mosaic_beat_hit {
            app.mosaic_beat_hit = true;
            app.mosaic_beat_env = 1.0;
        } else if kick < 0.35 {
            app.mosaic_beat_hit = false;
        }
    } else {
        app.mosaic_beat_hit = false;
        app.mosaic_beat_env = 0.0;
    }
    // El pulso del bombo se calculaba y no lo leía nadie: el mosaico se movía
    // igual con la canción en silencio. Ahora el golpe se ve en tres capas que
    // se suman: brillo/opacidad y color (el fondo se enciende), empuje de una
    // o dos celdas que crece hacia los bordes (ola desde el centro) y
    // contramarcha por filas con la caja.
    let beat = app.mosaic_beat_env;
    let snare = if beat_on { app.audio.snare_pulse } else { 0.0 };
    let hat = if beat_on { app.audio.hat_pulse } else { 0.0 };
    // Los desplazamientos se miden en celdas y se pasan a fracción de baldosa
    // con el tamaño real: en fracción fija, una baldosa ancha movía la imagen
    // tres columnas de golpe.
    let shove_cells = beat;
    let snare_cells = snare * 0.7;
    let hat_cells = hat * 0.45;

    let tile_h = match tile_cfg.as_str() {
        "small" => clip.height as f32 / 6.0,
        "large" => clip.height as f32 / 3.0,
        _ => clip.height as f32 / 4.5,
    }
    .clamp(4.0, 16.0);
    let tile_w = tile_h * 2.0;

    let cx = clip.x as f32 + clip.width as f32 / 2.0;
    let cy = clip.y as f32 + clip.height as f32 / 2.0;
    let half_h = (clip.height as f32 / 2.0).max(1.0);
    let angle = if motion == "rotate" {
        0.02 + t * 0.05
    } else {
        0.0
    };
    let (sin, cos) = angle.sin_cos();
    // Opacidad y tinte suben con el golpe: el fondo se enciende a tempo aunque
    // el ajuste de opacidad esté bajo. El pulso es corto y suave (un 35 %): con
    // más se veía como un estrobo, no como música.
    let alpha = (opacity * (1.0 + beat * 0.35)).clamp(0.05, 0.55);
    let tint = 0.18 + beat * 0.15;
    let width = area_buf.width as usize;
    let tinted_primary = pal.primary;

    for y in clip.y..clip.y + clip.height {
        let start = (y - area_buf.y) as usize * width + (clip.x - area_buf.x) as usize;
        for (offset, cell) in buf.content[start..start + clip.width as usize]
            .iter_mut()
            .enumerate()
        {
            let x = clip.x + offset as u16;
            let mut gx = x as f32;
            let mut gy = y as f32;
            if angle != 0.0 {
                let dx = gx - cx;
                let dy = gy - cy;
                gx = cx + dx * cos - dy * sin;
                gy = cy + dx * sin + dy * cos;
            }
            let mut u = gx / tile_w;
            let mut v = gy / tile_h;
            let row = (gy / tile_h).floor() as i32;
            let column = (gx / tile_w).floor() as i32;
            match motion {
                "rows" => {
                    u += t
                        * (0.45 + (row.rem_euclid(3) as f32) * 0.35)
                        * if row.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
                    v += t * 0.08;
                }
                "columns" => {
                    v += t
                        * (0.45 + (column.rem_euclid(3) as f32) * 0.30)
                        * if column.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
                    u += t * 0.06;
                }
                "diagonal" => {
                    u += t
                        * (0.55 + (row.rem_euclid(3) as f32) * 0.20)
                        * if row.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
                    v += t
                        * (0.38 + (column.rem_euclid(3) as f32) * 0.16)
                        * if column.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
                }
                "rotate" => {
                    u += t * 0.10;
                    v += t * 0.06;
                }
                _ => {
                    u += t * 0.34;
                    v += t * 0.13;
                }
            }
            // Empuje del bombo: nulo en el centro y creciente hacia los
            // bordes (>1 celda arriba y abajo, menos de una en el centro), así
            // el golpe se lee como una ola y no como un salto.
            let edge = ((gy - cy).abs() / half_h).clamp(0.0, 1.0);
            u += shove_cells * (0.35 + edge * 1.4) / tile_w;
            u += snare_cells / tile_w * if row.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
            v += hat_cells / tile_h * if column.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
            let sx = ((u.rem_euclid(1.0)) * art.w as f32) as u16;
            let sy = ((v.rem_euclid(1.0)) * art.h as f32) as u16;
            let Some(src) = art.cell(
                sx.min(art.w.saturating_sub(1)),
                sy.min(art.h.saturating_sub(1)),
            ) else {
                continue;
            };
            let under = match cell.bg {
                Color::Rgb(r, g, b) => (r, g, b),
                _ => pal.bg_deep,
            };
            // `half`/`plain` llevan dos colores por celda. El mosaico usa
            // ambos: el half-block de arriba y el de abajo. `dither`/`braille`
            // usan su glifo y un color de tinta.
            let (ch, fg, bg) = if matches!(src.ch, '▀' | '▄') || src.bg.is_some() {
                (
                    '▀',
                    mix(src.fg, tinted_primary, tint),
                    mix(src.bg.unwrap_or(src.fg), tinted_primary, tint),
                )
            } else {
                (src.ch, mix(src.fg, tinted_primary, tint), under)
            };
            // Además de la opacidad, el color se levanta en el golpe: es lo
            // que hace que el pulso se lea como un destello y no como un
            // cambio de transparencia.
            let lift = 1.0 + beat * 0.12;
            let fg = mix(under, scale(fg, lift), alpha);
            let bg = mix(under, scale(bg, lift), alpha);
            let mut glyph = [0u8; 4];
            cell.set_symbol(ch.encode_utf8(&mut glyph));
            cell.set_fg(color(fg));
            cell.set_bg(color(bg));
        }
    }
}
