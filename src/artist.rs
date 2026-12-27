//! Artistas de YouTube Music: encontrar uno por su nombre y reunir todas sus canciones.
//!
//! YouTube Music no tiene una lista con «todas» las canciones: la de «más escuchadas» se corta
//! en unas 150. Por eso se muestran primero esas y después se añade lo que falte, disco a disco.

use crate::yt::Track;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Filtro «Artistas» del buscador de YouTube Music.
const ONLY_ARTISTS: &str = "EgWKAQIgAWoKEAkQChAFEAMQBA==";
/// Intentos por página: YouTube a veces responde bien pero sin contenido.
const TRIES: u32 = 3;
/// Discos que se piden a la vez. Pocos, para que YouTube no lo tome por abuso.
const PARALLEL: usize = 4;
const MAX_RELEASES: usize = 250;
const MAX_PAGES: usize = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Artist {
    pub id: String,
    pub name: String,
    /// «154 M usuarios mensuales»
    pub info: String,
    /// Dirección de su foto (puede estar vacía).
    pub photo: String,
}

/// Lo que va llegando mientras se carga la página de un artista.
pub enum Update {
    /// Canciones nuevas, para añadir al final.
    Tracks(Vec<Track>),
    /// Discos ya consultados y total.
    Progress(usize, usize),
    /// Fin. Discos que no se han podido leer.
    Done { missing: usize },
    Failed(String),
}

enum Error {
    /// YouTube pide parar (demasiadas peticiones): no hay que insistir.
    Blocked,
    /// Respuesta correcta pero sin contenido, tras varios intentos.
    Empty,
    Other(String),
}

impl Error {
    fn text(self) -> String {
        match self {
            Error::Blocked => "YouTube ha limitado las peticiones. Prueba dentro de un rato.".into(),
            Error::Empty => "YouTube Music no ha devuelto canciones de este artista.".into(),
            Error::Other(e) => format!("No se pudo consultar YouTube Music: {e}"),
        }
    }
}

// ---------------- Peticiones ----------------

fn post(agent: &ureq::Agent, endpoint: &str, mut body: Value) -> Result<Value, Error> {
    let base = std::env::var("RUSTIFY_MUSIC_BASE").unwrap_or_else(|_| "https://music.youtube.com".into());
    body["context"] = json!({ "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20241202.01.00", "hl": "es" } });
    let mut resp = agent
        .post(format!("{base}/youtubei/v1/{endpoint}?prettyPrint=false"))
        .header("Content-Type", "application/json")
        .header("User-Agent", "Mozilla/5.0")
        .send(body.to_string())
        .map_err(|e| match e {
            ureq::Error::StatusCode(429 | 403) => Error::Blocked,
            e => Error::Other(e.to_string()),
        })?;
    let text = resp.body_mut().read_to_string().map_err(|e| Error::Other(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| Error::Other(e.to_string()))
}

/// Pide una página y repite mientras `read` no encuentre nada en ella.
fn browse<T>(agent: &ureq::Agent, body: Value, read: impl Fn(&Value) -> Option<T>) -> Result<T, Error> {
    let mut last = Error::Empty;
    for n in 0..TRIES {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(300 * n as u64));
        }
        match post(agent, "browse", body.clone()) {
            Ok(v) => match read(&v) {
                Some(t) => return Ok(t),
                None => last = Error::Empty,
            },
            Err(Error::Blocked) => return Err(Error::Blocked),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into()
}

// ---------------- Buscar ----------------

/// El artista al que se refiere la búsqueda, si es que se refiere a uno.
pub fn find(query: &str) -> Option<Artist> {
    let agent = agent();
    let ask = || post(&agent, "search", json!({ "query": query, "params": ONLY_ARTISTS }));
    // Un segundo intento, por si ha sido un corte de red
    let r = ask().or_else(|e| if matches!(e, Error::Blocked) { Err(e) } else { ask() });
    match r {
        Ok(v) => parse_artists(&v).into_iter().find(|a| matches(query, &a.name)),
        Err(e) => {
            crate::log::log(&format!("Buscar artista: {}", e.text()));
            None
        }
    }
}

