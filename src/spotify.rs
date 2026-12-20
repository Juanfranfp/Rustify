//! Importar playlists/álbumes públicos de Spotify sin cuenta de desarrollador:
//! se lee la página pública de "embed" y cada canción se busca en YouTube.

use crate::yt::{self, Track};
use serde_json::Value;
use std::io::Read;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct SpTrack {
    pub title: String,
    pub artists: String,
    pub duration: Option<f64>,
}

#[derive(Clone, Default)]
pub struct ImportState {
    pub running: bool,
    pub name: String,
    pub total: usize,
    pub done: usize,
    pub results: Vec<Option<Track>>,
    pub error: Option<String>,
    pub finished: bool,
    /// Fase 1 (solo con enlaces de canciones sueltas): leyendo datos de cada canción.
    pub reading: usize,
    pub reading_total: usize,
    pub unreadable: usize,
}

/// Acepta enlaces open.spotify.com/(intl-xx/)playlist|album/ID y spotify:playlist:ID
pub fn parse_link(link: &str) -> Option<(String, String)> {
    let l = link.trim();
    if let Some(rest) = l.strip_prefix("spotify:") {
        let mut it = rest.split(':');
        let kind = it.next()?;
        let id = it.next()?;
        return valid(kind, id);
    }
    let after = l.split("open.spotify.com/").nth(1)?;
    let parts: Vec<&str> = after.split(['/', '?', '#']).filter(|s| !s.is_empty()).collect();
    let start = if parts.first().is_some_and(|p| p.starts_with("intl-")) { 1 } else { 0 };
    let start = if parts.get(start) == Some(&"embed") { start + 1 } else { start };
    valid(parts.get(start)?, parts.get(start + 1)?)
}

fn valid(kind: &str, id: &str) -> Option<(String, String)> {
    if (kind == "playlist" || kind == "album") && !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some((kind.to_string(), id.to_string()))
    } else {
        None
    }
}

fn base() -> String {
    std::env::var("RUSTIFY_SPOTIFY_BASE").unwrap_or_else(|_| "https://open.spotify.com".into())
}

pub fn fetch(kind: &str, id: &str) -> Result<(String, Vec<SpTrack>), String> {
    let url = format!("{}/embed/{kind}/{id}", base());
    let mut resp = ureq::get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
        .header("Accept-Language", "es-ES,es;q=0.9")
        .call()
        .map_err(|e| format!("No se pudo abrir Spotify: {e}"))?;
    let mut html = String::new();
    resp.body_mut()
        .as_reader()
        .take(20 * 1024 * 1024)
        .read_to_string(&mut html)
        .map_err(|e| e.to_string())?;
    parse_html(&html)
}

pub fn parse_html(html: &str) -> Result<(String, Vec<SpTrack>), String> {
    // Todos los bloques <script ... type="application/json"> (incluye __NEXT_DATA__)
    let mut i = 0;
    while let Some(pos) = html[i..].find("<script") {
        let s = i + pos;
        let Some(tag_end) = html[s..].find('>').map(|e| s + e + 1) else { break };
        let Some(close) = html[tag_end..].find("</script>").map(|e| tag_end + e) else { break };
        let tag = &html[s..tag_end];
        if tag.contains("application/json") || tag.contains("__NEXT_DATA__") {
            if let Ok(v) = serde_json::from_str::<Value>(html[tag_end..close].trim()) {
                if let Some(r) = find_tracklist(&v) {
                    return Ok(r);
                }
            }
        }
        i = close + 9;
    }
    Err("No se encontraron canciones. ¿Es una playlist pública?".into())
}

