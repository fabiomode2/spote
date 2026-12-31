//! Render del modo ritmo. Toda escritura pasa por `put`: el release usa
//! `panic = abort` y una celda fuera de área no debe tumbar la partida.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};

use spote_core::artwork::{CoverArt, Palette, Rgb};
use spote_core::audio_map::SongSectionKind;
use spote_core::lyrics::{LyricLine, LyricsDoc};
use spote_core::util::{hsv_to_rgb, luma, mix, mix_oklab, rgb_to_hsv};

use crate::app::App;

use super::note::{Judgement, Note, NoteKind};
use super::{KeysMenu, Phase};

const APPROACH_MS: f64 = 2_200.0;
const WHITE: Rgb = (255, 255, 255);
const GOLD: Rgb = (255, 196, 64);
/// Ancho del highway en el horizonte respecto al ancho inferior.
const HORIZON_RATIO: f32 = 0.52;
/// Exponente de la curva de perspectiva: >1 acelera la aproximación.
const PERSPECTIVE_POW: f32 = 1.55;

#[derive(Debug, Clone, Copy)]
struct Layout {
    area: Rect,
    field: Rect,
    eq_left: Rect,
    eq_right: Rect,
    hit_y: u16,
    header: u16,
    compact: bool,
}

impl Layout {
    fn compute(app: &App, area: Rect) -> Self {
        let compact = area.width < 64 || area.height < 18;
        let lanes = app.game.params().lanes;
        // Fila extra para los medidores: con la vida apagada FEVER ocupa todo
        // el ancho, así que el header no depende de `health`.
        let header = if area.height >= 16 { 4 } else { 3 };
        let footer = 3;
        let field_y = area.y.saturating_add(header);
        let field_h = area.height.saturating_sub(header.saturating_add(footer));
        let rail: u16 = 1;
        let reserved = rail
            .saturating_mul(2)
            .saturating_add(if compact { 0 } else { 4 });
        let available = area.width.saturating_sub(reserved).max(1);
        let desired = u16::from(lanes)
            .saturating_mul(if compact { 6 } else { 12 })
            .max(1);
        let field_w = available.min(desired);
        let field_x = area
            .x
            .saturating_add(area.width.saturating_sub(field_w) / 2);
        let field = Rect::new(field_x, field_y, field_w, field_h);
        let left_x = field_x.saturating_sub(rail.saturating_add(1));
        let right_x = field_x
            .saturating_add(field_w)
            .saturating_add(1)
            .min(area.x.saturating_add(area.width.saturating_sub(rail)));
        let hit_y = field_y.saturating_add(field_h.saturating_mul(3) / 4);
        Self {
            area,
            field,
            eq_left: Rect::new(left_x, field_y, rail, field_h),
            eq_right: Rect::new(right_x, field_y, rail, field_h),
            hit_y,
            header,
            compact,
        }
    }

    /// Desplaza la capa del highway sin salir del cuerpo jugable. Los
    /// delimitadores se recalculan con el desplazamiento real (que puede ser
    /// menor en los bordes), no con el impulso solicitado.
    fn shaken(mut self, area: Rect, dx: i32, dy: i32) -> Self {
        let body = Rect::new(
            area.x,
            area.y.saturating_add(self.header),
            area.width,
            area.height.saturating_sub(self.header),
        );
        let previous = self.field;
        self.field = shifted_rect(previous, dx, dy, body);
        let actual_dx = self.field.x as i32 - previous.x as i32;
        let actual_dy = self.field.y as i32 - previous.y as i32;
        self.eq_left = shifted_rect(self.eq_left, actual_dx, actual_dy, body);
        self.eq_right = shifted_rect(self.eq_right, actual_dx, actual_dy, body);
        self.hit_y = shifted_coord(self.hit_y, actual_dy, body.y, body.height, 1);
        self
    }
}

fn shifted_coord(value: u16, delta: i32, start: u16, extent: u16, size: u16) -> u16 {
    let max = start.saturating_add(extent.saturating_sub(size)) as i32;
    (value as i32 + delta).clamp(start as i32, max.max(start as i32)) as u16
}

fn shifted_rect(rect: Rect, dx: i32, dy: i32, bounds: Rect) -> Rect {
    Rect::new(
        shifted_coord(rect.x, dx, bounds.x, bounds.width, rect.width),
        shifted_coord(rect.y, dy, bounds.y, bounds.height, rect.height),
        rect.width,
        rect.height,
    )
}

struct Context<'a> {
    app: &'a App,
    pal: Palette,
    layout: Layout,
    now: f64,
    colors: [Rgb; 6],
}

impl<'a> Context<'a> {
    fn new(app: &'a App, area: Rect) -> Self {
        let pal = *app.palette.current();
        let (dx, dy) = app.game.shake_offset();
        let layout = Layout::compute(app, area).shaken(area, i32::from(dx), i32::from(dy));
        Self {
            app,
            pal,
            layout,
            now: app.game.clock.now_ms(),
            colors: lane_colors(&pal),
        }
    }
}

struct Subcells {
    rect: Rect,
    width: usize,
    height: usize,
    bg: Rgb,
    pixels: Vec<Rgb>,
}

impl Subcells {
    fn new(rect: Rect, bg: Rgb) -> Self {
        let width = rect.width as usize;
        let height = (rect.height as usize).saturating_mul(2);
        Self {
            rect,
            width,
            height,
            bg,
            pixels: vec![bg; width.saturating_mul(height)],
        }
    }

    fn set(&mut self, x: i32, y: i32, color: Rgb) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let index = (y as usize)
            .saturating_mul(self.width)
            .saturating_add(x as usize);
        if let Some(pixel) = self.pixels.get_mut(index) {
            *pixel = color;
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let index = (y as usize)
            .saturating_mul(self.width)
            .saturating_add(x as usize);
        if let Some(pixel) = self.pixels.get_mut(index) {
            *pixel = mix(*pixel, color, alpha.clamp(0.0, 1.0));
        }
    }

    fn paint(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb, alpha: f32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.width as i32);
        let y1 = y.saturating_add(h).min(self.height as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend(px, py, color, alpha);
            }
        }
    }

    fn blit(&self, buf: &mut Buffer, area: Rect) {
        for row in 0..self.rect.height as usize {
            let y = self.rect.y.saturating_add(row as u16);
            for column in 0..self.rect.width as usize {
                let x = self.rect.x.saturating_add(column as u16);
                let top = self
                    .pixels
                    .get(
                        row.saturating_mul(2)
                            .saturating_mul(self.width)
                            .saturating_add(column),
                    )
                    .copied()
                    .unwrap_or(self.bg);
                let bottom = self
                    .pixels
                    .get(
                        row.saturating_mul(2)
                            .saturating_add(1)
                            .saturating_mul(self.width)
                            .saturating_add(column),
                    )
                    .copied()
                    .unwrap_or(self.bg);
                let (symbol, fg, bg) = if top == bottom {
                    ("█", top, bottom)
                } else if luma(top) >= luma(bottom) {
                    ("▀", top, bottom)
                } else {
                    ("▄", bottom, top)
                };
                put(
                    buf,
                    area,
                    x,
                    y,
                    symbol,
                    Style::default().fg(color(fg)).bg(color(bg)),
                );
            }
        }
    }
}

pub fn draw(app: &App, buf: &mut Buffer, area: Rect) {
    let area = area.intersection(*buf.area());
    let pal = *app.palette.current();
    if area.width < 24 || area.height < 10 {
        fill_rect(buf, area, area, pal.bg_deep);
        let y = area.y.saturating_add(area.height / 2);
        text_center(
            buf,
            area,
            area,
            y,
            "spote ritmo · mínimo 24×10",
            Style::default().fg(color(pal.muted)),
        );
        return;
    }
    if !app.game.is_active() {
        return;
    }

    let ctx = Context::new(app, area);
    draw_background(buf, &ctx);

    let mut sub = Subcells::new(ctx.layout.field, ctx.pal.bg_deep);
    paint_highway(&mut sub, &ctx);
    let from = ctx.now - 500.0;
    let to = ctx.now + APPROACH_MS + 400.0;
    let notes = ctx.app.game.state.visible(from, to);
    draw_hold_beams(&mut sub, &ctx, notes);
    draw_notes(&mut sub, &ctx, notes);
    draw_hit_line(&mut sub, &ctx);
    sub.blit(buf, area);

    draw_cover_backdrop(buf, &ctx);
    draw_highway_edges(buf, &ctx);
    draw_eq_rail(buf, &ctx, ctx.layout.eq_left, false);
    draw_eq_rail(buf, &ctx, ctx.layout.eq_right, true);
    draw_cover_card(buf, &ctx);
    draw_lyrics_display(buf, &ctx);
    draw_receptor_pads(buf, &ctx);
    draw_timing_bar(buf, &ctx);
    draw_particles(buf, &ctx);
    draw_popups(buf, &ctx);
    draw_banner(buf, &ctx);
    draw_hud(buf, &ctx);
    draw_footer(buf, &ctx);

    match ctx.app.game.phase() {
        Phase::Paused => draw_pause(buf, &ctx),
        Phase::Results => draw_results(buf, &ctx),
        Phase::Idle | Phase::Playing => {}
    }

    if let Some(menu) = ctx.app.game.keys_menu() {
        draw_keys_menu(buf, &ctx, menu);
    }
}

/// Única primitiva que toca una celda.
fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, symbol: &str, style: Style) {
    if !area.contains(Position::from((x, y))) {
        return;
    }
    if let Some(cell) = buf.cell_mut((x, y)) {
        cell.set_symbol(symbol);
        cell.set_style(style);
        cell.modifier = style.add_modifier;
    }
}

// ------------------------------------------------------------ perspectiva 3D

/// Profundidad `s` (0 = horizonte, 1 = línea de golpe) para una nota en `ms`.
fn depth_at(ctx: &Context<'_>, ms: f64) -> f32 {
    let dt_ms = ms - ctx.now;
    if dt_ms <= 0.0 {
        return 1.0;
    }
    let linear = (1.0 - dt_ms / APPROACH_MS).clamp(0.0, 1.0) as f32;
    linear.powf(PERSPECTIVE_POW)
}

/// `(left_x, width)` del highway en profundidad `s`, en coordenadas relativas
/// al field (0 = borde izquierdo del field).
fn highway_row_span(field: Rect, s: f32) -> (f32, f32) {
    let s = s.clamp(0.0, 1.0);
    let bottom_w = field.width as f32;
    let top_w = bottom_w * HORIZON_RATIO;
    let w = top_w + (bottom_w - top_w) * s;
    let cx = bottom_w / 2.0;
    (cx - w / 2.0, w)
}

