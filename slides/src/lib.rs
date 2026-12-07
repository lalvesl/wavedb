//! Renders the talk deck in `docs/presentation/` as one HTML page.
//!
//! Plain string scanning, no template engine:
//! * `{{./path}}` is an include tag (file contents, recursive, depth-limited);
//! * `{{some.key}}` is a translation tag (value from `locales/<lang>.toml`).
//!
//! Includes are expanded first, then translations.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

/// The language used when none is requested and as the translation fallback.
pub const DEFAULT_LANG: &str = "pt-BR";

/// Includes nested deeper than this are replaced by an error comment.
pub const MAX_INCLUDE_DEPTH: usize = 8;

/// Flattened translations: dotted key (`waves.title`) to raw HTML fragment.
pub type Strings = HashMap<String, String>;

/// Why a page could not be rendered.
#[derive(Debug)]
pub enum RenderError {
    /// No `locales/<lang>.toml` for the requested language.
    UnknownLanguage(String),
    /// A deck file is missing or malformed.
    Deck(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownLanguage(l) => write!(f, "unknown language `{l}`"),
            Self::Deck(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for RenderError {}

#[derive(Debug, Deserialize)]
struct Face {
    href: String,
}

/// The parts of `deck.json` the page needs.
#[derive(Debug, Deserialize)]
pub struct Deck {
    pub title: String,
    pub order: Vec<String>,
    #[serde(default)]
    faces: serde_json::Map<String, serde_json::Value>,
}

impl Deck {
    /// Reads `<dir>/deck.json`.
    pub fn load(dir: &Path) -> Result<Self, RenderError> {
        let path = dir.join("deck.json");
        let text = std::fs::read_to_string(&path).map_err(|e| {
            RenderError::Deck(format!("{}: {e}", path.display()))
        })?;
        serde_json::from_str(&text)
            .map_err(|e| RenderError::Deck(format!("{}: {e}", path.display())))
    }

    /// Font stylesheet links, in the order of `deck.json`.
    #[must_use]
    pub fn font_links(&self) -> String {
        let mut out = String::new();
        for face in self.faces.values() {
            if let Ok(face) = serde_json::from_value::<Face>(face.clone()) {
                let _ = writeln!(
                    out,
                    "<link rel=\"stylesheet\" href=\"{}\">",
                    escape(&face.href)
                );
            }
        }
        out
    }
}

/// HTML-escapes text placed in an attribute or element body.
#[must_use]
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Only plain tag-like language names (`pt-BR`, `en`) are accepted.
#[must_use]
pub fn valid_lang(lang: &str) -> bool {
    !lang.is_empty()
        && lang.len() <= 16
        && lang
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Resolves `rel` under `root`, rejecting absolute paths and any escape
/// (`..` components, or a symlink leading outside).
pub fn resolve_inside(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(format!("absolute path `{rel}` is not allowed"));
    }
    for c in rel_path.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => {
                return Err(format!("path `{rel}` escapes the deck directory"));
            }
        }
    }
    let full = root.join(rel_path);
    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let canon = full.canonicalize().map_err(|e| format!("`{rel}`: {e}"))?;
    if canon.starts_with(&canon_root) {
        Ok(canon)
    } else {
        Err(format!("path `{rel}` escapes the deck directory"))
    }
}

/// A piece of source: plain text or a `{{...}}` tag.
enum Piece<'a> {
    Text(&'a str),
    /// The trimmed inside of the tag, and its raw form (kept when the tag
    /// is left as it was).
    Tag(&'a str, &'a str),
}

fn pieces(src: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else {
            break;
        };
        out.push(Piece::Text(&rest[..open]));
        out.push(Piece::Tag(
            after[..close].trim(),
            &rest[open..open + 2 + close + 2],
        ));
        rest = &after[close + 2..];
    }
    out.push(Piece::Text(rest));
    out
}

/// A comment that cannot break out of itself.
fn error_comment(msg: &str) -> String {
    format!("<!-- slides error: {} -->", msg.replace("--", "- -"))
}

/// Expands every `{{./path}}` tag, recursively.
#[must_use]
pub fn expand_includes(src: &str, root: &Path) -> String {
    expand_at(src, root, 0)
}

