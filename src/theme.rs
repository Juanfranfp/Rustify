//! Estilo "liquid glass": fuentes, colores, paneles de cristal, iconos y sliders dibujados.

use eframe::egui::{
    self, pos2, vec2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Response, Sense, Shape,
    Stroke, StrokeKind, Ui,
};
use std::sync::Arc;

pub const TEXT: Color32 = Color32::from_rgb(245, 245, 250);
pub const TEXT_DIM: Color32 = Color32::from_rgb(178, 178, 192);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(130, 130, 145);

pub fn white(a: u8) -> Color32 {
    Color32::from_white_alpha(a)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn reg(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn setup(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let add = |fonts: &mut egui::FontDefinitions, name: &str, path: &str| -> bool {
        match std::fs::read(path) {
            Ok(b) => {
                fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(b)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = add(&mut fonts, "segoe", r"C:\Windows\Fonts\segoeui.ttf");
    let semibold = add(&mut fonts, "segoe_sb", r"C:\Windows\Fonts\seguisb.ttf")
        || add(&mut fonts, "segoe_sb", r"C:\Windows\Fonts\segoeuib.ttf");
    let mut fallbacks = vec![];
    for (n, p) in [
        ("seguisym", r"C:\Windows\Fonts\seguisym.ttf"),
        ("yugothic", r"C:\Windows\Fonts\YuGothM.ttc"),
        ("msyh", r"C:\Windows\Fonts\msyh.ttc"),
        ("malgun", r"C:\Windows\Fonts\malgun.ttf"),
    ] {
        if add(&mut fonts, n, p) {
            fallbacks.push(n.to_string());
        }
    }
    let prop = fonts.families.get_mut(&FontFamily::Proportional).unwrap();
    if regular {
        prop.insert(0, "segoe".into());
    }
    prop.extend(fallbacks.iter().cloned());
    let mut bold_fam = prop.clone();
    if semibold {
        bold_fam.retain(|n| n != "segoe");
        bold_fam.insert(0, "segoe_sb".into());
    }
    fonts.families.insert(FontFamily::Name("bold".into()), bold_fam);
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = Color32::from_rgba_unmultiplied(28, 28, 36, 242);
    v.window_stroke = Stroke::new(1.0, white(30));
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(12);
    v.extreme_bg_color = white(16);
    v.override_text_color = None;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
        &mut v.widgets.noninteractive,
    ] {
        w.corner_radius = CornerRadius::same(10);
        w.bg_stroke = Stroke::NONE;
    }
    v.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM);
    v.widgets.inactive.weak_bg_fill = white(18);
    v.widgets.inactive.bg_fill = white(18);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.weak_bg_fill = white(34);
    v.widgets.hovered.bg_fill = white(34);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.weak_bg_fill = white(48);
    v.widgets.active.bg_fill = white(48);
    v.widgets.open.weak_bg_fill = white(34);
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 77, 121, 110);
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.text_cursor.stroke = Stroke::new(2.0, Color32::WHITE);
    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.menu_margin = egui::Margin::same(8);
        s.spacing.scroll.bar_width = 6.0;
        s.spacing.scroll.floating = true;
        s.text_styles.insert(egui::TextStyle::Body, reg(14.5));
        s.text_styles.insert(egui::TextStyle::Button, reg(14.5));
        s.text_styles.insert(egui::TextStyle::Small, reg(12.0));
        s.text_styles.insert(egui::TextStyle::Heading, bold(22.0));
    });
}

/// Panel de cristal: sombra, relleno translúcido, brillo superior y borde fino.
pub fn glass(p: &Painter, rect: Rect, radius: u8) {
    let shadow = egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(70) };
    p.add(shadow.as_shape(rect, CornerRadius::same(radius)));
    p.rect_filled(rect, radius, Color32::from_rgba_unmultiplied(18, 18, 26, 95));
    p.rect_filled(rect, radius, white(10));
    // Brillo "líquido": degradado suave desde arriba
    let r = radius as f32;
    let strip = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + r));
    p.rect_filled(strip, CornerRadius { nw: radius, ne: radius, sw: 0, se: 0 }, white(9));
    let fade_end = rect.min.y + (rect.height() * 0.5).max(r + 1.0);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(pos2(rect.min.x, rect.min.y + r), white(9));
    mesh.colored_vertex(pos2(rect.max.x, rect.min.y + r), white(9));
    mesh.colored_vertex(pos2(rect.max.x, fade_end), Color32::TRANSPARENT);
    mesh.colored_vertex(pos2(rect.min.x, fade_end), Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(mesh);
    p.rect_stroke(rect, radius, Stroke::new(1.0, white(30)), StrokeKind::Inside);
    // Filo de luz arriba
    p.line_segment(
        [pos2(rect.min.x + r, rect.min.y + 0.5), pos2(rect.max.x - r, rect.min.y + 0.5)],
        Stroke::new(1.0, white(55)),
    );
}