/// `(x0, x1)` del carril `lane` en profundidad `s`, relativo al field.
fn lane_span_at(field: Rect, lanes: u8, lane: u8, s: f32) -> (f32, f32) {
    let lanes = lanes.max(1) as f32;
    let lane = (lane as f32).clamp(0.0, lanes - 1.0);
    let (left, width) = highway_row_span(field, s);
    let lane_w = width / lanes;
    let x0 = left + lane * lane_w;
    (x0, x0 + lane_w)
}

/// Centro del carril en profundidad `s`, relativo al field.
fn lane_center_at(field: Rect, lanes: u8, lane: u8, s: f32) -> f32 {
    let (x0, x1) = lane_span_at(field, lanes, lane, s);
    (x0 + x1) / 2.0
}

/// Fila de subcelda para una profundidad `s` (0 = arriba del field).
fn subcell_y_at(ctx: &Context<'_>, s: f32) -> f32 {
    let hit = hit_subcell(ctx);
    s.clamp(0.0, 1.0) * hit
}

fn hit_subcell(ctx: &Context<'_>) -> f32 {
    ctx.layout.hit_y.saturating_sub(ctx.layout.field.y) as f32 * 2.0 + 1.0
}

// ---------------------------------------------------------------- highway

/// Pinta el highway en perspectiva: superficie en trapezoide, bordes
/// luminosos, divisores de carril y líneas de beat que se accelerate hacia
/// la línea de golpe.
fn paint_highway(sub: &mut Subcells, ctx: &Context<'_>) {
    let game = &ctx.app.game;
    let lanes = game.params().lanes.max(1);
    let field = ctx.layout.field;
    let hit = hit_subcell(ctx);
    let fever = if game.state.fever_active() {
        game.state.fever()
    } else {
        0.0
    };

    // Superficie del road: degrada de oscuro (horizonte) a algo más claro
    // (cerca del jugador), con tinte de carril muy sutil.
    for y in 0..sub.height as i32 {
        let s = if hit > 0.0 {
            (y as f32 / hit).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (left, width) = highway_row_span(field, s);
        let x0 = left as i32;
        let x1 = (left + width) as i32;
        let near_hit = (1.0 - (1.0 - s).abs()).max(0.0);
        for x in x0..x1 {
            let lane = (((x as f32 - left) / width.max(1.0)) * lanes as f32) as usize;
            let lane_color = ctx
                .colors
                .get(lane.min(5))
                .copied()
                .unwrap_or(ctx.pal.primary);
            let mut bg = mix_oklab(ctx.pal.bg_deep, ctx.pal.surface, 0.10 + s * 0.30);
            bg = mix(bg, lane_color, 0.02 + near_hit * 0.04);
            bg = mix(bg, ctx.pal.accent, fever * (0.03 + near_hit * 0.08));
            sub.set(x, y, bg);
        }
    }

    // Líneas de beat: barras horizontales que cruzan el trapezoide y se
    // accelerate al acercarse a la línea de golpe.
    let grid = game.grid();
    if grid.bpm.is_finite() && grid.beat_ms() > 1.0 {
        let first = grid.beat_at(ctx.now - 500.0).floor() as i64;
        let last = grid.beat_at(ctx.now + APPROACH_MS).ceil() as i64;
        for beat in first..=last {
            if beat.saturating_sub(first) > 64 {
                break;
            }
            let ms = grid.snap(beat as f64);
            let s = depth_at(ctx, ms);
            if s <= 0.0 || s > 1.0 {
                continue;
            }
            let y = subcell_y_at(ctx, s) as i32;
            let (left, width) = highway_row_span(field, s);
            let bar = beat % 4 == 0;
            let alpha = if bar { 0.22 } else { 0.08 } * (0.3 + s * 0.7);
            sub.paint(
                left as i32,
                y,
                width as i32,
                1,
                if bar {
                    ctx.pal.border
                } else {
                    ctx.pal.border_dim
                },
                alpha,
            );
        }
    }

    // Divisores de carril: líneas tenuess que siguen la perspectiva.
    for lane in 1..lanes {
        for y in 0..hit as i32 {
            let s = if hit > 0.0 { y as f32 / hit } else { 0.0 };
            let (lx, _) = lane_span_at(field, lanes, lane, s);
            let tint = ctx
                .colors
                .get((lane as usize).min(5))
                .copied()
                .unwrap_or(ctx.pal.border);
            let fg = mix(ctx.pal.bg_deep, tint, 0.18 + s * 0.12);
            sub.blend(lx as i32, y, fg, 0.5);
        }
    }
}

/// Dibuja los bordes angulados del highway sobre el buffer (caracteres
/// `/` y `\` que siguen la pendiente del trapezoide).
fn draw_highway_edges(buf: &mut Buffer, ctx: &Context<'_>) {
    let field = ctx.layout.field;
    let hit = hit_subcell(ctx);
    if hit <= 0.0 {
        return;
    }
    let fever = ctx.app.game.state.fever_active();
    for row in 0..field.height {
        let y = field.y.saturating_add(row);
        let s = (row as f32 * 2.0 / hit).clamp(0.0, 1.0);
        let (left, width) = highway_row_span(field, s);
        let lx = field.x as f32 + left;
        let rx = field.x as f32 + left + width;
        let tint = mix(
            ctx.pal.border_dim,
            ctx.pal.accent,
            if fever { 0.7 } else { 0.25 },
        );
        // Pendiente: ¿el borde se mueve hacia fuera o hacia dentro?
        let (nl, _) = highway_row_span(field, (s + 0.05).clamp(0.0, 1.0));
        let slope_left = nl - left;
        let left_char = if slope_left < -0.1 {
            "/"
        } else if slope_left > 0.1 {
            "\\"
        } else {
            "│"
        };
        let right_char = if slope_left < -0.1 {
            "\\"
        } else if slope_left > 0.1 {
            "/"
        } else {
            "│"
        };
        put(
            buf,
            ctx.layout.area,
            lx as u16,
            y,
            left_char,
            Style::default().fg(color(tint)),
        );
        put(
            buf,
            ctx.layout.area,
            rx as u16,
            y,
            right_char,
            Style::default().fg(color(tint)),
        );
    }
}

// ------------------------------------------------------------------ notas

fn draw_notes(sub: &mut Subcells, ctx: &Context<'_>, notes: &[Note]) {
    for note in notes {
        let s = depth_at(ctx, note.at_ms);
        if s <= 0.0 || s > 1.15 {
            continue;
        }
        let y = subcell_y_at(ctx, s);
        if note.kind == NoteKind::Burst {
            draw_burst(sub, ctx, note, s, y);
        } else {
            draw_tile(sub, ctx, note, s, y);
        }
    }
}

/// Altura del tile en subceldas según la profundidad: 2 cerca del horizonte,
/// hasta 6 (3 filas de terminal) en la línea de golpe.
fn tile_height(s: f32) -> i32 {
    (2.0 + s.clamp(0.0, 1.0) * 4.0).round() as i32
}

fn draw_tile(sub: &mut Subcells, ctx: &Context<'_>, note: &Note, s: f32, y: f32) {
    let lanes = ctx.app.game.params().lanes.max(1);
    let field = ctx.layout.field;
    let (x0, x1) = lane_span_at(field, lanes, note.lane, s);
    let height = tile_height(s);
    let margin = if (x1 - x0) > 4.0 { 1.0 } else { 0.0 };
    let width = ((x1 - x0) - margin * 2.0).max(1.0) as i32;
    let px = (x0 + margin) as i32;
    let py = y as i32 - height / 2;
    let base = note_color(ctx, note);
    let proximity = s.clamp(0.0, 1.0);

    // Glow de proximidad
    sub.paint(
        px - 1,
        py - 1,
        width + 2,
        height + 2,
        base,
        0.08 + proximity * 0.12,
    );
    // Fill sólido
    let fill = mix(base, WHITE, proximity * 0.15);
    sub.paint(px, py, width, height, fill, 0.96);
    // Brillo superior (glossy top edge)
    sub.paint(px, py, width, 1, mix(base, WHITE, 0.78), 0.95);
    // Specular bar izquierda-centro
    if width >= 3 {
        sub.paint(px + width / 3, py, 1, height, mix(base, WHITE, 0.55), 0.8);
    }
    // Bevel inferior oscuro
    sub.paint(
        px,
        py + height - 1,
        width,
        1,
        mix(base, ctx.pal.bg_deep, 0.55),
        0.9,
    );
    if note.kind.is_hold() {
        // La cabeza también se distingue del tap: cap inferior brillante y
        // nervio central que continua visualmente la cinta.
        sub.paint(px, py + height - 1, width, 1, mix(base, WHITE, 0.85), 0.98);
        sub.paint(px + width / 2, py, 1, height, mix(base, WHITE, 0.70), 0.90);
    }
    if note.fever {
        sub.paint(px - 1, py - 1, width + 2, height + 2, GOLD, 0.22);
        sub.paint(px + width / 2, py, 1, height, WHITE, 0.95);
    }
}

fn draw_burst(sub: &mut Subcells, ctx: &Context<'_>, note: &Note, s: f32, y: f32) {
    let lanes = ctx.app.game.params().lanes.max(1);
    let field = ctx.layout.field;
    let (x0, x1) = lane_span_at(field, lanes, note.lane, s);
    let height = tile_height(s);
    let margin = if (x1 - x0) > 4.0 { 1.0 } else { 0.0 };
    let width = ((x1 - x0) - margin * 2.0).max(1.0) as i32;
    let px = (x0 + margin) as i32;
    let py = y as i32 - height / 2;
    let base = note_color(ctx, note);

    // Tile chunky con chevron » en el centro
    sub.paint(px, py, width, height, base, 0.95);
    sub.paint(px, py, width, 1, mix(base, WHITE, 0.78), 0.95);
    sub.paint(
        px,
        py + height - 1,
        width,
        1,
        mix(base, ctx.pal.bg_deep, 0.55),
        0.9,
    );
    // Chevron highlight
    let cx = px + width / 2;
    let cy = py + height / 2;
    sub.paint(cx - 1, cy, 3, 1, mix(base, WHITE, 0.9), 0.95);
    if note.fever {
        sub.paint(px - 1, py - 1, width + 2, height + 2, GOLD, 0.25);
    }
}

/// Colas de hold: cintas luminosas en perspectiva. La cola (`end_ms`) está
/// más lejos que la cabeza, por lo que su profundidad es menor y se pinta
/// desde arriba hacia la línea de golpe.
fn draw_hold_beams(sub: &mut Subcells, ctx: &Context<'_>, notes: &[Note]) {
    for note in notes.iter().filter(|note| note.kind.is_hold()) {
        draw_hold_beam(
            sub,
            ctx,
            note,
            depth_at(ctx, note.at_ms),
            depth_at(ctx, note.end_ms()),
            0.0,
        );
    }

    // Un hold ya pulsado sale de `visible`: pintar su cola restante y el
    // indicador de lock para que nunca desaparezca al mantener la tecla.
    for holding in ctx.app.game.state.holds() {
        draw_hold_beam(
            sub,
            ctx,
            &holding.note,
            1.0,
            depth_at(ctx, holding.note.end_ms()),
            holding.progress,
        );
        let lanes = ctx.app.game.params().lanes.max(1);
        let field = ctx.layout.field;
        let (x0, x1) = lane_span_at(field, lanes, holding.note.lane, 1.0);
        let cx = ((x0 + x1) / 2.0) as i32;
        let y = hit_subcell(ctx) as i32;
        let glow = mix(ctx.pal.text, WHITE, holding.progress);
        sub.paint(cx - 2, y - 2, 5, 4, glow, 0.35 + holding.progress * 0.45);
    }
}

fn draw_hold_beam(
    sub: &mut Subcells,
    ctx: &Context<'_>,
    note: &Note,
    s_head: f32,
    s_tail: f32,
    energy: f32,
) {
    let s_head = s_head.clamp(0.0, 1.0);
    let s_tail = s_tail.clamp(0.0, 1.0);
    if s_head <= 0.0 || s_tail >= s_head {
        return;
    }
    let y_head = subcell_y_at(ctx, s_head) as i32;
    let y_tail = subcell_y_at(ctx, s_tail) as i32;
    if y_head <= y_tail {
        return;
    }

    let lanes = ctx.app.game.params().lanes.max(1);
    let field = ctx.layout.field;
    let color = note_color(ctx, note);
    let core = mix(color, WHITE, 0.45);
    let energy = energy.clamp(0.0, 1.0);
    for y in y_tail..=y_head {
        let t = (y - y_tail) as f32 / (y_head - y_tail) as f32;
        let s_row = s_tail + (s_head - s_tail) * t;
        let (x0, x1) = lane_span_at(field, lanes, note.lane, s_row);
        let cx = (x0 + x1) / 2.0;
        let ribbon_w = ((x1 - x0) * 0.55).round().max(1.0) as i32;
        let rx = (cx - ribbon_w as f32 / 2.0).round() as i32;
        let inner_w = ribbon_w.saturating_sub(2).max(1);
        let inner_x = rx + (ribbon_w - inner_w) / 2;

        // Halo exterior, cuerpo del carril y núcleo casi blanco: a simple
        // vista una cola hold no se confunde con un tile tap.
        sub.paint(rx - 1, y, ribbon_w + 2, 1, color, 0.12 + energy * 0.10);
        sub.paint(rx, y, ribbon_w, 1, color, 0.64 + energy * 0.18);
        sub.paint(inner_x, y, inner_w, 1, core, 0.88 + energy * 0.10);
        sub.paint(rx, y, 1, 1, mix(color, WHITE, 0.28), 0.96);
        sub.paint(rx + ribbon_w - 1, y, 1, 1, mix(color, WHITE, 0.28), 0.96);
    }

    // Cap nítido en el extremo lejano (`end_ms`).
    let (x0, x1) = lane_span_at(field, lanes, note.lane, s_tail);
    let cx = (x0 + x1) / 2.0;
    let cap_w = ((x1 - x0) * 0.55).round().max(1.0) as i32;
    let cap_x = (cx - cap_w as f32 / 2.0).round() as i32;
    sub.paint(cap_x - 1, y_tail - 1, cap_w + 2, 1, color, 0.22);
    sub.paint(cap_x, y_tail, cap_w, 1, mix(color, WHITE, 0.82), 0.98);
}

fn draw_hit_line(sub: &mut Subcells, ctx: &Context<'_>) {
    let game = &ctx.app.game;
    let lanes = game.params().lanes.max(1);
    let field = ctx.layout.field;
    let hit = hit_subcell(ctx) as i32;
    let pulse = game.pulse;

    // Línea base del hit
    let (left, width) = highway_row_span(field, 1.0);
    sub.paint(
        left as i32,
        hit,
        width as i32,
        1,
        ctx.pal.text,
        0.25 + pulse * 0.20,
    );

    // Onda de impacto: el pulso abre un halo hacia fuera y deja el centro
    // casi blanco durante unos pocos frames.
    let wave = game.hit_wave();
    if wave > 0.05 {
        let wave_color = mix(ctx.pal.accent, WHITE, wave * 0.65);
        for (offset, alpha) in [(-2, 0.08), (-1, 0.16), (0, 0.42), (1, 0.16), (2, 0.08)] {
            sub.paint(
                left as i32 - 1,
                hit + offset,
                width as i32 + 2,
                1,
                wave_color,
                alpha * wave,
            );
        }
        sub.paint(
            left as i32,
            hit,
            width as i32,
            1,
            mix(ctx.pal.text, WHITE, wave),
            0.35 + wave * 0.60,
        );
    }

    // Glow por carril en la línea de golpe
    for lane in 0..lanes {
        let (x0, x1) = lane_span_at(field, lanes, lane, 1.0);
        let flash = game.flash.get(lane as usize).copied().unwrap_or(0.0);
        let base = ctx
            .colors
            .get(lane as usize)
            .copied()
            .unwrap_or(ctx.pal.primary);
        let glow_h = (3.0 + flash * 6.0 + pulse * 2.0) as i32;
        sub.paint(
            x0 as i32,
            hit - glow_h,
            (x1 - x0) as i32,
            glow_h,
            base,
            0.04 + flash * 0.18 + pulse * 0.05,
        );
    }
}

// ---------------------------------------------------------- receptor pads

/// Pads tipo piano en la parte inferior del highway, con la letra de la tecla
/// de cada carril. Se hunden 1 subcelda al acertar y parpadean en rojo al
/// fallar en vacío.
fn draw_receptor_pads(buf: &mut Buffer, ctx: &Context<'_>) {
    let field = ctx.layout.field;
    let lanes = ctx.app.game.params().lanes.max(1);
    let keys = ctx.app.game.active_lane_keys();
    let error_flash = ctx.app.game.state.error_flash();
    let hit_y = ctx.layout.hit_y;
    let pad_y = hit_y.saturating_add(1);
    if pad_y >= ctx.layout.area.y + ctx.layout.area.height {
        return;
    }

    for lane in 0..lanes {
        let (x0, x1) = lane_span_at(field, lanes, lane, 1.0);
        let cx = field.x as f32 + (x0 + x1) / 2.0;
        let flash = ctx
            .app
            .game
            .flash
            .get(lane as usize)
            .copied()
            .unwrap_or(0.0);
        let error = error_flash.get(lane as usize).copied().unwrap_or(0.0);
        let base = ctx
            .colors
            .get(lane as usize)
            .copied()
            .unwrap_or(ctx.pal.primary);

        let (bg, fg, label_y_offset) = if error > 0.0 {
            (mix(ctx.pal.error, ctx.pal.bg_deep, 0.3), WHITE, 0)
        } else if flash > 0.0 {
            (
                mix(base, WHITE, 0.55 + flash * 0.35),
                ctx.pal.bg_deep,
                1, // hundido 1 fila
            )
        } else {
            (mix(base, ctx.pal.bg_deep, 0.55), mix(base, WHITE, 0.3), 0)
        };

        let key_label = keys
            .get(lane as usize)
            .map(|k| (char::from(*k).to_ascii_uppercase()).to_string())
            .unwrap_or_default();

        let pad_w = ((x1 - x0) as u16).saturating_sub(2).max(3);
        let pad_x = (cx as u16).saturating_sub(pad_w / 2);
        let label_y = pad_y.saturating_add(label_y_offset);

        // Marco del pad
        for col in 0..pad_w {
            let x = pad_x.saturating_add(col);
            put(
                buf,
                ctx.layout.area,
                x,
                pad_y,
                "▄",
                Style::default().fg(color(bg)).bg(color(ctx.pal.bg_deep)),
            );
            put(
                buf,
                ctx.layout.area,
                x,
                label_y,
                "█",
                Style::default().fg(color(bg)).bg(color(ctx.pal.bg_deep)),
            );
        }
        // Letra centrada
        if !key_label.is_empty() {
            text_center_at(
                buf,
                ctx.layout.area,
                Rect::new(pad_x, label_y, pad_w, 1),
                pad_x + pad_w / 2,
                label_y,
                &key_label,
                Style::default()
                    .fg(color(fg))
                    .bg(color(bg))
                    .add_modifier(Modifier::BOLD),
            );
        }
    }
}

/// Barra EARLY ◄───●───► LATE justo encima de la línea de golpe.
fn draw_timing_bar(buf: &mut Buffer, ctx: &Context<'_>) {
    let Some((offset_ms, life)) = ctx.app.game.last_timing else {
        return;
    };
    if life <= 0.0 {
        return;
    }
    let field = ctx.layout.field;
    let y = ctx.layout.hit_y.saturating_sub(1);
    let alpha = (life / 0.7).clamp(0.0, 1.0);
    let width = 21u16.min(field.width);
    let x = field.x + field.width.saturating_sub(width) / 2;

    // Normaliza offset a -125..+125 ms → 0..1 posición del marcador
    let pos = ((offset_ms / 125.0).clamp(-1.0, 1.0) + 1.0) / 2.0;
    let marker = (pos * (width.saturating_sub(7)) as f32) as u16;

    let dim = mix(ctx.pal.bg_deep, ctx.pal.muted, alpha * 0.7);
    let bright = mix(ctx.pal.bg_deep, ctx.pal.text, alpha);

    let label = "EARLY";
    text(
        buf,
        ctx.layout.area,
        x,
        y,
        5,
        label,
        Style::default().fg(color(dim)),
    );
    let bar_x = x + 6;
    let bar_w = width.saturating_sub(12);
    for i in 0..bar_w {
        let ch = if i == marker.min(bar_w.saturating_sub(1)) {
            "●"
        } else {
            "─"
        };
        put(
            buf,
            ctx.layout.area,
            bar_x + i,
            y,
            ch,
            Style::default().fg(color(if ch == "●" { bright } else { dim })),
        );
    }
    let late_x = bar_x + bar_w + 1;
    text(
        buf,
        ctx.layout.area,
        late_x,
        y,
        4,
        "LATE",
        Style::default().fg(color(dim)),
    );
}

// ------------------------------------------------------------------- EQ

/// Rails EQ de 1 columna: glow reactivo pegado a los bordes de la pantalla.
fn draw_eq_rail(buf: &mut Buffer, ctx: &Context<'_>, rect: Rect, right: bool) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    let band_base: usize = if right { 40 } else { 8 };
    for row in 0..rect.height {
        let t = row as f32 / rect.height.max(1) as f32;
        let band = (band_base as f32 + t * 20.0) as usize % 64;
        let level = ctx
            .app
            .audio
            .bands
            .get(band)
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        if level <= 0.02 {
            continue;
        }
        let base = if right {
            mix(ctx.pal.secondary, ctx.pal.accent, t)
        } else {
            mix(ctx.pal.primary, ctx.pal.secondary, t)
        };
        let ink = mix(ctx.pal.bg_deep, mix(base, WHITE, 0.3), level);
        let y = rect.y.saturating_add(rect.height.saturating_sub(1 + row));
        put(
            buf,
            ctx.layout.area,
            rect.x,
            y,
            "█",
            Style::default().fg(color(ink)),
        );
    }
}

// -------------------------------------------------------------- partículas

fn draw_particles(buf: &mut Buffer, ctx: &Context<'_>) {
    let field = ctx.layout.field;
    let glyphs = ["·", "✦", "*", "+", "✧"];
    for particle in ctx.app.game.particles.items() {
        if !particle.x.is_finite() || !particle.y.is_finite() || particle.life <= 0.0 {
            continue;
        }
        // Localizadas cerca del receptor: y normalizada 0..1 mapea a las
        // inmediaciones de la línea de golpe, no a todo el highway.
        let hit_ratio =
            ctx.layout.hit_y.saturating_sub(field.y) as f32 / field.height.max(1) as f32;
        let y_range = (1.0 - hit_ratio).max(0.15);
        let py = hit_ratio + particle.y.clamp(0.0, 1.0) * y_range * 0.3 - y_range * 0.15;
        let x = field.x.saturating_add(
            (particle.x.clamp(0.0, 1.0) * field.width.saturating_sub(1) as f32) as u16,
        );
        let y = field
            .y
            .saturating_add((py.clamp(0.0, 1.0) * field.height.saturating_sub(1) as f32) as u16);
        let tone = particle.tone as usize % glyphs.len();
        let base = if tone == 4 {
            GOLD
        } else {
            ctx.colors.get(tone).copied().unwrap_or(ctx.pal.primary)
        };
        let ink = mix(
            ctx.pal.bg_deep,
            mix(base, WHITE, 0.25),
            particle.life.clamp(0.0, 1.0),
        );
        let mut style = Style::default().fg(color(ink));
        if particle.life > 0.45 {
            style = style.add_modifier(Modifier::BOLD);
        }
        put(buf, ctx.layout.area, x, y, glyphs[tone], style);
    }
}

// ----------------------------------------------------------------- popups

fn draw_popups(buf: &mut Buffer, ctx: &Context<'_>) {
    let field = ctx.layout.field;
    let lanes = ctx.app.game.params().lanes.max(1);
    for popup in &ctx.app.game.popups {
        let (text_str, base) = match popup.judgement {
            Judgement::Perfect => ("✦ PERFECT", GOLD),
            Judgement::Great => ("✧ GREAT", ctx.pal.ok),
            Judgement::Good => ("· GOOD", ctx.pal.secondary),
            Judgement::Miss => ("✗ MISS", ctx.pal.error),
            Judgement::Empty => ("✗ EMPTY", ctx.pal.error),
        };
        // Posición fija justo encima del receptor, sin deriva.
        let y = ctx.layout.hit_y.saturating_sub(2);
        let s = 1.0;
        let center = field.x as f32 + lane_center_at(field, lanes, popup.lane, s);
        let ink = mix(ctx.pal.bg_deep, base, (popup.life / 0.85).clamp(0.0, 1.0));
        text_center_at(
            buf,
            ctx.layout.area,
            field,
            center as u16,
            y,
            text_str,
            Style::default().fg(color(ink)).add_modifier(Modifier::BOLD),
        );
    }
}

fn draw_banner(buf: &mut Buffer, ctx: &Context<'_>) {
    let field = ctx.layout.field;
    if field.height < 4 {
        return;
    }
    let game = &ctx.app.game;
    let persistent = game.state.fever_active().then_some(BannerView {
        text: "✦ FEVER",
        life: 1.0,
        fever: true,
    });
    let view = game
        .banner
        .as_ref()
        .map(|banner| BannerView {
            text: &banner.text,
            life: (banner.life / banner.max_life.max(0.001)).clamp(0.0, 1.0),
            fever: banner.fever,
        })
        .or(persistent);
    let Some(view) = view else { return };
    let width = char_width(view.text).saturating_add(4).min(field.width);
    let rect = centered_rect(field, width, 1);
    let y = field.y.saturating_add(1);
    let rect = Rect::new(rect.x, y, rect.width, 1);
    let accent = if view.fever { GOLD } else { ctx.pal.accent };
    let bg = mix(ctx.pal.bg_deep, accent, 0.16 + game.pulse * 0.12);
    fill_rect(buf, ctx.layout.area, rect, bg);
    text_center(
        buf,
        ctx.layout.area,
        rect,
        y,
        view.text,
        Style::default()
            .fg(color(mix(
                ctx.pal.bg_deep,
                mix(accent, WHITE, 0.35),
                view.life,
            )))
            .bg(color(bg))
            .add_modifier(Modifier::BOLD),
    );
}

#[derive(Clone, Copy)]
struct BannerView<'a> {
    text: &'a str,
    life: f32,
    fever: bool,
}