fn expand_at(src: &str, root: &Path, depth: usize) -> String {
    let mut out = String::with_capacity(src.len());
    for p in pieces(src) {
        match p {
            Piece::Text(t) => out.push_str(t),
            Piece::Tag(tag, _) if tag.starts_with("./") => {
                let result = if depth >= MAX_INCLUDE_DEPTH {
                    Err(format!(
                        "include depth limit ({MAX_INCLUDE_DEPTH}) reached at `{tag}`"
                    ))
                } else {
                    resolve_inside(root, tag)
                        .and_then(|p| {
                            std::fs::read_to_string(&p)
                                .map_err(|e| format!("`{tag}`: {e}"))
                        })
                        .map(|body| expand_at(&body, root, depth + 1))
                };
                match result {
                    Ok(body) => out.push_str(&body),
                    Err(msg) => {
                        eprintln!("slides: include error: {msg}");
                        out.push_str(&error_comment(&msg));
                    }
                }
            }
            Piece::Tag(_, raw) => out.push_str(raw),
        }
    }
    out
}

/// Flattens a locale file: one table per slide id plus `[deck]`, to dotted keys.
pub fn flatten_toml(src: &str) -> Result<Strings, String> {
    let value: toml::Value = src.parse().map_err(|e| format!("{e}"))?;
    let mut out = Strings::new();
    flatten_into("", &value, &mut out);
    Ok(out)
}

fn flatten_into(prefix: &str, v: &toml::Value, out: &mut Strings) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_into(&key, v, out);
            }
        }
        toml::Value::String(s) => {
            out.insert(prefix.to_owned(), s.clone());
        }
        other => {
            out.insert(prefix.to_owned(), other.to_string());
        }
    }
}

/// Replaces every `{{key}}` with its value: the requested language first,
/// then `fallback` (warning), else the tag stays visible (warning).
#[must_use]
pub fn translate(
    src: &str,
    lang: &str,
    strings: &Strings,
    fallback: &Strings,
) -> String {
    let mut out = String::with_capacity(src.len());
    for p in pieces(src) {
        match p {
            Piece::Text(t) => out.push_str(t),
            Piece::Tag(key, raw) => {
                if let Some(v) = strings.get(key) {
                    out.push_str(v);
                } else if let Some(v) = fallback.get(key) {
                    eprintln!(
                        "slides: `{key}` missing in {lang}, using {DEFAULT_LANG}"
                    );
                    out.push_str(v);
                } else {
                    eprintln!("slides: `{key}` missing in every language");
                    out.push_str(raw);
                }
            }
        }
    }
    out
}

fn load_strings(dir: &Path, lang: &str) -> Result<Strings, String> {
    let path = dir.join("locales").join(format!("{lang}.toml"));
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    flatten_toml(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Renders the whole page for `lang`, reading everything from disk.
pub fn render_page(dir: &Path, lang: &str) -> Result<String, RenderError> {
    if !valid_lang(lang)
        || !dir.join("locales").join(format!("{lang}.toml")).is_file()
    {
        return Err(RenderError::UnknownLanguage(lang.to_owned()));
    }
    let strings = load_strings(dir, lang).map_err(RenderError::Deck)?;
    let fallback = if lang == DEFAULT_LANG {
        strings.clone()
    } else {
        load_strings(dir, DEFAULT_LANG).unwrap_or_default()
    };
    let deck = Deck::load(dir)?;

    let mut slides = String::new();
    for id in &deck.order {
        match resolve_inside(&dir.join("slides"), &format!("{id}.html"))
            .and_then(|p| {
                std::fs::read_to_string(&p)
                    .map_err(|e| format!("slide `{id}`: {e}"))
            }) {
            Ok(s) => {
                slides.push_str(&s);
                if !s.ends_with('\n') {
                    slides.push('\n');
                }
            }
            Err(msg) => {
                eprintln!("slides: {msg}");
                slides.push_str(&error_comment(&msg));
                slides.push('\n');
            }
        }
    }

    let template = std::fs::read_to_string(dir.join("index.html"))
        .map_err(|e| RenderError::Deck(format!("index.html: {e}")))?;
    let page = template
        .replace("{{@lang}}", lang)
        .replace("{{@title}}", &escape(&deck.title))
        .replace("{{@fonts}}", &deck.font_links())
        .replace("{{@slides}}", &slides);
    let page = expand_includes(&page, dir);
    Ok(translate(&page, lang, &strings, &fallback))
}

#[cfg(test)]
mod tests;
