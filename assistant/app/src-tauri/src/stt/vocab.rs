//! Spell known terms the way the user writes them. Engines without a prompt
//! (Parakeet, Moonshine) hear "order service" or "Kubernet is"; this turns
//! them into `order-service` and `Kubernetes` when those are known terms:
//! the vocabulary setting plus the folder names in the projects folder.

use std::path::Path;

/// Lower-case letters and digits only: "order-service" and "Order service" agree.
fn compact(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The comma-separated vocabulary plus the repository folders in `projects`.
pub fn terms(vocabulary: &str, projects: &Path) -> Vec<String> {
    let mut out: Vec<String> =
        vocabulary.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect();
    if let Ok(entries) = std::fs::read_dir(projects) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() && !name.starts_with('.') {
                out.push(name);
            }
        }
    }
    out
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut row = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            row.push((prev[j] + usize::from(ca != *cb)).min(prev[j + 1] + 1).min(row[j] + 1));
        }
        prev = row;
    }
    prev[b.len()]
}

/// Replace runs of up to three recognized words that spell a known term,
/// exactly once spaces, hyphens and case are ignored, or with one wrong letter
/// for terms of seven letters or more.
pub fn correct(text: &str, terms: &[String]) -> String {
    let keys: Vec<(String, &String)> =
        terms.iter().map(|t| (compact(t), t)).filter(|(k, _)| k.chars().count() >= 4).collect();
    if keys.is_empty() {
        return text.to_string();
    }
    // Word spans: letters and digits, with inner apostrophes and hyphens.
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        let inner = (c == '\'' || c == '-') && start.is_some();
        match (c.is_alphanumeric() || inner, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                words.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        words.push((s, text.len()));
    }

    let mut out = String::new();
    let mut copied = 0;
    let mut i = 0;
    while i < words.len() {
        let mut matched = None;
        for n in (1..=3).rev() {
            if i + n > words.len() {
                continue;
            }
            let span = (words[i].0, words[i + n - 1].1);
            let heard = compact(&text[span.0..span.1]);
            let hit = keys.iter().find(|(k, _)| *k == heard).or_else(|| {
                keys.iter().find(|(k, _)| k.chars().count() >= 7 && distance(k, &heard) == 1)
            });
            if let Some((_, term)) = hit {
                matched = Some((n, span, *term));
                break;
            }
        }
        match matched {
            Some((n, (s, e), term)) => {
                out.push_str(&text[copied..s]);
                out.push_str(term);
                copied = e;
                i += n;
            }
            None => i += 1,
        }
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn joins_and_respells_known_terms() {
        let terms = t(&["order-service", "Kubernetes", "GitHub", "opencode", "jar-vis"]);
        assert_eq!(correct("Open the order service on git hub.", &terms), "Open the order-service on GitHub.");
        assert_eq!(correct("What Kubernet is namespace?", &terms), "What Kubernetes namespace?");
        assert_eq!(correct("Ask Open Code about Jar Vis", &terms), "Ask opencode about jar-vis");
    }

    #[test]
    fn leaves_other_words_alone() {
        let terms = t(&["Kubernetes", "api", "Rust"]);
        // Short terms need an exact match; unrelated words stay as heard.
        assert_eq!(correct("The rest of the API is fine.", &terms), "The rest of the API is fine.");
        assert_eq!(correct("Nothing to see here.", &terms), "Nothing to see here.");
        assert_eq!(correct("", &terms), "");
    }

    #[test]
    fn terms_include_project_folders() {
        let dir = std::env::temp_dir().join(format!("jarvis-vocab-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("billing-service")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        let found = terms("Kafka, Grafana", &dir);
        assert!(found.contains(&"Kafka".to_string()) && found.contains(&"billing-service".to_string()));
        assert!(!found.contains(&".hidden".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