// -------------------------------------------------------------------- HUD

fn draw_hud(buf: &mut Buffer, ctx: &Context<'_>) {
    let area = ctx.layout.area;
    let game = &ctx.app.game;
    let stats = game.state.stats();
    let top = Rect::new(area.x, area.y, area.width, ctx.layout.header);
    let title = ctx
        .app
        .now
        .track
        .as_ref()
        .map(|track| {
            if track.artist.is_empty() {
                track.title.clone()
            } else {
                format!("{} · {}", track.title, track.artist)
            }
        })
        .unwrap_or_else(|| "DEMO · METRÓNOMO".to_string());
    let section = section_label(ctx);
    let section_w = char_width(section).saturating_add(4).min(area.width / 3);
    let title_w = area.width.saturating_sub(section_w.saturating_add(2));
    text(
        buf,
        area,
        area.x.saturating_add(1),
        area.y,
        title_w,
        &title,
        Style::default()
            .fg(color(ctx.pal.text))
            .add_modifier(Modifier::BOLD),
    );
    let badge = Rect::new(
        area.x
            .saturating_add(area.width.saturating_sub(section_w.saturating_add(1))),
        area.y,
        section_w,
        1,
    );
    let section_color = if section == "DROP" {
        GOLD
    } else {
        ctx.pal.accent
    };
    fill_rect(buf, area, badge, mix(ctx.pal.bg_deep, section_color, 0.18));
    text_center(
        buf,
        area,
        badge,
        badge.y,
        section,
        Style::default()
            .fg(color(section_color))
            .add_modifier(Modifier::BOLD),
    );

    let row1 = area.y.saturating_add(1);
    let score = if ctx.layout.compact {
        format!("SC {}", stats.score)
    } else {
        format!("SCORE {:07}", stats.score)
    };
    // combo_pulse agranda el score al acertar
    let score_style = if game.combo_pulse > 0.3 {
        Style::default()
            .fg(color(mix(ctx.pal.primary, WHITE, game.combo_pulse * 0.5)))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(color(ctx.pal.primary))
    };
    text(
        buf,
        area,
        area.x.saturating_add(1),
        row1,
        area.width / 2,
        &score,
        score_style,
    );
    let accuracy = if ctx.layout.compact {
        format!("{:.0}%{}", stats.accuracy() * 100.0, stats.grade().label())
    } else {
        format!(
            "{:>5.1}%  GRADE {}",
            stats.accuracy() * 100.0,
            stats.grade().label()
        )
    };
    text_right(
        buf,
        area,
        top,
        row1,
        &accuracy,
        Style::default()
            .fg(color(grade_color(stats.grade().label())))
            .add_modifier(Modifier::BOLD),
    );

    let row2 = area.y.saturating_add(2);
    let combo = if ctx.layout.compact {
        let difficulty = match game.params().difficulty.label() {
            "chill" => "C",
            "hyper" => "H",
            _ => "N",
        };
        format!(
            "{} {}×{}",
            difficulty,
            game.state.combo(),
            game.state.multiplier()
        )
    } else {
        format!("COMBO {}  ×{}", game.state.combo(), game.state.multiplier())
    };
    let combo_style = if game.combo_pulse > 0.0 {
        Style::default()
            .fg(color(mix(ctx.pal.text, WHITE, game.combo_pulse * 0.6)))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(color(ctx.pal.text))
            .add_modifier(Modifier::BOLD)
    };
    text(
        buf,
        area,
        area.x.saturating_add(1),
        row2,
        area.width / 2,
        &combo,
        combo_style,
    );
    let bpm = if ctx.app.audio.bpm > 1.0 {
        ctx.app.audio.bpm
    } else {
        game.grid().bpm
    };
    let info = if ctx.layout.compact {
        format!(
            "B{:.0} {}L{:+}ms",
            bpm,
            game.params().lanes,
            game.clock.offset_ms()
        )
    } else {
        format!(
            "BPM {:3.0}  {}  {}L  {:+}ms",
            bpm,
            game.params().difficulty.label().to_uppercase(),
            game.params().lanes,
            game.clock.offset_ms()
        )
    };
    text_right(
        buf,
        area,
        top,
        row2,
        &info,
        Style::default().fg(color(ctx.pal.muted)),
    );

    if ctx.layout.header > 3 {
        let row3 = area.y.saturating_add(3);
        if game.health_enabled() {
            let half = area.width / 2;
            draw_meter(
                buf,
                area,
                Rect::new(area.x.saturating_add(1), row3, half.saturating_sub(2), 1),
                "HP",
                game.state.health(),
                health_color(&ctx.pal, game.state.health()),
                ctx.pal.bg_deep,
            );
            draw_meter(
                buf,
                area,
                Rect::new(
                    area.x.saturating_add(half.saturating_add(1)),
                    row3,
                    area.width.saturating_sub(half.saturating_add(2)),
                    1,
                ),
                "FEVER",
                game.state.fever(),
                GOLD,
                ctx.pal.bg_deep,
            );
        } else {
            // Sin barra de vida, FEVER ocupa todo el ancho del header.
            draw_meter(
                buf,
                area,
                Rect::new(
                    area.x.saturating_add(1),
                    row3,
                    area.width.saturating_sub(2),
                    1,
                ),
                "FEVER",
                game.state.fever(),
                GOLD,
                ctx.pal.bg_deep,
            );
        }
    }
}