/// ¿Está buscando a este artista? Vale el nombre entero dentro de la búsqueda («bad bunny
/// monaco»), una parte del nombre («beatles», «bad bun») o el nombre con alguna errata («bad buny»).
fn matches(query: &str, name: &str) -> bool {
    let (q, n) = (words(query), words(name));
    if q.is_empty() || n.is_empty() {
        return false;
    }
    if q.windows(n.len()).any(|w| w == n) || q.concat() == n.concat() {
        return true;
    }
    let len = q.join(" ").chars().count();
    let part = format!(" {}", n.join(" ")).contains(&format!(" {}", q.join(" ")));
    (len >= 3 && part) || distance(&q.join(" "), &n.join(" ")) <= len / 5
}

/// Palabras en minúsculas, sin acentos ni signos.
fn words(s: &str) -> Vec<String> {
    fold(s).split_whitespace().map(String::from).collect()
}

fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\'' | '’' | '.' | '\u{300}'..='\u{36f}'))
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

/// Letras que hay que cambiar para pasar de una palabra a otra (Levenshtein).
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let best = (diag + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = best;
        }
    }
    row[b.len()]
}

// ---------------- Canciones ----------------

/// Reúne las canciones del artista y las va enviando. Se detiene si nadie escucha.
pub fn load(artist: &Artist, tx: &Sender<Update>, wake: impl Fn()) {
    let end = match collect(artist, tx, &wake) {
        Ok(Some(missing)) => {
            if missing > 0 {
                crate::log::log(&format!("Artista {}: {missing} discos sin leer", artist.name));
            }
            Update::Done { missing }
        }
        Ok(None) => return, // se ha abierto otro artista
        Err(e) => {
            let e = e.text();
            crate::log::log(&format!("Artista {}: {e}", artist.name));
            Update::Failed(e)
        }
    };
    let _ = tx.send(end);
    wake();
}

fn collect(artist: &Artist, tx: &Sender<Update>, wake: &impl Fn()) -> Result<Option<usize>, Error> {
    let agent = agent();
    let mut seen = Seen::default();
    let mut any = false;
    let mut send = |list: Vec<Track>, seen: &mut Seen| {
        let new = seen.only_new(list);
        if new.is_empty() {
            return true;
        }
        any = true;
        let ok = tx.send(Update::Tracks(new)).is_ok();
        wake();
        ok
    };

    // 1. Las más escuchadas, para tener algo que poner cuanto antes
    let page = json!({ "browseId": artist.id });
    let page_releases = std::cell::RefCell::new(vec![]);
    let read = |v: &Value| {
        let found = releases(v);
        if found.len() > page_releases.borrow().len() {
            page_releases.replace(found);
        }
        songs_list(v)
    };
    let top = match browse(&agent, page, read) {
        Ok(id) => Some(id),
        // Artista sin lista de canciones: quedan sus discos
        Err(Error::Empty) => None,
        Err(e) => return Err(e),
    };
    if let Some(top) = top {
        let mut body = json!({ "browseId": top });
        for _ in 0..MAX_PAGES {
            let read = |v: &Value| Some((tracks(v, &artist.name), next_page(v))).filter(|(t, _)| !t.is_empty());
            let (list, next) = match browse(&agent, body, read) {
                Ok(r) => r,
                Err(Error::Blocked) => return Err(Error::Blocked),
                Err(_) => break,
            };
            if !send(list, &mut seen) {
                return Ok(None);
            }
            let Some(next) = next else { break };
            body = json!({ "continuation": next });
        }
    }

    // 2. El resto, disco a disco
    let all = json!({ "browseId": format!("MPAD{}", artist.id) });
    let mut albums = match browse(&agent, all, |v| Some(releases(v)).filter(|r| !r.is_empty())) {
        Ok(r) => r,
        Err(Error::Blocked) => return Err(Error::Blocked),
        Err(_) => page_releases.into_inner(),
    };
    albums.truncate(MAX_RELEASES);
    let mut missing = 0;
    for (n, group) in albums.chunks(PARALLEL).enumerate() {
        if tx.send(Update::Progress(n * PARALLEL, albums.len())).is_err() {
            return Ok(None);
        }
        wake();
        let agent = &agent;
        let read = |v: &Value| Some(tracks(v, &artist.name)).filter(|t| !t.is_empty());
        let got: Vec<Result<Vec<Track>, Error>> = std::thread::scope(|s| {
            let jobs: Vec<_> = group
                .iter()
                .map(|id| s.spawn(move || browse(agent, json!({ "browseId": id }), read)))
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap_or(Err(Error::Empty))).collect()
        });
        let mut blocked = false;
        for r in got {
            match r {
                Ok(list) => {
                    if !send(list, &mut seen) {
                        return Ok(None);
                    }
                }
                Err(e) => {
                    blocked |= matches!(e, Error::Blocked);
                    missing += 1;
                }
            }
        }
        if blocked {
            missing += albums.len().saturating_sub((n + 1) * PARALLEL);
            break;
        }
    }
    if any { Ok(Some(missing)) } else { Err(Error::Empty) }
}

