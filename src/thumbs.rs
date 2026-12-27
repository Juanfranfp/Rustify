//! Descarga y caché de portadas (miniaturas de YouTube).
//! Por cada canción genera: portada cuadrada, fondo difuminado y color de acento.

use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};
use image::{imageops, RgbImage};
use std::collections::HashMap;
use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub struct Art {
    pub square: TextureHandle,
    pub bg: TextureHandle,
    pub accent: Color32,
}

enum Slot {
    Loading,
    Ready(Arc<Art>),
    Failed,
}

struct Decoded {
    id: String,
    square: ColorImage,
    bg: ColorImage,
    accent: Color32,
}

pub struct Thumbs {
    map: HashMap<String, Slot>,
    /// Orden de llegada de las portadas listas, para liberar las más antiguas.
    order: std::collections::VecDeque<String>,
    req_tx: Sender<String>,
    res_rx: Receiver<Result<Decoded, String>>,
    pub default_bg: TextureHandle,
}

const SQUARE: u32 = 180;
/// Máximo de portadas en memoria (≈140 KB cada una).
const MAX_ART: usize = 220;

impl Thumbs {
    pub fn new(ctx: &egui::Context) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<String>();
        let (res_tx, res_rx) = mpsc::channel();
        let req_rx = Arc::new(Mutex::new(req_rx));
        for _ in 0..2 {
            let rx = req_rx.clone();
            let tx = res_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || loop {
                let id = match rx.lock().map(|r| r.recv()) {
                    Ok(Ok(id)) => id,
                    _ => return,
                };
                let r = fetch_decode(&id).map_err(|_| id);
                if tx.send(r).is_err() {
                    return;
                }
                ctx.request_repaint();
            });
        }
        let default_bg = ctx.load_texture("default_bg", default_background(), TextureOptions::LINEAR);
        Self { map: HashMap::new(), order: Default::default(), req_tx, res_rx, default_bg }
    }

    /// Recoge lo que hayan terminado los hilos y crea las texturas.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(r) = self.res_rx.try_recv() {
            match r {
                Ok(d) => {
                    let square = ctx.load_texture(format!("sq_{}", d.id), d.square, TextureOptions::LINEAR);
                    let bg = ctx.load_texture(format!("bg_{}", d.id), d.bg, TextureOptions::LINEAR);
                    self.order.push_back(d.id.clone());
                    self.map.insert(d.id, Slot::Ready(Arc::new(Art { square, bg, accent: d.accent })));
                    while self.order.len() > MAX_ART {
                        if let Some(old) = self.order.pop_front() {
                            self.map.remove(&old); // se vuelve a pedir si hace falta
                        }
                    }
                }
                Err(id) => {
                    self.map.insert(id, Slot::Failed);
                }
            }
        }
    }

    /// Devuelve la portada si ya está; si no, la pide.
    pub fn get(&mut self, id: &str) -> Option<Arc<Art>> {
        match self.map.get(id) {
            Some(Slot::Ready(a)) => Some(a.clone()),
            Some(_) => None,
            None => {
                self.map.insert(id.to_string(), Slot::Loading);
                let _ = self.req_tx.send(id.to_string());
                None
            }
        }
    }
}

fn base_url() -> String {
    std::env::var("RUSTIFY_THUMB_BASE").unwrap_or_else(|_| "https://i.ytimg.com/vi".into())
}

fn fetch_decode(id: &str) -> Result<Decoded, String> {
    // Las fotos de artista llegan con su dirección completa
    let url = if id.starts_with("https://") { id.to_string() } else { format!("{}/{}/mqdefault.jpg", base_url(), id) };
    let mut resp = ureq::get(&url).call().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?.to_rgb8();
    let (w, h) = img.dimensions();

    // Cuadrada (recorte central)
    let side = w.min(h);
    let crop = imageops::crop_imm(&img, (w - side) / 2, (h - side) / 2, side, side).to_image();
    let sq = imageops::resize(&crop, SQUARE, SQUARE, imageops::FilterType::Triangle);

    // Fondo: imagen diminuta muy difuminada; la GPU la estira suave
    let small = imageops::resize(&img, 64, 36, imageops::FilterType::Triangle);
    let blurred = imageops::blur(&small, 3.5);

    let accent = accent_from(&small);
    Ok(Decoded { id: id.to_string(), square: to_color_image(&sq), bg: to_color_image(&blurred), accent })
}

fn to_color_image(img: &RgbImage) -> ColorImage {
    ColorImage::from_rgb([img.width() as usize, img.height() as usize], img.as_raw())
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

/// Color vivo dominante: media ponderada por saturación, luego subida de brillo.
fn accent_from(img: &RgbImage) -> Color32 {
    let (mut sx, mut sy, mut wsum) = (0.0f32, 0.0f32, 0.0f32);
    for p in img.pixels() {
        let (h, s, v) = rgb_to_hsv(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
        let w = s * s * v;
        let rad = h.to_radians();
        sx += rad.cos() * w;
        sy += rad.sin() * w;
        wsum += w;
    }
    if wsum < 1.0 {
        return DEFAULT_ACCENT;
    }
    let h = sy.atan2(sx).to_degrees().rem_euclid(360.0);
    let (r, g, b) = hsv_to_rgb(h, 0.62, 1.0);
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

pub const DEFAULT_ACCENT: Color32 = Color32::from_rgb(255, 77, 121);

/// Fondo por defecto: manchas de color suaves sobre casi negro.
fn default_background() -> ColorImage {
    let (w, h) = (96usize, 54usize);
    let blobs = [
        (0.18f32, 0.25f32, 0.35f32, [255.0f32, 60.0, 120.0]),
        (0.80, 0.30, 0.40, [110.0, 70.0, 255.0]),
        (0.55, 0.95, 0.45, [30.0, 160.0, 255.0]),
    ];
    let mut px = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32 * 0.5625);
            let mut c = [14.0f32, 12.0, 20.0];
            for (bx, by, r, col) in blobs {
                let d2 = (fx - bx).powi(2) + (fy - by * 0.5625).powi(2);
                let k = (-d2 / (r * r * 0.3)).exp() * 0.95;
                for i in 0..3 {
                    c[i] += col[i] * k;
                }
            }
            px.extend(c.iter().map(|v| v.min(255.0) as u8));
        }
    }
    ColorImage::from_rgb([w, h], &px)
}