fn draw_footer(buf: &mut Buffer, ctx: &Context<'_>) {
    let area = ctx.layout.area;
    let controls = if area.width >= 100 {
        "1/2/3 difficulty   Tab lanes   ,/. offset ±10ms   Space pause   R restart   V vida   T teclas   Esc pause/exit   Q quit"
    } else if area.width >= 64 {
        "1/2/3 diff  Tab lanes  ,/. offset  Spc pause  R restart  V vida  T teclas  Esc/Q quit"
    } else {
        "1/2/3 Tab ,/. Spc R V T Esc/Q"
    };
    text_center(
        buf,
        area,
        area,
        area.y.saturating_add(area.height.saturating_sub(1)),
        controls,
        Style::default().fg(color(ctx.pal.muted)),
    );
}

fn draw_pause(buf: &mut Buffer, ctx: &Context<'_>) {
    let area = ctx.layout.area;
    let body = Rect::new(
        area.x,
        area.y.saturating_add(ctx.layout.header),
        area.width,
        area.height.saturating_sub(ctx.layout.header),
    );
    let panel_w = body.width.saturating_sub(4).clamp(20, 46).min(body.width);
    let rect = centered_rect(body, panel_w, 9);
    panel(buf, area, rect, &ctx.pal, ctx.pal.accent);
    text_center(
        buf,
        area,
        rect,
        rect.y.saturating_add(1),
        "||  PAUSA",
        Style::default()
            .fg(color(ctx.pal.text))
            .add_modifier(Modifier::BOLD),
    );
    let stats = ctx.app.game.state.stats();
    let score = format!("SCORE {}   COMBO {}", stats.score, stats.combo);
    text_center(
        buf,
        area,
        rect,
        rect.y.saturating_add(3),
        &score,
        Style::default().fg(color(ctx.pal.primary)),
    );
    text_center(
        buf,
        area,
        rect,
        rect.y.saturating_add(5),
        "Space reanudar · R reiniciar · T teclas",
        Style::default().fg(color(ctx.pal.muted)),
    );
    text_center(
        buf,
        area,
        rect,
        rect.y.saturating_add(7),
        "Esc / Q salir del ritmo",
        Style::default().fg(color(ctx.pal.muted)),
    );
}