/// Quita las repetidas: la misma canción sale en el single, en el disco y en los recopilatorios,
/// cada vez con un identificador distinto. Es la misma si coinciden título y duración.
#[derive(Default)]
struct Seen {
    ids: std::collections::HashSet<String>,
    titles: HashMap<String, Vec<Option<f64>>>,
}

impl Seen {
    fn only_new(&mut self, list: Vec<Track>) -> Vec<Track> {
        list.into_iter()
            .filter(|t| {
                if !self.ids.insert(t.id.clone()) {
                    return false;
                }
                let key = title_key(&t.title);
                if key.is_empty() {
                    return true;
                }
                let known = self.titles.entry(key).or_default();
                let same = known.iter().any(|d| match (d, t.duration) {
                    (Some(a), Some(b)) => (a - b).abs() <= 10.0,
                    _ => true,
                });
                known.push(t.duration);
                !same
            })
            .collect()
    }
}

/// Título para comparar: sin «(feat. …)» ni «(Remastered 2011)», que cambian de un disco a otro.
/// Lo demás («Live», «Remix») sí distingue versiones.
fn title_key(title: &str) -> String {
    let mut out = title.to_string();
    let mut from = 0;
    while let Some(a) = out[from..].find(['(', '[']).map(|a| a + from) {
        let Some(b) = out[a..].find([')', ']']).map(|b| a + b) else { break };
        let inner = out[a + 1..b].to_lowercase();
        if inner.contains("remaster") || ["feat", "ft.", "with ", "con "].iter().any(|w| inner.starts_with(w)) {
            out.replace_range(a..=b, "");
            from = a;
        } else {
            from = b + 1;
        }
    }
    words(&out).join(" ")
}

// ---------------- Lectura de las respuestas ----------------

/// Todos los valores que cuelgan de `key`, estén donde estén y en orden.
fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == key {
                    out.push(x);
                } else {
                    find_all(x, key, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| find_all(x, key, out)),
        _ => {}
    }
}

fn all<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
    let mut out = vec![];
    find_all(v, key, &mut out);
    out
}

fn runs(v: &Value) -> Vec<&str> {
    v["runs"].as_array().map(|a| a.iter().filter_map(|r| r["text"].as_str()).collect()).unwrap_or_default()
}

/// Texto de una columna de la fila.
fn column(row: &Value, i: usize) -> &Value {
    &row["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"]
}