/// Texto en una línea recortado con "…" si no cabe.
pub fn text_trunc(p: &Painter, pos: Pos2, text: &str, font: FontId, color: Color32, max_w: f32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width: max_w.max(10.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let g = p.layout_job(job);
    let r = Rect::from_min_size(pos, g.size());
    p.galley(pos, g, color);
    r
}

// ---------------- Iconos ----------------

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Queue,
    Volume,
    Mute,
    Plus,
    Close,
    More,
    Home,
    Search,
    Shuffle,
    Repeat,
    Eq,
    Gear,
    Mini,
    Expand,
    Timer,
    Download,
    Stats,
}

pub fn draw_icon(p: &Painter, c: Pos2, s: f32, icon: Icon, col: Color32) {
    let st = Stroke::new((s * 0.11).max(1.5), col);
    match icon {
        Icon::Play => {
            let h = s * 0.42;
            p.add(Shape::convex_polygon(
                vec![pos2(c.x - h * 0.75, c.y - h), pos2(c.x + h * 1.05, c.y), pos2(c.x - h * 0.75, c.y + h)],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            for dx in [-0.2, 0.2] {
                p.rect_filled(Rect::from_center_size(pos2(c.x + dx * s, c.y), vec2(s * 0.16, s * 0.72)), 1.5, col);
            }
        }
        Icon::Next | Icon::Prev => {
            let d = if icon == Icon::Next { 1.0 } else { -1.0 };
            let h = s * 0.32;
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - d * h * 0.9, c.y - h),
                    pos2(c.x + d * h * 0.7, c.y),
                    pos2(c.x - d * h * 0.9, c.y + h),
                ],
                col,
                Stroke::NONE,
            ));
            p.rect_filled(
                Rect::from_center_size(pos2(c.x + d * h * 0.95, c.y), vec2(s * 0.1, h * 2.0)),
                1.0,
                col,
            );
        }
        Icon::Queue => {
            for (i, w) in [(0, 0.7), (1, 0.7), (2, 0.45)] {
                let y = c.y - s * 0.25 + i as f32 * s * 0.25;
                p.line_segment([pos2(c.x - s * 0.35, y), pos2(c.x - s * 0.35 + s * w, y)], st);
            }
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x + s * 0.18, c.y + s * 0.12),
                    pos2(c.x + s * 0.4, c.y + s * 0.25),
                    pos2(c.x + s * 0.18, c.y + s * 0.38),
                ],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Volume | Icon::Mute => {
            let b = s * 0.12;
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - s * 0.38, c.y - b),
                    pos2(c.x - s * 0.2, c.y - b),
                    pos2(c.x + s * 0.02, c.y - s * 0.3),
                    pos2(c.x + s * 0.02, c.y + s * 0.3),
                    pos2(c.x - s * 0.2, c.y + b),
                    pos2(c.x - s * 0.38, c.y + b),
                ],
                col,
                Stroke::NONE,
            ));
            if icon == Icon::Volume {
                for r in [0.2, 0.34] {
                    let pts: Vec<Pos2> = (0..=10)
                        .map(|i| {
                            let a = -0.8 + 1.6 * i as f32 / 10.0;
                            pos2(c.x + s * 0.05 + a.cos() * s * r, c.y + a.sin() * s * r)
                        })
                        .collect();
                    p.add(Shape::line(pts, Stroke::new(st.width * 0.8, col)));
                }
            } else {
                let x = c.x + s * 0.26;
                p.line_segment([pos2(x - s * 0.1, c.y - s * 0.1), pos2(x + s * 0.1, c.y + s * 0.1)], st);
                p.line_segment([pos2(x - s * 0.1, c.y + s * 0.1), pos2(x + s * 0.1, c.y - s * 0.1)], st);
            }
        }
        Icon::Plus => {
            p.line_segment([pos2(c.x - s * 0.3, c.y), pos2(c.x + s * 0.3, c.y)], st);
            p.line_segment([pos2(c.x, c.y - s * 0.3), pos2(c.x, c.y + s * 0.3)], st);
        }
        Icon::Close => {
            let k = s * 0.24;
            p.line_segment([pos2(c.x - k, c.y - k), pos2(c.x + k, c.y + k)], st);
            p.line_segment([pos2(c.x - k, c.y + k), pos2(c.x + k, c.y - k)], st);
        }
        Icon::More => {
            for dx in [-0.28, 0.0, 0.28] {
                p.circle_filled(pos2(c.x + dx * s, c.y), s * 0.07, col);
            }
        }
        Icon::Home => {
            let w = s * 0.34;
            let pts = vec![
                pos2(c.x - w, c.y - s * 0.02),
                pos2(c.x, c.y - s * 0.36),
                pos2(c.x + w, c.y - s * 0.02),
                pos2(c.x + w, c.y + s * 0.34),
                pos2(c.x - w, c.y + s * 0.34),
            ];
            p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
        }
        Icon::Shuffle => {
            let (l, r, t, b) = (c.x - s * 0.36, c.x + s * 0.3, c.y - s * 0.22, c.y + s * 0.22);
            p.add(Shape::line(vec![pos2(l, t), pos2(c.x - s * 0.1, t), pos2(c.x + s * 0.1, b), pos2(r, b)], st));
            p.add(Shape::line(vec![pos2(l, b), pos2(c.x - s * 0.1, b), pos2(c.x + s * 0.1, t), pos2(r, t)], st));
            for y in [t, b] {
                p.add(Shape::convex_polygon(
                    vec![pos2(r + s * 0.1, y), pos2(r - s * 0.06, y - s * 0.1), pos2(r - s * 0.06, y + s * 0.1)],
                    col,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Repeat => {
            let rr = Rect::from_center_size(c, vec2(s * 0.7, s * 0.46));
            p.rect_stroke(rr, s * 0.12, st, StrokeKind::Middle);
            // flecha arriba-derecha
            p.add(Shape::convex_polygon(
                vec![
                    pos2(rr.center().x + s * 0.12, rr.min.y),
                    pos2(rr.center().x - s * 0.02, rr.min.y - s * 0.11),
                    pos2(rr.center().x - s * 0.02, rr.min.y + s * 0.11),
                ],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Eq => {
            for (i, k) in [0.3f32, -0.15, 0.1].into_iter().enumerate() {
                let x = c.x - s * 0.26 + i as f32 * s * 0.26;
                p.line_segment([pos2(x, c.y - s * 0.34), pos2(x, c.y + s * 0.34)], st);
                p.circle_filled(pos2(x, c.y + k * s), s * 0.09, col);
            }
        }
        Icon::Gear => {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (sn, cs) = a.sin_cos();
                p.line_segment([pos2(c.x + cs * s * 0.24, c.y + sn * s * 0.24), pos2(c.x + cs * s * 0.38, c.y + sn * s * 0.38)], Stroke::new(st.width * 1.4, col));
            }
            p.circle_stroke(c, s * 0.24, st);
            p.circle_filled(c, s * 0.08, col);
        }
        Icon::Mini | Icon::Expand => {
            let outer = Rect::from_center_size(c, vec2(s * 0.8, s * 0.6));
            p.rect_stroke(outer, 2.0, st, StrokeKind::Middle);
            let inner = if icon == Icon::Mini {
                Rect::from_min_max(pos2(c.x, c.y), outer.max - vec2(s * 0.08, s * 0.08))
            } else {
                Rect::from_min_max(outer.min + vec2(s * 0.08, s * 0.08), pos2(c.x, c.y))
            };
            p.rect_filled(inner, 1.0, col);
        }
        Icon::Timer => {
            // Luna
            p.circle_filled(c, s * 0.34, col);
            p.circle_filled(pos2(c.x + s * 0.15, c.y - s * 0.12), s * 0.29, Color32::from_rgb(24, 24, 32));
        }
        Icon::Download => {
            p.line_segment([pos2(c.x, c.y - s * 0.34), pos2(c.x, c.y + s * 0.12)], st);
            p.add(Shape::line(vec![pos2(c.x - s * 0.18, c.y - s * 0.04), pos2(c.x, c.y + s * 0.14), pos2(c.x + s * 0.18, c.y - s * 0.04)], st));
            p.line_segment([pos2(c.x - s * 0.3, c.y + s * 0.32), pos2(c.x + s * 0.3, c.y + s * 0.32)], st);
        }
        Icon::Stats => {
            for (i, h) in [0.3f32, 0.55, 0.42].into_iter().enumerate() {
                let x = c.x - s * 0.24 + i as f32 * s * 0.24;
                p.rect_filled(Rect::from_min_max(pos2(x - s * 0.07, c.y + s * 0.32 - s * h), pos2(x + s * 0.07, c.y + s * 0.32)), 1.0, col);
            }
        }
        Icon::Search => {
            p.circle_stroke(pos2(c.x - s * 0.06, c.y - s * 0.06), s * 0.24, st);
            p.line_segment([pos2(c.x + s * 0.12, c.y + s * 0.12), pos2(c.x + s * 0.32, c.y + s * 0.32)], st);
        }
    }
}

/// Botón redondo con icono. `filled` = círculo blanco (botón principal).
pub fn icon_button(ui: &mut Ui, size: f32, icon: Icon, filled: Option<Color32>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let p = ui.painter();
    let hov = resp.hovered();
    let c = rect.center();
    match filled {
        Some(fill) => {
            let r = if hov { size * 0.52 } else { size * 0.5 };
            p.circle_filled(c, r, fill);
            draw_icon(p, c, size * 0.5, icon, Color32::from_rgb(12, 12, 16));
        }
        None => {
            if hov {
                p.circle_filled(c, size * 0.5, white(26));
            }
            draw_icon(p, c, size * 0.55, icon, if hov { Color32::WHITE } else { TEXT_DIM });
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Botón de icono que se puede activar (aleatorio, repetir…): en color de acento y con punto debajo.
pub fn toggle_button(ui: &mut Ui, size: f32, icon: Icon, active: bool, accent: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let p = ui.painter();
    let c = rect.center();
    if resp.hovered() {
        p.circle_filled(c, size * 0.5, white(26));
    }
    let col = if active { accent } else if resp.hovered() { Color32::WHITE } else { TEXT_DIM };
    draw_icon(p, c - vec2(0.0, 1.0), size * 0.55, icon, col);
    if active {
        p.circle_filled(pos2(c.x, rect.max.y - 2.0), 2.0, accent);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Botón de icono en una posición fija con id estable (para menús emergentes).
pub fn icon_button_at(ui: &mut Ui, rect: Rect, id: egui::Id, icon: Icon, force_hover: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let hov = resp.hovered() || force_hover;
    if hov {
        p.circle_filled(rect.center(), rect.width() * 0.5, white(26));
    }
    draw_icon(p, rect.center(), rect.width() * 0.55, icon, if hov { Color32::WHITE } else { TEXT_DIM });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Barra fina estilo Spotify. Devuelve (respuesta, valor nuevo si se ha movido).
pub fn thin_slider(ui: &mut Ui, value: f64, max: f64, width: f32, accent: Color32) -> (Response, Option<f64>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 16.0), Sense::click_and_drag());
    let p = ui.painter();
    let track = Rect::from_center_size(rect.center(), vec2(width, 4.0));
    let active = resp.hovered() || resp.dragged();
    let mut v = value;
    let mut out = None;
    if max > 0.0 && (resp.dragged() || resp.clicked()) {
        if let Some(pos) = resp.interact_pointer_pos() {
            v = (((pos.x - track.min.x) / track.width()).clamp(0.0, 1.0) as f64) * max;
            out = Some(v);
        }
    }
    let frac = if max > 0.0 { (v / max).clamp(0.0, 1.0) as f32 } else { 0.0 };
    p.rect_filled(track, 2.0, white(45));
    let filled = Rect::from_min_max(track.min, pos2(track.min.x + track.width() * frac, track.max.y));
    p.rect_filled(filled, 2.0, if active { accent } else { white(235) });
    if active && max > 0.0 {
        p.circle_filled(pos2(filled.max.x, track.center().y), 6.0, Color32::WHITE);
    }
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), out)
}

/// Portada con esquinas redondeadas, o un hueco de cristal si aún no ha cargado.
pub fn art(ui: &Ui, rect: Rect, tex: Option<&egui::TextureHandle>, radius: u8) {
    match tex {
        Some(t) => {
            egui::Image::new((t.id(), rect.size())).corner_radius(radius).paint_at(ui, rect);
        }
        None => {
            let p = ui.painter();
            p.rect_filled(rect, radius, white(22));
            draw_icon(p, rect.center(), rect.width() * 0.35, Icon::Play, white(60));
        }
    }
}

/// Corazón (relleno o contorno).
pub fn draw_heart(p: &Painter, c: Pos2, s: f32, col: Color32, filled: bool) {
    let pts: Vec<Pos2> = (0..40)
        .map(|i| {
            let t = i as f32 / 40.0 * std::f32::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            pos2(c.x + x * s / 34.0, c.y - y * s / 34.0 - s * 0.04)
        })
        .collect();
    if filled {
        // Relleno con triángulos desde el centro (el corazón no es convexo)
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, col);
        for q in &pts {
            mesh.colored_vertex(*q, col);
        }
        for i in 0..pts.len() as u32 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % pts.len() as u32);
        }
        p.add(mesh);
    } else {
        p.add(Shape::closed_line(pts, Stroke::new((s * 0.09).max(1.4), col)));
    }
}

pub fn heart_button(ui: &mut Ui, size: f32, liked: bool, accent: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.circle_filled(rect.center(), size * 0.5, white(26));
    }
    let col = if liked { accent } else if resp.hovered() { Color32::WHITE } else { TEXT_DIM };
    draw_heart(p, rect.center(), size * 0.5, col, liked);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
