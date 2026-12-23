//! Búsqueda y resolución de audio con yt-dlp.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration: Option<f64>,
}

impl Track {
    pub fn url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.id)
    }
}

/// Busca un ejecutable primero junto al .exe de la app y luego en el PATH.
pub fn find_bin(name: &str) -> PathBuf {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    // Linux: la copia de yt-dlp que Rustify mantiene al día
    #[cfg(target_os = "linux")]
    if name == "yt-dlp" {
        if let Some(p) = crate::linux::own_ytdlp().filter(|p| p.exists()) {
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join(&file);
            if p.exists() {
                return p;
            }
        }
    }
    PathBuf::from(file)
}

/// Qué hacer si falta un programa del que depende Rustify.
pub fn missing_hint(name: &str) -> String {
    if cfg!(windows) {
        format!("Pon {name}.exe junto a Rustify.exe.")
    } else {
        format!("Instala {name} o usa el AppImage de Rustify, que ya lo trae.")
    }
}

/// yt-dlp listo para usar. En Linux, con el Deno que trae Rustify: YouTube lo exige cada vez más.
fn ytdlp_command() -> Command {
    #[allow(unused_mut)]
    let mut c = quiet_command(&find_bin("yt-dlp"));
    #[cfg(target_os = "linux")]
    {
        let deno = find_bin("deno");
        if deno.is_absolute() {
            c.arg("--js-runtimes").arg(format!("deno:{}", deno.display()));
        }
    }
    c
}

/// Crea un Command que en Windows no abre ventana de consola.
pub fn quiet_command(bin: &PathBuf) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c.stdin(Stdio::null());
    c
}

fn run_ytdlp(args: &[&str]) -> Result<Value, String> {
    let out = ytdlp_command()
        .args(args)
        .output()
        .map_err(|e| format!("No se pudo ejecutar yt-dlp ({e}). {}", missing_hint("yt-dlp")))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("error desconocido");
        return Err(format!("yt-dlp: {last}"));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("Respuesta de yt-dlp no válida: {e}"))
}

fn parse_entries(v: &Value) -> Vec<Track> {
    let entries = v["entries"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|e| {
            let id = e["id"].as_str()?.to_string();
            if id.len() > 11 {
                return None; // listas, canales, álbumes…
            }
            if e["live_status"].as_str() == Some("is_live") {
                return None;
            }
            let title = e["title"].as_str().unwrap_or("(sin título)").to_string();
            let artist = e["artists"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                .filter(|s| !s.is_empty())
                .or_else(|| e["artist"].as_str().map(String::from))
                .or_else(|| e["channel"].as_str().map(String::from))
                .or_else(|| e["uploader"].as_str().map(String::from))
                .unwrap_or_default()
                .replace(" - Topic", "");
            let duration = e["duration"].as_f64();
            Some(Track { id, title, artist, duration })
        })
        .collect()
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Busca primero en YouTube Music (canciones oficiales, títulos limpios);
/// si no da resultados, en YouTube normal.
pub fn search(query: &str, n: usize) -> Result<Vec<Track>, String> {
    let url = format!("https://music.youtube.com/search?q={}#songs", enc(query));
    let end = n.to_string();
    let music = run_ytdlp(&["--flat-playlist", "-J", "--no-warnings", "--playlist-end", &end, &url])
        .map(|v| parse_entries(&v));
    match music {
        Ok(list) if !list.is_empty() => Ok(list),
        other => {
            if let Err(e) = &other {
                crate::log::log(&format!("YouTube Music falló, uso YouTube: {e}"));
            }
            search_youtube(query, n)
        }
    }
}

/// Fuente de búsqueda elegida por el usuario.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Music,
    YouTube,
}

impl Source {
    pub fn from_str(s: &str) -> Self {
        if s == "youtube" { Source::YouTube } else { Source::Music }
    }
    pub fn as_str(self) -> &'static str {
        match self { Source::Music => "music", Source::YouTube => "youtube" }
    }
}

/// Busca en la fuente elegida. Si el texto es un enlace de YouTube / YouTube Music,
/// lo abre directamente (vídeo suelto o lista).
pub fn search_in(source: Source, query: &str, n: usize) -> Result<Vec<Track>, String> {
    if let Some(url) = as_youtube_url(query) {
        return lookup_url(&url, 200);
    }
    match source {
        Source::Music => search(query, n),
        Source::YouTube => search_youtube(query, n),
    }
}

/// Devuelve la URL normalizada si el texto parece un enlace de YouTube.
pub fn as_youtube_url(text: &str) -> Option<String> {
    let t = text.trim();
    if t.contains(' ') || !(t.starts_with("http://") || t.starts_with("https://")) {
        return None;
    }
    let host = t.split('/').nth(2)?.to_ascii_lowercase();
    let ok = host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com");
    if ok { Some(t.replace("music.youtube.com", "www.youtube.com")) } else { None }
}

/// Resuelve un enlace de YouTube a una o varias pistas.
pub fn lookup_url(url: &str, max: usize) -> Result<Vec<Track>, String> {
    let end = max.to_string();
    let v = run_ytdlp(&["--flat-playlist", "-J", "--no-warnings", "--playlist-end", &end, url])?;
    let list = if v["entries"].is_array() {
        parse_entries(&v)
    } else {
        parse_entries(&serde_json::json!({ "entries": [v] }))
    };
    if list.is_empty() {
        Err("No he encontrado canciones en ese enlace".into())
    } else {
        Ok(list)
    }
}