fn draw_results(buf: &mut Buffer, ctx: &Context<'_>) {
    let area = ctx.layout.area;
    let body = Rect::new(
        area.x,
        area.y.saturating_add(ctx.layout.header),
        area.width,
        area.height.saturating_sub(ctx.layout.header),
    );
    let height = body.height.saturating_sub(2).min(20);
    let panel_w = body.width.saturating_sub(4).clamp(24, 58).min(body.width);
    let rect = centered_rect(body, panel_w, height);
    let stats = ctx.app.game.state.stats();
    let grade = stats.grade().label();
    let accent = grade_color(grade);
    panel(buf, area, rect, &ctx.pal, accent);
    text_center(
        buf,
        area,
        rect,
        rect.y.saturating_add(1),
        "✦  RESULTADOS  ✦",
        Style::default()
            .fg(color(ctx.pal.text))
            .add_modifier(Modifier::BOLD),
    );

    if rect.height < 12 {
        let grade_line = format!("GRADE {} · {:.1}%", grade, stats.accuracy() * 100.0);
        text_center(
            buf,
            area,
            rect,
            rect.y.saturating_add(3),
            &grade_line,
            Style::default()
                .fg(color(accent))
                .add_modifier(Modifier::BOLD),
        );
        let score = format!("SCORE {}   BEST {}", stats.score, ctx.app.game.best_score);
        text_center(
            buf,
            area,
            rect,
            rect.y.saturating_add(4),
            &score,
            Style::default().fg(color(ctx.pal.primary)),
        );
        let breakdown = format!(
            "COMBO {} · P{} G{} OK{} M{}",
            stats.max_combo, stats.perfect, stats.great, stats.good, stats.miss
        );
        text_center(
            buf,
            area,
            rect,
            rect.y.saturating_add(5),
            &breakdown,
            Style::default().fg(color(ctx.pal.muted)),
        );
        text_center(
            buf,
            area,
            rect,
            rect.y.saturating_add(rect.height.saturating_sub(2)),
            "[R] retry / [Esc] exit",
            Style::default()
                .fg(color(accent))
                .add_modifier(Modifier::BOLD),
        );
        return;
    }

    let mut row = rect.y.saturating_add(3);
    if rect.height >= 17 {
        draw_grade_badge(buf, area, rect, grade, accent, row);
        row = row.saturating_add(8);
    } else {
        let label = format!("GRADE  {}", grade);
        text_center(
            buf,
            area,
            rect,
            row,
            &label,
            Style::default()
                .fg(color(accent))
                .add_modifier(Modifier::BOLD),
        );
        row = row.saturating_add(2);
    }

    let score = format!("SCORE {}   BEST {}", stats.score, ctx.app.game.best_score);
    text_center(
        buf,
        area,
        rect,
        row,
        &score,
        Style::default().fg(color(ctx.pal.primary)),
    );
    row = row.saturating_add(1);
    let combo = format!(
        "MAX COMBO {}   ACCURACY {:.1}%",
        stats.max_combo,
        stats.accuracy() * 100.0
    );
    text_center(
        buf,
        area,
        rect,
        row,
        &combo,
        Style::default().fg(color(ctx.pal.text)),
    );
    row = row.saturating_add(1);
    let breakdown = format!(
        "P {}   G {}   OK {}   MISS {}",
        stats.perfect, stats.great, stats.good, stats.miss
    );
    text_center(
        buf,
        area,
        rect,
        row,
        &breakdown,
        Style::default().fg(color(ctx.pal.muted)),
    );
    text_center(
        buf,
        area,
        rect,
        rect.y.saturating_add(rect.height.saturating_sub(2)),
        "[R] retry   /   [Esc] exit",
        Style::default()
            .fg(color(accent))
            .add_modifier(Modifier::BOLD),
    );
}

// ------------------------------------------------------------ menú de teclas

fn draw_keys_menu(buf: &mut Buffer, ctx: &Context<'_>, menu: &KeysMenu) {
    let area = ctx.layout.area;
    let body = Rect::new(
        area.x,
        area.y.saturating_add(ctx.layout.header),
        area.width,
        area.height.saturating_sub(ctx.layout.header),
    );
    let lanes = menu.edit_lanes;
    let height = (lanes as u16 + 8).min(body.height);
    let panel_w = body.width.saturating_sub(4).clamp(30, 52).min(body.width);
    let rect = centered_rect(body, panel_w, height);
    if rect.width < 20 || rect.height < 6 {
        return;
    }
    panel(buf, area, rect, &ctx.pal, ctx.pal.accent);

    text_center(
        buf,
        area,
        rect,
        rect.y.saturating_add(1),
        "⌨  TECLAS DE CARRIL",
        Style::default()
            .fg(color(ctx.pal.text))
            .add_modifier(Modifier::BOLD),
    );

    // Tabs 2L / 4L / 6L
    let tabs_y = rect.y.saturating_add(2);
    let tabs = [("2L", 2u8), ("4L", 4u8), ("6L", 6u8)];
    let tab_total = 12u16;
    let tabs_x = rect.x + rect.width.saturating_sub(tab_total) / 2;
    for (i, (label, count)) in tabs.iter().enumerate() {
        let tx = tabs_x + (i as u16) * 4;
        let active = *count == lanes;
        let style = if active {
            Style::default()
                .fg(color(ctx.pal.bg_deep))
                .bg(color(ctx.pal.accent))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(color(ctx.pal.muted))
        };
        text(buf, area, tx, tabs_y, 3, label, style);
    }

    // Filas de carriles
    let keys = ctx.app.game.lane_keys_for(lanes);
    let list_y = rect.y.saturating_add(4);
    for lane in 0..lanes as usize {
        let row_y = list_y.saturating_add(lane as u16);
        if row_y >= rect.y + rect.height.saturating_sub(2) {
            break;
        }
        let selected = lane == menu.cursor;
        let lane_color = ctx
            .colors
            .get(lane.min(5))
            .copied()
            .unwrap_or(ctx.pal.primary);

        // Swatch de color
        put(
            buf,
            area,
            rect.x.saturating_add(2),
            row_y,
            "██",
            Style::default().fg(color(lane_color)),
        );

        // Etiqueta "Carril N"
        let label = format!("Carril {}", lane + 1);
        let label_style = if selected {
            Style::default()
                .fg(color(ctx.pal.text))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(color(ctx.pal.muted))
        };
        text(
            buf,
            area,
            rect.x.saturating_add(5),
            row_y,
            10,
            &label,
            label_style,
        );

        // Keycap [ D ]
        let key_char = keys
            .get(lane)
            .map(|k| (char::from(*k).to_ascii_uppercase()).to_string())
            .unwrap_or_else(|| "?".to_string());
        let keycap = if selected && menu.capturing {
            "[ ··· ]".to_string()
        } else {
            format!("[ {} ]", key_char)
        };
        let keycap_style = if selected {
            Style::default()
                .fg(color(ctx.pal.bg_deep))
                .bg(color(lane_color))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(color(lane_color))
                .bg(color(mix(ctx.pal.bg_deep, lane_color, 0.2)))
        };
        let kx = rect.x + rect.width.saturating_sub(10);
        text(buf, area, kx, row_y, 7, &keycap, keycap_style);

        // Cursor
        if selected {
            put(
                buf,
                area,
                rect.x.saturating_add(1),
                row_y,
                "▶",
                Style::default().fg(color(ctx.pal.accent)),
            );
        }
    }

    // Notice / prompt
    let notice_y = rect.y + rect.height.saturating_sub(3);
    if let Some(notice) = &menu.notice {
        text_center(
            buf,
            area,
            rect,
            notice_y,
            notice,
            Style::default().fg(color(ctx.pal.warn)),
        );
    }

    // Footer de ayuda
    let help_y = rect.y + rect.height.saturating_sub(1);
    text_center(
        buf,
        area,
        rect,
        help_y,
        "[Enter] cambiar · [Tab] carriles · [R] default · [Esc] guardar",
        Style::default().fg(color(ctx.pal.muted)),
    );
}