fn parse_artists(v: &Value) -> Vec<Artist> {
    all(v, "musicResponsiveListItemRenderer")
        .into_iter()
        .filter_map(|row| {
            let id = row["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str()?;
            let name = runs(column(row, 0)).concat();
            if !id.starts_with("UC") || name.is_empty() {
                return None;
            }
            let info = runs(column(row, 1)).last().map(|s| s.replace('\u{a0}', " ")).unwrap_or_default();
            let photo = row["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(|t| t["url"].as_str())
                .map(|u| u.replace("=w120-h120", "=w226-h226"))
                .unwrap_or_default();
            Some(Artist { id: id.into(), name, info, photo })
        })
        .collect()
}

/// La lista de «Canciones más escuchadas» de la página del artista.
fn songs_list(v: &Value) -> Option<String> {
    let shelf = *all(v, "musicShelfRenderer").first()?;
    [&shelf["bottomEndpoint"], &shelf["title"]["runs"][0]["navigationEndpoint"]]
        .into_iter()
        .find_map(|e| e["browseEndpoint"]["browseId"].as_str())
        .map(String::from)
}

/// Identificadores de los discos y singles que salen en una página.
fn releases(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for item in all(v, "musicTwoRowItemRenderer") {
        if let Some(id) = item["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str() {
            if id.starts_with("MPRE") && !out.iter().any(|x| x == id) {
                out.push(id.into());
            }
        }
    }
    out
}

fn next_page(v: &Value) -> Option<String> {
    all(v, "continuationCommand").into_iter().find_map(|c| c["token"].as_str()).map(String::from)
}

/// Canciones de una lista o de un disco. En los discos la fila no repite el artista.
fn tracks(v: &Value, artist: &str) -> Vec<Track> {
    all(v, "musicResponsiveListItemRenderer")
        .into_iter()
        .filter_map(|row| {
            // Sin vídeo = no disponible
            let id = row["playlistItemData"]["videoId"].as_str()?.to_string();
            let title = runs(column(row, 0)).concat();
            if title.is_empty() {
                return None;
            }
            let by = runs(column(row, 1)).concat();
            let time = &row["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"];
            Some(Track {
                id,
                title,
                artist: if by.is_empty() { artist.to_string() } else { by },
                duration: seconds(&runs(time).concat()),
            })
        })
        .collect()
}

/// «3:27» o «1:02:03» en segundos.
fn seconds(s: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in s.split(':') {
        total = total * 60.0 + part.trim().parse::<u32>().ok()? as f64;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Value {
        json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": s }] } } })
    }

    fn row(id: &str, title: &str, by: &str, time: &str) -> Value {
        let by = if by.is_empty() { json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": {} } }) } else { text(by) };
        json!({ "musicResponsiveListItemRenderer": {
            "flexColumns": [text(title), by],
            "fixedColumns": [{ "musicResponsiveListItemFixedColumnRenderer": { "text": { "runs": [{ "text": time }] } } }],
            "playlistItemData": { "videoId": id }
        }})
    }

    fn track(id: &str, title: &str, duration: Option<f64>) -> Track {
        Track { id: id.into(), title: title.into(), artist: "X".into(), duration }
    }

    #[test]
    fn recognises_the_artist_in_the_query() {
        assert!(matches("bad bunny", "Bad Bunny"));
        assert!(matches("rosalia", "ROSALÍA"));
        assert!(matches("bad bun", "Bad Bunny"));
        assert!(matches("bad buny", "Bad Bunny"));
        assert!(matches("queen bohemian rhapsody", "Queen"));
        assert!(matches("acdc", "AC/DC"));
        assert!(matches("beatles", "The Beatles"));
        assert!(!matches("bad bunny", "KAROL G"));
        assert!(!matches("queens of the stone age", "Queen"));
        assert!(!matches("u2", "U2 Tribute Band"));
        assert!(!matches("", "Queen"));
        assert!(!matches("???", "Queen"));
    }

    #[test]
    fn reads_artists() {
        let v = json!({ "contents": [
            { "musicResponsiveListItemRenderer": {
                "navigationEndpoint": { "browseEndpoint": { "browseId": "UC1" } },
                "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                    { "url": "https://x/a=w60-h60-p" }, { "url": "https://x/a=w120-h120-p" }] } } },
                "flexColumns": [text("Bad Bunny"), { "musicResponsiveListItemFlexColumnRenderer": { "text": {
                    "runs": [{ "text": "Artista" }, { "text": " • " }, { "text": "154\u{a0}M usuarios mensuales" }] } } }]
            }},
            row("vid", "No es un artista", "", "1:00")
        ]});
        assert_eq!(
            parse_artists(&v),
            vec![Artist { id: "UC1".into(), name: "Bad Bunny".into(), info: "154 M usuarios mensuales".into(), photo: "https://x/a=w226-h226-p".into() }]
        );
        assert!(parse_artists(&json!({})).is_empty());
    }

    #[test]
    fn reads_tracks() {
        let v = json!([row("a", "MONACO", "Bad Bunny", "4:27"), row("b", "Me fui", "", "1:02:03"), { "musicResponsiveListItemRenderer": { "flexColumns": [text("No disponible")] } }]);
        let t = tracks(&v, "Bad Bunny");
        assert_eq!(t.len(), 2);
        assert_eq!((t[0].artist.as_str(), t[0].duration), ("Bad Bunny", Some(267.0)));
        assert_eq!((t[1].artist.as_str(), t[1].duration), ("Bad Bunny", Some(3723.0)));
        assert_eq!(seconds(""), None);
    }

    #[test]
    fn drops_repeated_songs_but_keeps_versions() {
        let mut s = Seen::default();
        assert_eq!(s.only_new(vec![track("a", "¿Cuál es tu plan?", Some(200.0)), track("a", "Otra", None)]).len(), 1);
        // El mismo tema en un recopilatorio
        assert!(s.only_new(vec![track("b", "CUAL ES TU PLAN", Some(203.0))]).is_empty());
        // Otra canción con el mismo título, y una versión en directo
        assert_eq!(s.only_new(vec![track("c", "Cuál es tu plan", Some(90.0)), track("d", "¿Cuál es tu plan? (Live)", Some(200.0))]).len(), 2);
        // Títulos sin letras: no se pueden comparar
        assert_eq!(s.only_new(vec![track("e", "...", None), track("f", "???", None)]).len(), 2);
    }

    #[test]
    fn title_key_ignores_remasters_and_guests() {
        assert_eq!(title_key("Somebody to Love (Remastered 2011)"), "somebody to love");
        assert_eq!(title_key("La Noche de Anoche [feat. ROSALÍA] (Remix)"), "la noche de anoche remix");
        assert_eq!(title_key("Love of My Life (Live)"), "love of my life live");
        assert_eq!(title_key("Sin cerrar (feat"), "sin cerrar feat");
        assert_eq!(title_key("Raro ) ( al revés"), "raro al reves");
    }

    #[test]
    fn finds_lists_and_releases() {
        let item = |id: &str| json!({ "musicTwoRowItemRenderer": { "navigationEndpoint": { "browseEndpoint": { "browseId": id } } } });
        let v = json!({
            "musicShelfRenderer": { "bottomEndpoint": { "browseEndpoint": { "browseId": "VLOL" } } },
            "x": [item("MPREb_1"), item("VLPL"), item("MPREb_1"), item("MPREb_2")],
            "continuationCommand": { "token": "sig" }
        });
        assert_eq!(songs_list(&v).as_deref(), Some("VLOL"));
        assert_eq!(releases(&v), vec!["MPREb_1", "MPREb_2"]);
        assert_eq!(next_page(&v).as_deref(), Some("sig"));
        assert_eq!(songs_list(&json!({})), None);
    }

    /// Contra YouTube Music de verdad: `cargo test real_artist -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_artist() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        for q in std::env::var("ARTISTAS").unwrap_or_else(|_| "bad bunny".into()).split(',') {
            let a = find(q).expect("sin artista");
            println!("{a:?}");
            let (tx, rx) = std::sync::mpsc::channel();
            let t0 = std::time::Instant::now();
            load(&a, &tx, || {});
            drop(tx);
            let mut n = 0;
            for u in rx {
                match u {
                    Update::Tracks(l) => {
                        n += l.len();
                        l.iter().for_each(|t| println!("  {} · {} · {:?}", t.title, t.artist, t.duration));
                    }
                    Update::Progress(..) => {}
                    Update::Done { missing } => println!("{q}: {n} canciones, {missing} discos sin leer, {:?}", t0.elapsed()),
                    Update::Failed(e) => panic!("{e}"),
                }
            }
            assert!(n > 20);
        }
    }
}