pub fn search_youtube(query: &str, n: usize) -> Result<Vec<Track>, String> {
    let q = format!("ytsearch{n}:{query}");
    let v = run_ytdlp(&["--flat-playlist", "-J", "--no-warnings", &q])?;
    Ok(parse_entries(&v))
}

/// Descarga el audio para escucharlo sin internet. Devuelve la ruta.
pub fn download(track: &Track, dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let _ = std::fs::create_dir_all(dir);
    let out = dir.join(format!("{}.%(ext)s", track.id));
    let out_s = out.to_string_lossy().to_string();
    let r = ytdlp_command()
        .args(["-f", "bestaudio[ext=m4a]/bestaudio/best", "--no-playlist", "--no-warnings", "--no-part", "-o", &out_s, &track.url()])
        .output()
        .map_err(|e| format!("No se pudo ejecutar yt-dlp ({e})"))?;
    if !r.status.success() {
        let err = String::from_utf8_lossy(&r.stderr);
        return Err(err.lines().last().unwrap_or("error").to_string());
    }
    crate::store::offline_file(&track.id).ok_or_else(|| "descarga no encontrada".into())
}

/// Devuelve (url de audio directa, user-agent).
pub fn resolve(track: &Track) -> Result<(String, Option<String>), String> {
    let url = track.url();
    let v = run_ytdlp(&[
        "-f",
        "bestaudio[ext=m4a]/bestaudio/best",
        "-j",
        "--no-playlist",
        "--no-warnings",
        &url,
    ])?;
    let stream = v["url"].as_str().ok_or("yt-dlp no devolvió URL de audio")?.to_string();
    let ua = v["http_headers"]["User-Agent"].as_str().map(|s| s.to_string());
    Ok((stream, ua))
}

pub fn fmt_time(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "--:--".into();
    }
    let s = secs as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Canciones parecidas (el "Mix" automático de YouTube de esa canción).
pub fn radio(seed: &Track, n: usize) -> Result<Vec<Track>, String> {
    let url = format!("https://www.youtube.com/watch?v={}&list=RD{}", seed.id, seed.id);
    let end = n.to_string();
    let v = run_ytdlp(&["--flat-playlist", "-J", "--no-warnings", "--playlist-end", &end, &url])?;
    let entries = v["entries"].as_array().cloned().unwrap_or_default();
    Ok(entries
        .iter()
        .filter_map(|e| {
            let id = e["id"].as_str()?.to_string();
            if id == seed.id {
                return None;
            }
            let title = e["title"].as_str().unwrap_or("(sin título)").to_string();
            let artist = e["channel"].as_str().or_else(|| e["uploader"].as_str()).unwrap_or("").to_string();
            let duration = e["duration"].as_f64();
            // Fuera vídeos largos (recopilatorios de 1 h…)
            if duration.is_some_and(|d| d > 900.0) {
                return None;
            }
            Some(Track { id, title, artist, duration })
        })
        .collect())
}

/// Limpia títulos de YouTube: "Artista - Canción (Official Video)" -> ("Artista", "Canción")
pub fn clean_title(t: &Track) -> (String, String) {
    let mut title = t.title.clone();
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let (Some(a), Some(b)) = (title.find(open), title.find(close)) {
            if b > a {
                let inner = title[a + 1..b].to_lowercase();
                let junk = ["official", "video", "audio", "lyric", "letra", "visualizer", "oficial", "hd", "4k", "mv", "remaster"];
                if junk.iter().any(|j| inner.contains(j)) {
                    title.replace_range(a..=b, "");
                    continue;
                }
            }
            break;
        }
    }
    let mut artist = t.artist.replace(" - Topic", "").replace("VEVO", "").trim().to_string();
    if let Some((a, b)) = title.split_once(" - ").or_else(|| title.split_once(" – ")) {
        artist = a.trim().to_string();
        title = b.to_string();
    }
    let title = title.split(" ft.").next().unwrap_or(&title).split(" feat.").next().unwrap_or(&title).trim().to_string();
    (artist, title)
}

#[cfg(test)]
mod source_tests {
    use super::*;
    #[test]
    fn detects_youtube_links() {
        assert!(as_youtube_url("https://youtu.be/dQw4w9WgXcQ").is_some());
        assert!(as_youtube_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RDx").is_some());
        assert!(as_youtube_url("  https://music.youtube.com/watch?v=abc  ").unwrap().contains("www.youtube.com"));
        assert!(as_youtube_url("https://open.spotify.com/track/1").is_none());
        assert!(as_youtube_url("https://evilyoutube.com/x").is_none());
        assert!(as_youtube_url("queen bohemian rhapsody").is_none());
    }
    #[test]
    fn source_roundtrip() {
        assert_eq!(Source::from_str("youtube"), Source::YouTube);
        assert_eq!(Source::from_str("lo que sea"), Source::Music);
        assert_eq!(Source::from_str(Source::YouTube.as_str()), Source::YouTube);
    }
}