// ------------------------------------------------------------ utilidades

fn draw_background(buf: &mut Buffer, ctx: &Context<'_>) {
    let area = ctx.layout.area;
    let game = &ctx.app.game;
    let fever = if game.state.fever_active() {
        game.state.fever()
    } else {
        0.0
    };
    for row in 0..area.height {
        let y = area.y.saturating_add(row);
        let t = row as f32 / area.height.max(1) as f32;
        for column in 0..area.width {
            let x = area.x.saturating_add(column);
            let edge = (column as f32 / area.width.max(1) as f32 * 2.0 - 1.0).abs();
            let wave = 0.5 + 0.5 * (game.time * 1.4 + column as f32 * 0.045).sin();
            let mut bg = mix_oklab(ctx.pal.bg_deep, ctx.pal.bg, 0.35 + t * 0.65);
            bg = mix(bg, ctx.pal.primary, game.pulse * 0.025 * wave);
            bg = mix(bg, ctx.pal.accent, fever * (0.025 + edge * 0.055));
            put(
                buf,
                area,
                x,
                y,
                " ",
                Style::default().fg(color(bg)).bg(color(bg)),
            );
        }
    }
}

fn draw_grade_badge(buf: &mut Buffer, area: Rect, bounds: Rect, grade: &str, tint: Rgb, y: u16) {
    let pattern = grade_pattern(grade);
    let width = 10;
    let x = bounds
        .x
        .saturating_add(bounds.width.saturating_sub(width) / 2);
    for (row, line) in pattern.iter().enumerate() {
        for (column, ch) in line.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            let px = x.saturating_add(column.saturating_mul(2) as u16);
            let py = y.saturating_add(row as u16);
            let glow = mix(tint, WHITE, 0.15 + row as f32 * 0.035);
            put(
                buf,
                area,
                px,
                py,
                "█",
                Style::default()
                    .fg(color(glow))
                    .add_modifier(Modifier::BOLD),
            );
            put(
                buf,
                area,
                px.saturating_add(1),
                py,
                "█",
                Style::default()
                    .fg(color(glow))
                    .add_modifier(Modifier::BOLD),
            );
        }
    }
}

fn draw_meter(
    buf: &mut Buffer,
    area: Rect,
    rect: Rect,
    label: &str,
    value: f32,
    tint: Rgb,
    bg: Rgb,
) {
    if rect.width < 5 {
        return;
    }
    let label_w = char_width(label);
    text(
        buf,
        area,
        rect.x,
        rect.y,
        label_w,
        label,
        Style::default().fg(color(tint)),
    );
    let bar_x = rect.x.saturating_add(label_w.saturating_add(1));
    let width = rect.x.saturating_add(rect.width).saturating_sub(bar_x);
    let filled = (value.clamp(0.0, 1.0) * width as f32).round() as u16;
    for index in 0..width {
        let on = index < filled;
        put(
            buf,
            area,
            bar_x.saturating_add(index),
            rect.y,
            if on { "█" } else { "─" },
            Style::default().fg(color(if on { tint } else { mix(bg, tint, 0.15) })),
        );
    }
}

fn panel(buf: &mut Buffer, area: Rect, rect: Rect, pal: &Palette, accent: Rgb) {
    if rect.width < 4 || rect.height < 3 {
        return;
    }
    let bg = mix(pal.bg_deep, pal.surface, 0.72);
    fill_rect(buf, area, rect, bg);
    let right = rect.x.saturating_add(rect.width.saturating_sub(1));
    let bottom = rect.y.saturating_add(rect.height.saturating_sub(1));
    let border = Style::default()
        .fg(color(mix(pal.border, accent, 0.55)))
        .bg(color(bg));
    for x in rect.x.saturating_add(1)..right {
        put(buf, area, x, rect.y, "─", border);
        put(buf, area, x, bottom, "─", border);
    }
    for y in rect.y.saturating_add(1)..bottom {
        put(buf, area, rect.x, y, "│", border);
        put(buf, area, right, y, "│", border);
    }
    put(buf, area, rect.x, rect.y, "╭", border);
    put(buf, area, right, rect.y, "╮", border);
    put(buf, area, rect.x, bottom, "╰", border);
    put(buf, area, right, bottom, "╯", border);
}

fn fill_rect(buf: &mut Buffer, area: Rect, rect: Rect, bg: Rgb) {
    let style = Style::default().fg(color(bg)).bg(color(bg));
    for row in 0..rect.height {
        for column in 0..rect.width {
            put(
                buf,
                area,
                rect.x.saturating_add(column),
                rect.y.saturating_add(row),
                " ",
                style,
            );
        }
    }
}

fn text(buf: &mut Buffer, area: Rect, x: u16, y: u16, max: u16, value: &str, style: Style) {
    for (index, ch) in value.chars().take(max as usize).enumerate() {
        let mut encoded = [0u8; 4];
        put(
            buf,
            area,
            x.saturating_add(index as u16),
            y,
            ch.encode_utf8(&mut encoded),
            style,
        );
    }
}

fn char_width(value: &str) -> u16 {
    u16::try_from(value.chars().count()).unwrap_or(u16::MAX)
}

fn text_center(buf: &mut Buffer, area: Rect, bounds: Rect, y: u16, value: &str, style: Style) {
    let width = char_width(value).min(bounds.width);
    let x = bounds
        .x
        .saturating_add(bounds.width.saturating_sub(width) / 2);
    text(buf, area, x, y, bounds.width, value, style);
}

fn text_right(buf: &mut Buffer, area: Rect, bounds: Rect, y: u16, value: &str, style: Style) {
    let width = char_width(value).min(bounds.width);
    let x = bounds.x.saturating_add(bounds.width.saturating_sub(width));
    text(buf, area, x, y, width, value, style);
}

fn text_center_at(
    buf: &mut Buffer,
    area: Rect,
    bounds: Rect,
    center_x: u16,
    y: u16,
    value: &str,
    style: Style,
) {
    let width = char_width(value).min(bounds.width);
    if width == 0 {
        return;
    }
    let min = bounds.x as i32;
    let max = bounds.x.saturating_add(bounds.width.saturating_sub(width)) as i32;
    let x = (center_x as i32 - width as i32 / 2).clamp(min, max.max(min)) as u16;
    text(buf, area, x, y, width, value, style);
}

fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x.saturating_add(area.width.saturating_sub(width) / 2),
        area.y
            .saturating_add(area.height.saturating_sub(height) / 2),
        width,
        height,
    )
}

fn note_color(ctx: &Context<'_>, note: &Note) -> Rgb {
    let lanes = ctx.app.game.params().lanes.max(1);
    let lane = (note.lane as usize).min(lanes as usize - 1);
    let base = ctx.colors.get(lane).copied().unwrap_or(ctx.pal.primary);
    if note.fever {
        mix(GOLD, WHITE, 0.22)
    } else if section_kind(ctx) == Some(SongSectionKind::Drop) {
        mix(base, GOLD, 0.68)
    } else {
        base
    }
}

fn section_kind(ctx: &Context<'_>) -> Option<SongSectionKind> {
    ctx.app.song_section.or_else(|| {
        ctx.app
            .song_map
            .as_ref()
            .and_then(|map| map.section_at(ctx.now.max(0.0) as u64))
            .map(|section| section.kind)
    })
}

