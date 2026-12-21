//! Guardado de playlists y ajustes en %APPDATA%\Rustify\data.json

use crate::engine::Repeat;
use crate::yt::Track;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub track: Track,
    pub time: f64,
    pub duration: f64,
    pub queue: Vec<Track>,
}

#[derive(Serialize, Deserialize)]
pub struct Data {
    #[serde(default)]
    pub discord_client_id: String,
    #[serde(default = "yes")]
    pub close_to_tray: bool,
    #[serde(default = "yes")]
    pub autoplay: bool,
    #[serde(default)]
    pub liked: Vec<Track>,
    pub volume: f64,
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub repeat: Repeat,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub eq: [f32; 10],
    #[serde(default)]
    pub normalize: bool,
    #[serde(default)]
    pub search_source: String,
    #[serde(default = "yes")]
    pub check_updates: bool,
    /// Segundos de fundido entre canciones (0 = desactivado).
    #[serde(default = "fade_default")]
    pub fade_secs: f64,
    /// Abrir Rustify al iniciar sesión en Windows (directo a la bandeja).
    #[serde(default)]
    pub autostart: bool,
}

impl Default for Data {
    fn default() -> Self {
        Self { discord_client_id: String::new(), close_to_tray: true, autoplay: true, liked: vec![], volume: 70.0, playlists: vec![], repeat: Repeat::Off, shuffle: false, eq: [0.0; 10], normalize: false, search_source: String::new(), check_updates: true, autostart: false, fade_secs: 3.0 }
    }
}

fn fade_default() -> f64 {
    3.0
}

fn yes() -> bool {
    true
}

fn dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Rustify"))
}

fn path() -> Option<PathBuf> {
    Some(dir()?.join("data.json"))
}

pub fn load_session() -> Option<Session> {
    let b = std::fs::read(dir()?.join("session.json")).ok()?;
    serde_json::from_slice(&b).ok()
}

pub fn save_session(s: Option<&Session>) {
    let Some(d) = dir() else { return };
    let _ = std::fs::create_dir_all(&d);
    let p = d.join("session.json");
    match s {
        Some(s) => {
            if let Ok(json) = serde_json::to_vec(s) {
                let tmp = p.with_extension("json.tmp");
                if std::fs::write(&tmp, json).is_ok() {
                    let _ = std::fs::rename(&tmp, &p);
                }
            }
        }
        None => {
            let _ = std::fs::remove_file(&p);
        }
    }
}

fn read_data(p: &std::path::Path) -> Option<Data> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// Carga los datos. Si `data.json` está dañado, usa la copia de seguridad (`data.bak.json`).
pub fn load() -> Data {
    let Some(d) = dir() else { return Data::default() };
    let main = d.join("data.json");
    if let Some(data) = read_data(&main) {
        return data;
    }
    if main.exists() {
        crate::log::log("data.json no se pudo leer: se usa la copia de seguridad");
        if let Some(data) = read_data(&d.join("data.bak.json")) {
            return data;
        }
    }
    Data::default()
}

/// Copia de seguridad diaria de las playlists y favoritos (solo si data.json es válido).
pub fn backup_daily() {
    let Some(d) = dir() else { return };
    let (main, bak) = (d.join("data.json"), d.join("data.bak.json"));
    if read_data(&main).is_none() {
        return;
    }
    let old = std::fs::metadata(&bak).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if old.is_none_or(|e| e.as_secs() > 24 * 3600) {
        let _ = std::fs::copy(&main, &bak);
    }
}

pub fn save(d: &Data) {
    let Some(p) = path() else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(d) {
        // Escritura atómica: primero a .tmp y luego renombrar
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

pub fn offline_dir() -> Option<PathBuf> {
    Some(dir()?.join("offline"))
}

/// Archivo descargado de una canción, si existe.
pub fn offline_file(id: &str) -> Option<PathBuf> {
    let d = offline_dir()?;
    for ext in ["m4a", "webm", "opus", "mp3"] {
        let p = d.join(format!("{id}.{ext}"));
        if p.exists() {
            return Some(p);
        }
    }
    None
}

// ---------- Historial permanente (para "Tu resumen") ----------

#[derive(Clone, Serialize, Deserialize)]
pub struct Play {
    pub track: Track,
    /// segundos desde 1970
    pub at: u64,
}

pub fn load_plays() -> Vec<Play> {
    dir()
        .and_then(|d| std::fs::read(d.join("plays.json")).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_plays(p: &[Play]) {
    let Some(d) = dir() else { return };
    let _ = std::fs::create_dir_all(&d);
    if let Ok(json) = serde_json::to_vec(p) {
        let path = d.join("plays.json");
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}