/// Busca recursivamente un objeto con "trackList".
fn find_tracklist(v: &Value) -> Option<(String, Vec<SpTrack>)> {
    match v {
        Value::Object(m) => {
            if let Some(Value::Array(list)) = m.get("trackList") {
                let tracks: Vec<SpTrack> = list
                    .iter()
                    .filter_map(|t| {
                        let title = t["title"].as_str()?.trim().to_string();
                        if title.is_empty() {
                            return None;
                        }
                        let artists = t["subtitle"]
                            .as_str()
                            .map(|s| s.replace('\u{a0}', " "))
                            .unwrap_or_default();
                        let duration = t["duration"].as_f64().map(|ms| ms / 1000.0);
                        Some(SpTrack { title, artists, duration })
                    })
                    .collect();
                if !tracks.is_empty() {
                    let name = m
                        .get("name")
                        .or_else(|| m.get("title"))
                        .and_then(|n| n.as_str())
                        .unwrap_or("Playlist de Spotify")
                        .to_string();
                    return Some((name, tracks));
                }
            }
            m.values().find_map(find_tracklist)
        }
        Value::Array(a) => a.iter().find_map(find_tracklist),
        _ => None,
    }
}

/// Saca los IDs de canción de un texto pegado (enlaces open.spotify.com/track/ID o spotify:track:ID),
/// uno por canción, sin repetir y en el orden en que aparecen.
pub fn extract_track_ids(text: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for marker in ["/track/", "spotify:track:"] {
        let mut from = 0;
        while let Some(pos) = text[from..].find(marker) {
            let start = from + pos + marker.len();
            let id: String = text[start..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            from = start + id.len(); // start ≤ text.len() siempre; el ID es ASCII
            if id.len() >= 10 {
                ids.push(id);
            }
        }
    }
    // Orden de aparición: reordenamos buscando la posición de cada ID en el texto.
    ids.sort_by_key(|id| text.find(id.as_str()).unwrap_or(usize::MAX));
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    ids
}

/// Primer enlace de playlist/álbum que aparezca en el texto.
/// Comprobación barata (se llama en cada fotograma) de que hay algo que importar.
pub fn looks_importable(text: &str) -> bool {
    text.contains("/track/") || text.contains("spotify:track:") || find_playlist_link(text).is_some()
}

pub fn find_playlist_link(text: &str) -> Option<(String, String)> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ';').find_map(parse_link)
}

fn find_track_obj(v: &Value) -> Option<SpTrack> {
    match v {
        Value::Object(m) => {
            if m.get("type").and_then(|t| t.as_str()) == Some("track") {
                if let Some(Value::Array(arts)) = m.get("artists") {
                    let title = m.get("title").or_else(|| m.get("name")).and_then(|t| t.as_str())?.trim().to_string();
                    let artists = arts.iter().filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", ");
                    if !title.is_empty() {
                        let duration = m.get("duration").and_then(|d| d.as_f64()).map(|ms| ms / 1000.0);
                        return Some(SpTrack { title, artists, duration });
                    }
                }
            }
            m.values().find_map(find_track_obj)
        }
        Value::Array(a) => a.iter().find_map(find_track_obj),
        _ => None,
    }
}

pub fn parse_track_html(html: &str) -> Result<SpTrack, String> {
    let mut i = 0;
    while let Some(pos) = html[i..].find("<script") {
        let s = i + pos;
        let Some(tag_end) = html[s..].find('>').map(|e| s + e + 1) else { break };
        let Some(close) = html[tag_end..].find("</script>").map(|e| tag_end + e) else { break };
        let tag = &html[s..tag_end];
        if tag.contains("application/json") || tag.contains("__NEXT_DATA__") {
            if let Ok(v) = serde_json::from_str::<Value>(html[tag_end..close].trim()) {
                if let Some(t) = find_track_obj(&v) {
                    return Ok(t);
                }
            }
        }
        i = close + 9;
    }
    Err("canción no legible".into())
}

