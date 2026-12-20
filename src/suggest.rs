//! Sugerencias del buscador (las mismas que ofrece YouTube al escribir).

pub fn fetch(q: &str) -> Vec<String> {
    let base = std::env::var("RUSTIFY_SUGGEST_BASE").unwrap_or_else(|_| "https://suggestqueries.google.com".into());
    let url = format!("{base}/complete/search");
    let Ok(mut resp) = ureq::get(&url)
        .query("client", "firefox")
        .query("ds", "yt")
        .query("hl", "es")
        .query("q", q)
        .header("User-Agent", "Mozilla/5.0")
        .call()
    else {
        return vec![];
    };
    let Ok(text) = resp.body_mut().read_to_string() else { return vec![] };
    parse(&text, q)
}

/// Respuesta: `["texto",["sugerencia 1","sugerencia 2",...]]`
pub fn parse(text: &str, q: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return vec![] };
    let q = q.trim().to_lowercase();
    v.get(1)
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s.to_lowercase() != q)
                .take(7)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_suggestions() {
        let r = parse(r#"["daft",["daft punk","daft punk get lucky","daft","  "]]"#, "Daft");
        assert_eq!(r, vec!["daft punk", "daft punk get lucky"]);
        assert!(parse("basura", "x").is_empty());
        assert!(parse("[]", "x").is_empty());
    }
}