fn section_label(ctx: &Context<'_>) -> &'static str {
    match section_kind(ctx) {
        Some(SongSectionKind::Intro) => "INTRO",
        Some(SongSectionKind::Verse) => "VERSE",
        Some(SongSectionKind::Build) => "BUILD",
        Some(SongSectionKind::Drop) => "DROP",
        Some(SongSectionKind::Chorus) => "CHORUS",
        Some(SongSectionKind::Bridge) => "BRIDGE",
        Some(SongSectionKind::Quiet) => "QUIET",
        Some(SongSectionKind::Outro) => "OUTRO",
        None if ctx.app.now.track.is_none() => "DEMO",
        None => "LIVE",
    }
}

fn lane_colors(pal: &Palette) -> [Rgb; 6] {
    [
        vibrant(pal.primary, 0.0),
        vibrant(pal.secondary, 0.0),
        vibrant(mix(pal.accent, pal.warn, 0.32), 0.0),
        vibrant(pal.secondary, 72.0),
        vibrant(pal.primary, 146.0),
        vibrant(pal.accent, 218.0),
    ]
}

fn vibrant(rgb: Rgb, degrees: f32) -> Rgb {
    let (hue, saturation, value) = rgb_to_hsv(rgb);
    hsv_to_rgb((
        hue + degrees,
        (saturation * 0.35 + 0.65).clamp(0.0, 1.0),
        value.clamp(0.72, 1.0),
    ))
}

fn health_color(pal: &Palette, health: f32) -> Rgb {
    if health > 0.55 {
        pal.ok
    } else if health > 0.25 {
        pal.warn
    } else {
        pal.error
    }
}

fn grade_color(grade: &str) -> Rgb {
    match grade {
        "S" => GOLD,
        "A" => (126, 224, 176),
        "B" => (126, 190, 255),
        "C" => (240, 192, 106),
        _ => (255, 110, 122),
    }
}

fn grade_pattern(grade: &str) -> [&'static str; 7] {
    match grade {
        "S" => [
            " ███ ",
            "█    ",
            "█    ",
            " ███ ",
            "    █",
            "    █",
            " ███ ",
        ],
        "A" => [
            " ███ ",
            "█   █",
            "█   █",
            "█████",
            "█   █",
            "█   █",
            "█   █",
        ],
        "B" => [
            "████ ",
            "█   █",
            "█   █",
            "████ ",
            "█   █",
            "█   █",
            "████ ",
        ],
        "C" => [
            " ████",
            "█    ",
            "█    ",
            "█    ",
            "█    ",
            "█    ",
            " ████",
        ],
        _ => [
            "████ ",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "█   █",
            "████ ",
        ],
    }
}

// ---------------------------------------------------- cover art + lyrics
//
// Tres capas cohesivas de dirección de arte sobre el highway 3D:
//   1. `draw_cover_backdrop`  — ambiente cinematográfico fuera del trapezoide
//   2. `draw_cover_card`      — tarjeta mini de portada en el ala izquierda
//   3. `draw_lyrics_display`  — karaoke sincronizado (ala derecha u horizonte)
//
// Todo se lee del estado real de `app` (portada ya rasterizada, LyricsDoc
// sincronizado, AudioFrame); no hay hilos nuevos, ni I/O, ni dependencias.

/// Portada disponible: `ambient_art` tiene prioridad, `art` como respaldo.
fn cover_art(app: &App) -> Option<&CoverArt> {
    app.ambient_art
        .as_ref()
        .or(app.art.as_ref())
        .filter(|art| !art.is_empty())
}

/// Span `(left, right)` del trapezoide en la fila absoluta `y`, en
/// coordenadas de pantalla. `None` si la fila cae fuera del field.
fn trapezoid_span_at(ctx: &Context<'_>, y: u16) -> Option<(f32, f32)> {
    let field = ctx.layout.field;
    if y < field.y || y >= field.y.saturating_add(field.height) {
        return None;
    }
    let hit = hit_subcell(ctx);
    if hit <= 0.0 {
        return None;
    }
    let row = y.saturating_sub(field.y);
    let s = (row as f32 * 2.0 / hit).clamp(0.0, 1.0);
    let (left, width) = highway_row_span(field, s);
    let abs_left = field.x as f32 + left;
    Some((abs_left, abs_left + width))
}

/// Muestrea el color `fg` de la portada en coordenadas normalizadas (0..1).
fn sample_cover(art: &CoverArt, u: f32, v: f32) -> Rgb {
    let sx = (u.clamp(0.0, 1.0) * art.w.saturating_sub(1) as f32) as u16;
    let sy = (v.clamp(0.0, 1.0) * art.h.saturating_sub(1) as f32) as u16;
    art.cell(sx, sy).map(|c| c.fg).unwrap_or((0, 0, 0))
}

/// Rectángulo seguro del ala izquierda a la altura `y`: `(x, ancho)`.
/// Limitado por el rail EQ izquierdo y el borde del trapezoide, con 2
/// columnas de margen a cada lado. Nunca solapa road ni EQ.
fn left_wing_at(ctx: &Context<'_>, y: u16) -> (u16, u16) {
    let area = ctx.layout.area;
    let eq_x = ctx.layout.eq_left.x as i32;
    let trap_x = trapezoid_span_at(ctx, y)
        .map(|(l, _)| l as i32)
        .unwrap_or(eq_x);
    let limit = trap_x.min(eq_x);
    let x = area.x.saturating_add(2);
    let w = (limit - area.x as i32 - 4).max(0) as u16;
    (x, w)
}

/// Rectángulo seguro del ala derecha a la altura `y`: `(x, ancho)`.
/// Limitado por el rail EQ derecho y el borde del trapezoide, con 2
/// columnas de margen a cada lado. Nunca solapa road ni EQ.
fn right_wing_at(ctx: &Context<'_>, y: u16) -> (u16, u16) {
    let area = ctx.layout.area;
    let area_right = area.x as i32 + area.width as i32;
    let eq_x = ctx.layout.eq_right.x as i32;
    let trap_x = trapezoid_span_at(ctx, y)
        .map(|(_, r)| r as i32)
        .unwrap_or(eq_x);
    let limit = trap_x.max(eq_x + 1);
    let x = (limit + 2).max(area.x as i32) as u16;
    let w = (area_right - limit - 4).max(0) as u16;
    (x, w)
}

/// Fondo cinematográfico atmosférico: mezcla muy tenue la portada en las
/// celdas FUERA del trapezoide 3D, respirando con el beat. El interior del
/// highway se mantiene oscuro para que los tiles tengan contraste nítido.
fn draw_cover_backdrop(buf: &mut Buffer, ctx: &Context<'_>) {
    let Some(art) = cover_art(ctx.app) else {
        return;
    };
    let area = ctx.layout.area;
    if area.width < 24 || area.height < 10 {
        return;
    }
    let alpha = (0.14 + ctx.app.audio.beat_pulse * 0.04).clamp(0.14, 0.18);
    for row in 0..area.height {
        let y = area.y.saturating_add(row);
        let span = trapezoid_span_at(ctx, y);
        let v = row as f32 / area.height.max(1) as f32;
        for col in 0..area.width {
            let x = area.x.saturating_add(col);
            let outside = match span {
                None => true,
                Some((left, right)) => (x as f32) < left || (x as f32) >= right,
            };
            if !outside {
                continue;
            }
            let u = col as f32 / area.width.max(1) as f32;
            let src = sample_cover(art, u, v);
            let Some(cell) = buf.cell_mut((x, y)) else {
                continue;
            };
            let under = match cell.bg {
                Color::Rgb(r, g, b) => (r, g, b),
                _ => ctx.pal.bg_deep,
            };
            let mixed = mix(under, src, alpha);
            // Fuera del trapezoide solo hay celdas de fondo (espacios del
            // `draw_background` o bloques sólidos del `sub.blit` con
            // fg == bg): pintar fg y bg a la vez hace visible el tinte.
            cell.set_bg(color(mixed));
            cell.set_fg(color(mixed));
        }
    }
}

/// Marco fino de 1 celda alrededor de `rect`, sin relleno.
fn thin_frame(buf: &mut Buffer, area: Rect, rect: Rect, tint: Rgb) {
    if rect.width < 2 || rect.height < 2 {
        return;
    }
    let style = Style::default().fg(color(tint));
    let right = rect.x.saturating_add(rect.width.saturating_sub(1));
    let bottom = rect.y.saturating_add(rect.height.saturating_sub(1));
    for x in rect.x.saturating_add(1)..right {
        put(buf, area, x, rect.y, "─", style);
        put(buf, area, x, bottom, "─", style);
    }
    for y in rect.y.saturating_add(1)..bottom {
        put(buf, area, rect.x, y, "│", style);
        put(buf, area, right, y, "│", style);
    }
    put(buf, area, rect.x, rect.y, "╭", style);
    put(buf, area, right, rect.y, "╮", style);
    put(buf, area, rect.x, bottom, "╰", style);
    put(buf, area, right, bottom, "╯", style);
}

/// Tarjeta mini de portada en el ala izquierda (pantallas anchas).
/// Aspect cuadrado con half-blocks (W = 2·H), marco `border_dim` y tag
/// tenue con el álbum o la sección bajo la tarjeta.
fn draw_cover_card(buf: &mut Buffer, ctx: &Context<'_>) {
    let Some(art) = cover_art(ctx.app) else {
        return;
    };
    let area = ctx.layout.area;
    let field = ctx.layout.field;
    let field_h = field.height;
    if field_h < 12 {
        return;
    }

    // La tarjeta vive cerca del horizonte (tercio superior del field),
    // donde el trapezoide es más estrecho y el ala más ancha.
    let card_y = field.y.saturating_add(2);
    let max_card_h = field_h.saturating_sub(6).min(9);
    if max_card_h < 5 {
        return;
    }
    let card_bottom = card_y.saturating_add(max_card_h).saturating_sub(1);
    let (wing_x, wing_w) = left_wing_at(ctx, card_bottom);
    if wing_w < 12 {
        return;
    }

    // Dimensiones: cuadrado visual con half-blocks → W = 2·H, acotado a
    // 10..=18 cols × 5..=9 rows y al ancho real del ala.
    let card_h = max_card_h.min(wing_w / 2).clamp(5, 9);
    let card_w = (card_h.saturating_mul(2)).clamp(10, 18).min(wing_w);
    if card_w < 10 || card_h < 5 {
        return;
    }
    let card_x = wing_x;
    let card_rect = Rect::new(card_x, card_y, card_w, card_h);

    // Contenido: half-blocks con fg=píxel superior, bg=píxel inferior.
    for cy in 0..card_h {
        let y = card_y.saturating_add(cy);
        for cx in 0..card_w {
            let x = card_x.saturating_add(cx);
            let u = cx as f32 / card_w.max(1) as f32;
            let v_top = (cy as f32 * 2.0) / (card_h as f32 * 2.0);
            let v_bot = (cy as f32 * 2.0 + 1.0) / (card_h as f32 * 2.0);
            let top = sample_cover(art, u, v_top);
            let bottom = sample_cover(art, u, v_bot);
            let (symbol, fg, bg) = if luma(top) >= luma(bottom) {
                ("▀", top, bottom)
            } else {
                ("▄", bottom, top)
            };
            put(
                buf,
                area,
                x,
                y,
                symbol,
                Style::default().fg(color(fg)).bg(color(bg)),
            );
        }
    }
    thin_frame(buf, area, card_rect, ctx.pal.border_dim);

    // Tag tenue debajo: álbum de la pista o sección actual del mapa.
    let tag_y = card_y.saturating_add(card_h).saturating_add(1);
    if tag_y < area.y.saturating_add(area.height.saturating_sub(1)) {
        let tag = ctx
            .app
            .now
            .track
            .as_ref()
            .and_then(|t| t.album.as_deref())
            .filter(|a| !a.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| section_label(ctx).to_string());
        let tag_style = Style::default().fg(color(mix(ctx.pal.muted, ctx.pal.bg_deep, 0.45)));
        text_center(buf, area, card_rect, tag_y, &tag, tag_style);
    }
}

/// Recorta `text` a `max` caracteres, añadiendo `…` si se corta.
fn truncate_ellipsis(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let keep = max.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

#[derive(Clone, Copy)]
struct LyricView<'a> {
    previous: Option<&'a LyricLine>,
    current: &'a LyricLine,
    next: Option<&'a LyricLine>,
    target: u64,
    dim: bool,
}

#[derive(Clone, Copy)]
struct KaraokeText<'a> {
    line: &'a LyricLine,
    text: &'a str,
    target: u64,
    base: Style,
    active: Style,
    highlight: bool,
}

