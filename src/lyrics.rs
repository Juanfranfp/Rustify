//! Letras sincronizadas de LRCLIB (gratis, sin cuenta).

use crate::yt::{self, Track};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Clone)]
pub enum Lyrics {
    Loading,
    Synced(Vec<(f64, String)>),
    Plain(String),
    None,
}

pub struct LyricsCache {
    map: HashMap<String, Lyrics>,
    tx: Sender<(String, Lyrics)>,
    rx: Receiver<(String, Lyrics)>,
}

impl LyricsCache {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { map: HashMap::new(), tx, rx }
    }

    pub fn get(&mut self, t: &Track, ctx: &eframe::egui::Context) -> Lyrics {
        while let Ok((id, l)) = self.rx.try_recv() {
            self.map.insert(id, l);
        }
        if let Some(l) = self.map.get(&t.id) {
            return l.clone();
        }
        self.map.insert(t.id.clone(), Lyrics::Loading);
        let (tx, t, ctx) = (self.tx.clone(), t.clone(), ctx.clone());
        std::thread::spawn(move || {
            let l = fetch(&t).unwrap_or(Lyrics::None);
            let _ = tx.send((t.id.clone(), l));
            ctx.request_repaint();
        });
        Lyrics::Loading
    }
}

fn base() -> String {
    std::env::var("RUSTIFY_LRCLIB_BASE").unwrap_or_else(|_| "https://lrclib.net".into())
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

fn get_json(url: &str) -> Option<Value> {
    let mut r = ureq::get(url).header("User-Agent", "Rustify (https://github.com/Juanfranfp)").call().ok()?;
    let mut s = String::new();
    r.body_mut().as_reader().take(4 << 20).read_to_string(&mut s).ok()?;
    serde_json::from_str(&s).ok()
}

fn fetch(t: &Track) -> Option<Lyrics> {
    let (artist, title) = yt::clean_title(t);
    let mut cands: Vec<Value> = vec![];
    let url = format!("{}/api/search?track_name={}&artist_name={}", base(), enc(&title), enc(&artist));
    if let Some(Value::Array(a)) = get_json(&url) {
        cands.extend(a);
    }
    if cands.is_empty() {
        let url = format!("{}/api/search?q={}", base(), enc(&format!("{artist} {title}")));
        if let Some(Value::Array(a)) = get_json(&url) {
            cands.extend(a);
        }
    }
    // La más parecida en duración, priorizando las sincronizadas
    let dur = t.duration.unwrap_or(0.0);
    let best = cands
        .iter()
        .filter(|c| c["instrumental"].as_bool() != Some(true))
        .min_by_key(|c| {
            let d = (c["duration"].as_f64().unwrap_or(0.0) - dur).abs();
            let synced = c["syncedLyrics"].as_str().is_some_and(|s| !s.is_empty());
            (if dur > 0.0 && d > 8.0 { 1 } else { 0 }, if synced { 0 } else { 1 }, d as i64)
        })?;
    if let Some(sl) = best["syncedLyrics"].as_str().filter(|s| !s.is_empty()) {
        let lines = parse_lrc(sl);
        if !lines.is_empty() {
            return Some(Lyrics::Synced(lines));
        }
    }
    best["plainLyrics"].as_str().filter(|s| !s.is_empty()).map(|s| Lyrics::Plain(s.to_string()))
}

pub fn parse_lrc(s: &str) -> Vec<(f64, String)> {
    let mut out = vec![];
    for line in s.lines() {
        let mut rest = line.trim();
        let mut times = vec![];
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            if let Some((m, sec)) = tag.split_once(':') {
                if let (Ok(m), Ok(sec)) = (m.parse::<f64>(), sec.parse::<f64>()) {
                    times.push(m * 60.0 + sec);
                }
            }
            rest = rest[end + 1..].trim();
        }
        for t in times {
            out.push((t, rest.to_string()));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn lrc() {
        let l = super::parse_lrc("[00:12.50] Hola\n[01:02.00]Adiós\n[00:00.00]");
        assert_eq!(l.len(), 3);
        assert_eq!(l[1], (12.5, "Hola".into()));
        assert_eq!(l[2].0, 62.0);
    }
    #[test]
    fn clean() {
        let t = crate::yt::Track { id: "x".into(), title: "Myke Towers - TE IMAGINO (Official Video)".into(), artist: "MykeTowersVEVO".into(), duration: None };
        assert_eq!(crate::yt::clean_title(&t), ("Myke Towers".into(), "TE IMAGINO".into()));
    }
}