pub fn fetch_track(id: &str) -> Result<SpTrack, String> {
    let url = format!("{}/embed/track/{id}", base());
    let mut last = String::new();
    for _ in 0..2 {
        let r = ureq::get(&url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36")
            .header("Accept-Language", "es-ES,es;q=0.9")
            .call();
        match r {
            Ok(mut resp) => {
                let mut html = String::new();
                if resp.body_mut().as_reader().take(5 * 1024 * 1024).read_to_string(&mut html).is_ok() {
                    match parse_track_html(&html) {
                        Ok(t) => return Ok(t),
                        Err(e) => last = e,
                    }
                }
            }
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    Err(last)
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect()
}

/// Busca la canción en YouTube y elige el resultado más parecido.
pub fn match_on_youtube(t: &SpTrack) -> Option<Track> {
    let first_artist = t.artists.split(',').next().unwrap_or("").trim();
    let q = format!("{first_artist} - {} audio", t.title);
    let cands = yt::search(&q, 5).ok()?;
    let title_n = norm(&t.title);
    let main_word = title_n.split_whitespace().max_by_key(|w| w.len()).unwrap_or("").to_string();
    let artist_n = norm(first_artist);
    cands
        .into_iter()
        .enumerate()
        .map(|(rank, c)| {
            let ct = norm(&c.title);
            let mut score = rank as f64 * 4.0;
            if let (Some(a), Some(b)) = (t.duration, c.duration) {
                score += (a - b).abs().min(300.0);
            } else {
                score += 30.0;
            }
            if !main_word.is_empty() && !ct.contains(&main_word) {
                score += 60.0;
            }
            if !artist_n.is_empty() && !ct.contains(&artist_n) && !norm(&c.artist).contains(&artist_n) {
                score += 25.0;
            }
            for bad in ["live", "en vivo", "directo", "cover", "karaoke", "8d", "slowed", "sped up", "remix"] {
                if ct.contains(bad) && !title_n.contains(bad) {
                    score += 40.0;
                }
            }
            (score, c)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, mut c)| {
            // Mostrar el nombre limpio de Spotify en la app
            c.title = t.title.clone();
            c.artist = t.artists.clone();
            c
        })
}

/// Lanza la importación en segundo plano (4 búsquedas a la vez).
pub fn start_import(link: String, state: Arc<Mutex<ImportState>>, notify: impl Fn() + Send + Sync + 'static) {
    let notify = Arc::new(notify);
    *state.lock().unwrap() = ImportState { running: true, ..Default::default() };
    std::thread::spawn(move || {
        let fail = |e: String| {
            let mut s = state.lock().unwrap();
            s.error = Some(e);
            s.running = false;
            s.finished = true;
        };
        let pl = find_playlist_link(&link);
        let ids = extract_track_ids(&link);
        if pl.is_none() && ids.is_empty() {
            fail("No encuentro enlaces de Spotify. Pega una playlist, un álbum o enlaces de canciones.".into());
            notify();
            return;
        }
        let mut name = String::from("Playlist de Spotify");
        let mut tracks: Vec<SpTrack> = Vec::new();
        if let Some((kind, id)) = pl {
            match fetch(&kind, &id) {
                Ok((n, t)) => {
                    name = n;
                    tracks = t;
                }
                Err(e) => {
                    if ids.is_empty() {
                        fail(e);
                        notify();
                        return;
                    }
                }
            }
        }
        if !ids.is_empty() {
            {
                let mut s = state.lock().unwrap();
                s.reading_total = ids.len();
            }
            notify();
            let ids = Arc::new(ids);
            let out: Arc<Mutex<Vec<Option<SpTrack>>>> = Arc::new(Mutex::new(vec![None; ids.len()]));
            let next = Arc::new(Mutex::new(0usize));
            let workers: Vec<_> = (0..6)
                .map(|_| {
                    let (ids, out, next, state, notify) = (ids.clone(), out.clone(), next.clone(), state.clone(), notify.clone());
                    std::thread::spawn(move || loop {
                        let i = {
                            let mut n = next.lock().unwrap();
                            let i = *n;
                            *n += 1;
                            i
                        };
                        if i >= ids.len() {
                            return;
                        }
                        let r = fetch_track(&ids[i]).ok();
                        {
                            let mut s = state.lock().unwrap();
                            s.reading += 1;
                            if r.is_none() {
                                s.unreadable += 1;
                            }
                        }
                        out.lock().unwrap()[i] = r;
                        notify();
                    })
                })
                .collect();
            for w in workers {
                let _ = w.join();
            }
            let extra: Vec<SpTrack> = out.lock().unwrap().iter().flatten().cloned().collect();
            if tracks.is_empty() && extra.is_empty() {
                fail("No pude leer ninguna de las canciones. ¿Los enlaces son de canciones de Spotify?".into());
                notify();
                return;
            }
            if tracks.is_empty() {
                name = "Playlist importada".into();
            }
            tracks.extend(extra);
        }
        {
            let mut s = state.lock().unwrap();
            s.name = name;
            s.total = tracks.len();
            s.results = vec![None; tracks.len()];
        }
        notify();
        let tracks = Arc::new(tracks);
        let next = Arc::new(Mutex::new(0usize));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let (tracks, next, state, notify) = (tracks.clone(), next.clone(), state.clone(), notify.clone());
                std::thread::spawn(move || loop {
                    let i = {
                        let mut n = next.lock().unwrap();
                        let i = *n;
                        *n += 1;
                        i
                    };
                    if i >= tracks.len() {
                        return;
                    }
                    let r = match_on_youtube(&tracks[i]);
                    {
                        let mut s = state.lock().unwrap();
                        s.results[i] = r;
                        s.done += 1;
                    }
                    notify();
                })
            })
            .collect();
        for w in workers {
            let _ = w.join();
        }
        {
            let mut s = state.lock().unwrap();
            s.running = false;
            s.finished = true;
        }
        notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links() {
        assert_eq!(
            parse_link("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=abc123"),
            Some(("playlist".into(), "37i9dQZF1DXcBWIGoYBM5M".into()))
        );
        assert_eq!(
            parse_link("https://open.spotify.com/intl-es/album/4aawyAB9vmqN3uQ7FjRGTy"),
            Some(("album".into(), "4aawyAB9vmqN3uQ7FjRGTy".into()))
        );
        assert_eq!(parse_link("spotify:playlist:abc"), Some(("playlist".into(), "abc".into())));
        assert_eq!(parse_link("https://open.spotify.com/track/xyz"), None);
        assert_eq!(parse_link("hola"), None);
    }
    #[test]
    fn track_ids() {
        let t = "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abc\nhttps://open.spotify.com/intl-es/track/0VjIjW4GlUZAMYd2vXMi3b\nspotify:track:4cOdK2wGLETKBW3PvgPWqT\nhttps://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
        assert_eq!(extract_track_ids(t), vec!["4cOdK2wGLETKBW3PvgPWqT", "0VjIjW4GlUZAMYd2vXMi3b"]);
        assert_eq!(find_playlist_link(t), Some(("playlist".into(), "37i9dQZF1DXcBWIGoYBM5M".into())));
        assert!(extract_track_ids("hola").is_empty());
        // texto a medio escribir: no debe romper
        assert!(extract_track_ids("https://open.spotify.com/track/").is_empty());
        assert!(extract_track_ids("spotify:track:").is_empty());
        assert!(extract_track_ids("https://open.spotify.com/track/4cOd").is_empty());
        assert!(extract_track_ids("/track//track/ñ/track/").is_empty());
    }
    #[test]
    fn track_html() {
        let html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"type":"track","name":"Never Gonna Give You Up","title":"Never Gonna Give You Up","artists":[{"name":"Rick Astley"}],"duration":213560}}}}}}</script>"#;
        let t = parse_track_html(html).unwrap();
        assert_eq!(t.artists, "Rick Astley");
        assert_eq!(t.duration, Some(213.56));
    }
    #[test]
    #[ignore] // necesita internet
    fn real_track() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let t = fetch_track("4cOdK2wGLETKBW3PvgPWqT").unwrap();
        assert_eq!(t.title, "Never Gonna Give You Up");
        assert_eq!(t.artists, "Rick Astley");
    }
    #[test]
    fn html() {
        let html = r#"<html><script src="x.js"></script><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Mi lista","trackList":[{"uri":"spotify:track:1","title":"TE IMAGINO","subtitle":"Myke Towers","duration":212000},{"title":"SCANDIC","subtitle":"Quevedo","duration":181000}]}}}}}}</script></html>"#;
        let (name, t) = parse_html(html).unwrap();
        assert_eq!(name, "Mi lista");
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].artists, "Quevedo");
        assert_eq!(t[0].duration, Some(212.0));
    }
}