/// Letras siempre visibles cuando el documento tiene texto. Pantallas anchas:
/// ala derecha con anterior / actual / siguiente; el resto: subtítulo legible
/// justo debajo del HUD.
fn draw_lyrics_display(buf: &mut Buffer, ctx: &Context<'_>) {
    let Some(doc) = ctx.app.lyrics.as_ref() else {
        return;
    };
    let song_ms = ctx.now.max(0.0) as u64;
    let duration_ms = lyric_duration_ms(ctx.app);
    let Some(view) = lyric_view(doc, song_ms, duration_ms) else {
        return;
    };
    let field = ctx.layout.field;
    let block_y = field.y.saturating_add(field.height / 3).saturating_sub(1);
    let (wing_x, wing_w) = right_wing_at(ctx, block_y);

    if wing_w >= 14 && field.height >= 12 {
        let wing = Rect::new(wing_x, block_y, wing_w, 3);
        draw_lyrics_right_wing(buf, ctx, wing, &view);
    } else {
        draw_lyrics_horizon_subtitle(buf, ctx, &view);
    }
}

fn lyric_duration_ms(app: &App) -> u64 {
    let duration = match (app.now.duration_ms, app.now.stream_duration_ms) {
        (0, reported) => reported,
        (logical, 0) => logical,
        (logical, reported) => logical.min(reported),
    };
    if duration > 0 {
        duration
    } else {
        app.song_map.as_ref().map_or(0, |map| map.duration_ms)
    }
}

/// Selecciona la línea actual y sus vecinas sin volver a recorrer el documento
/// en cada una de las dos vistas. En una intro sin línea activa se anticipa la
/// primera frase con estilo tenue; en una letra plana se reparte por duración.
fn lyric_view(doc: &LyricsDoc, song_ms: u64, duration_ms: u64) -> Option<LyricView<'_>> {
    let indices: Vec<usize> = doc
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.text.trim().is_empty())
        .map(|(index, _)| index)
        .collect();
    if indices.is_empty() {
        return None;
    }

    let target = doc.aligned_ms(song_ms);
    let (current_index, dim) = if doc.synced {
        match doc.index_at_target(target) {
            Some(index) if indices.contains(&index) => (index, false),
            Some(index) => {
                let upcoming = indices.iter().copied().find(|candidate| {
                    *candidate > index || doc.lines[*candidate].start_ms >= target
                });
                if let Some(candidate) = upcoming {
                    (candidate, true)
                } else {
                    let fallback = indices
                        .iter()
                        .rev()
                        .copied()
                        .find(|candidate| *candidate <= index)
                        .unwrap_or(indices[0]);
                    (fallback, true)
                }
            }
            None => (indices[0], true),
        }
    } else {
        let position = if duration_ms == 0 {
            0
        } else {
            let progress = (song_ms as f64 / duration_ms as f64).clamp(0.0, 1.0);
            ((progress * indices.len() as f64).floor() as usize).min(indices.len() - 1)
        };
        (indices[position], false)
    };

    let position = indices.iter().position(|index| *index == current_index)?;
    let previous = position
        .checked_sub(1)
        .map(|index| &doc.lines[indices[index]]);
    let next = position
        .checked_add(1)
        .filter(|index| *index < indices.len())
        .map(|index| &doc.lines[indices[index]]);
    Some(LyricView {
        previous,
        current: &doc.lines[current_index],
        next,
        target,
        dim,
    })
}

/// Karaoke en el ala derecha: 3 líneas (anterior tenue, actual brillante
/// con barra de acento `▎`, siguiente tenue), cada una truncada al ancho.
fn draw_lyrics_right_wing(buf: &mut Buffer, ctx: &Context<'_>, wing: Rect, view: &LyricView<'_>) {
    let area = ctx.layout.area;
    let text_w = wing.width.saturating_sub(2); // 1 col para la barra + 1 de margen
    if text_w < 8 {
        return;
    }

    for (row, line, tint) in [
        (
            0u16,
            view.previous.map(|line| line.text.trim()).unwrap_or(""),
            mix(ctx.pal.muted, ctx.pal.bg_deep, 0.55),
        ),
        (
            2u16,
            view.next.map(|line| line.text.trim()).unwrap_or(""),
            mix(ctx.pal.muted, ctx.pal.bg_deep, 0.38),
        ),
    ] {
        if line.is_empty() {
            continue;
        }
        let y = wing.y.saturating_add(row);
        if y >= area.y.saturating_add(area.height) {
            continue;
        }
        let truncated = truncate_ellipsis(line, text_w as usize);
        text(
            buf,
            area,
            wing.x,
            y,
            text_w,
            &truncated,
            Style::default().fg(color(tint)),
        );
    }

    let y = wing.y.saturating_add(1);
    if y >= area.y.saturating_add(area.height) {
        return;
    }
    let bar_tint = if view.dim {
        ctx.pal.muted
    } else {
        ctx.pal.accent
    };
    put(
        buf,
        area,
        wing.x,
        y,
        "▎",
        Style::default().fg(color(bar_tint)),
    );

    let prefix = if view.dim { "♪ " } else { "" };
    let prefix_w = char_width(prefix);
    let tx = wing.x.saturating_add(1);
    let available = text_w.saturating_sub(prefix_w);
    let vocal = ctx.app.audio.vocal;
    let tint = if view.dim {
        mix(ctx.pal.muted, ctx.pal.text, 0.35)
    } else {
        mix(ctx.pal.text, ctx.pal.primary, 0.25 + vocal * 0.35)
    };
    let mut base = Style::default().fg(color(tint));
    if !view.dim {
        base = base.add_modifier(Modifier::BOLD);
    }
    let active = Style::default()
        .fg(color(ctx.pal.accent))
        .add_modifier(Modifier::BOLD);
    text(buf, area, tx, y, prefix_w, prefix, base);
    let karaoke = KaraokeText {
        line: view.current,
        text: view.current.text.trim(),
        target: view.target,
        base,
        active,
        highlight: !view.dim,
    };
    draw_karaoke_text(
        buf,
        area,
        tx.saturating_add(prefix_w),
        y,
        available,
        &karaoke,
    );
}

/// Subtítulo de horizonte: una píldora oscura y una línea brillante, con el
/// prefijo musical y la palabra que suena resaltada en acento.
fn draw_lyrics_horizon_subtitle(buf: &mut Buffer, ctx: &Context<'_>, view: &LyricView<'_>) {
    let area = ctx.layout.area;
    let y = area.y.saturating_add(ctx.layout.header);
    if y >= area.y.saturating_add(area.height) {
        return;
    }
    let max_w = area.width.saturating_sub(8);
    if max_w < 12 {
        return;
    }

    let prefix = "♪ ";
    let prefix_w = char_width(prefix);
    let text_value = view.current.text.trim();
    let desired_w = char_width(text_value)
        .saturating_add(prefix_w)
        .saturating_add(4);
    let pill_w = desired_w.min(max_w).max(12);
    let pill_x = area.x.saturating_add(area.width.saturating_sub(pill_w) / 2);
    let pill = Rect::new(pill_x, y, pill_w, 1);
    let pill_bg = mix(ctx.pal.bg_deep, ctx.pal.surface, 0.82);
    fill_rect(buf, area, pill, pill_bg);
    let edge = mix(ctx.pal.bg_deep, ctx.pal.primary, 0.45);
    let edge_style = Style::default().fg(color(edge)).bg(color(pill_bg));
    put(buf, area, pill_x, y, "▏", edge_style);
    put(
        buf,
        area,
        pill_x.saturating_add(pill_w.saturating_sub(1)),
        y,
        "▕",
        edge_style,
    );

    let tint = if view.dim {
        mix(ctx.pal.muted, ctx.pal.text, 0.35)
    } else {
        mix(ctx.pal.text, ctx.pal.primary, 0.3)
    };
    let mut base = Style::default().fg(color(tint)).bg(color(pill_bg));
    if !view.dim {
        base = base.add_modifier(Modifier::BOLD);
    }
    let active = Style::default()
        .fg(color(ctx.pal.accent))
        .bg(color(pill_bg))
        .add_modifier(Modifier::BOLD);
    let text_x = pill_x.saturating_add(2);
    let available = pill_w.saturating_sub(prefix_w.saturating_add(4));
    text(buf, area, text_x, y, prefix_w, prefix, base);
    let karaoke = KaraokeText {
        line: view.current,
        text: text_value,
        target: view.target,
        base,
        active,
        highlight: !view.dim,
    };
    draw_karaoke_text(
        buf,
        area,
        text_x.saturating_add(prefix_w),
        y,
        available,
        &karaoke,
    );
}

/// Pinta texto con elipsis y, cuando hay tiempos de palabra, cambia solo el
/// rango de la palabra activa. Los índices son bytes para cortes UTF-8 seguros.
fn draw_karaoke_text(
    buf: &mut Buffer,
    area: Rect,
    x: u16,
    y: u16,
    max: u16,
    view: &KaraokeText<'_>,
) {
    if max == 0 {
        return;
    }
    let total = view.text.chars().count();
    let keep = if total > max as usize {
        max.saturating_sub(1) as usize
    } else {
        total
    };
    let active_range = if view.highlight {
        active_word_range(view.line, view.text, view.target)
    } else {
        None
    };
    let mut column = 0u16;
    for (byte, ch) in view.text.char_indices() {
        if column as usize >= keep {
            break;
        }
        let style = if active_range.is_some_and(|(start, end)| byte >= start && byte < end) {
            view.active
        } else {
            view.base
        };
        let mut encoded = [0u8; 4];
        put(
            buf,
            area,
            x.saturating_add(column),
            y,
            ch.encode_utf8(&mut encoded),
            style,
        );
        column = column.saturating_add(1);
    }
    if total > max as usize {
        put(buf, area, x.saturating_add(column), y, "…", view.base);
    }
}

fn active_word_range(line: &LyricLine, text: &str, target: u64) -> Option<(usize, usize)> {
    let active = line
        .words
        .iter()
        .enumerate()
        .rev()
        .find(|(_, word)| {
            word.start_ms <= target && target < word.end_ms.max(word.start_ms.saturating_add(1))
        })
        .or_else(|| {
            line.words
                .iter()
                .enumerate()
                .rev()
                .find(|(_, word)| word.start_ms <= target)
        })
        .map(|(index, _)| index)?;

    let mut cursor = 0usize;
    for (index, word) in line.words.iter().enumerate() {
        if word.text.is_empty() {
            continue;
        }
        let Some(relative) = text[cursor..].find(&word.text) else {
            continue;
        };
        let start = cursor + relative;
        let end = start + word.text.len();
        if index == active {
            return Some((start, end));
        }
        cursor = end;
    }
    None
}

fn color(rgb: Rgb) -> Color {
    Color::Rgb(rgb.0, rgb.1, rgb.2)
}
