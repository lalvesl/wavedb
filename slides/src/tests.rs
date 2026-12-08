use std::fs;
use std::path::PathBuf;

use super::*;

/// A fresh directory per test, removed on drop.
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir()
            .join(format!("slides-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn write(&self, rel: &str, body: &str) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn strings(pairs: &[(&str, &str)]) -> Strings {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn include_is_replaced_by_the_file_contents() {
    let t = Tmp::new("include");
    t.write("partials/a.svg", "<svg/>");
    assert_eq!(expand_includes("x{{./partials/a.svg}}y", &t.0), "x<svg/>y");
}

#[test]
fn includes_nest() {
    let t = Tmp::new("nested");
    t.write("a.html", "A[{{./b.html}}]");
    t.write("b.html", "B");
    assert_eq!(expand_includes("{{./a.html}}", &t.0), "A[B]");
}

#[test]
fn include_depth_is_limited() {
    let t = Tmp::new("depth");
    t.write("loop.html", "{{./loop.html}}");
    let out = expand_includes("{{./loop.html}}", &t.0);
    assert!(
        out.contains("<!-- slides error: include depth limit"),
        "{out}"
    );
}

#[test]
fn include_escaping_the_directory_is_rejected() {
    let t = Tmp::new("escape");
    t.write("inner/ok.html", "ok");
    t.write("secret.txt", "TOPSECRET");
    let root = t.0.join("inner");
    let out = expand_includes("{{./../secret.txt}}", &root);
    assert!(out.contains("slides error"), "{out}");
    assert!(!out.contains("TOPSECRET"), "{out}");
}

#[test]
fn absolute_include_path_is_rejected() {
    let t = Tmp::new("absolute");
    let out = expand_includes("{{./../x}}{{/etc/passwd}}", &t.0);
    // the second tag is a translation tag, not an include: left for translate
    assert!(out.contains("{{/etc/passwd}}"));
    assert!(resolve_inside(&t.0, "/etc/passwd").is_err());
}

#[test]
fn missing_include_leaves_a_visible_error() {
    let t = Tmp::new("missing-include");
    let out = expand_includes("{{./nope.html}}", &t.0);
    assert!(out.starts_with("<!-- slides error:"), "{out}");
}

#[test]
fn translation_tag_is_replaced_raw() {
    let s = strings(&[("waves.title", "A <b>onda</b>")]);
    assert_eq!(
        translate("<h2>{{waves.title}}</h2>", "pt-BR", &s, &s),
        "<h2>A <b>onda</b></h2>"
    );
}

#[test]
fn translation_tag_tolerates_inner_spaces() {
    let s = strings(&[("a.b", "x")]);
    assert_eq!(translate("{{ a.b }}", "en", &s, &s), "x");
}

#[test]
fn missing_key_falls_back_to_the_default_language() {
    let en = strings(&[("a.one", "one")]);
    let pt = strings(&[("a.one", "um"), ("a.two", "dois")]);
    assert_eq!(translate("{{a.one}} {{a.two}}", "en", &en, &pt), "one dois");
}

#[test]
fn key_missing_everywhere_stays_visible() {
    let s = strings(&[]);
    assert_eq!(translate("a {{no.key}} b", "en", &s, &s), "a {{no.key}} b");
}

#[test]
fn toml_tables_flatten_to_dotted_keys() {
    let s = flatten_toml("[deck]\nx = \"1\"\n[waves]\ntitle = \"T\"\nnotes = \"\"\"\\\nN\\\n\"\"\"\n")
        .unwrap();
    assert_eq!(s["deck.x"], "1");
    assert_eq!(s["waves.title"], "T");
    assert_eq!(s["waves.notes"], "N");
}

#[test]
fn lang_names_are_restricted() {
    assert!(valid_lang("pt-BR"));
    assert!(valid_lang("en"));
    assert!(!valid_lang("../x"));
    assert!(!valid_lang(""));
}

#[test]
fn unknown_language_is_not_found() {
    let t = Tmp::new("lang");
    t.write("locales/pt-BR.toml", "[deck]\n");
    assert!(matches!(
        render_page(&t.0, "xx"),
        Err(RenderError::UnknownLanguage(_))
    ));
}

#[test]
fn page_includes_then_translates_partials() {
    let t = Tmp::new("page");
    t.write("deck.json", r#"{"title":"T & U","order":["one"],"faces":{"f":{"href":"https://x/a?b=1&c=2"}}}"#);
    t.write("index.html", "<html lang=\"{{@lang}}\"><title>{{@title}}</title>{{@fonts}}{{@slides}}</html>");
    t.write(
        "slides/one.html",
        "<section>{{./partials/p.html}}{{one.a}}</section>",
    );
    t.write("partials/p.html", "[{{deck.x}}]");
    t.write(
        "locales/pt-BR.toml",
        "[deck]\nx = \"X\"\n[one]\na = \"A\"\n",
    );
    let out = render_page(&t.0, "pt-BR").unwrap();
    assert!(out.contains("<section>[X]A</section>"), "{out}");
    assert!(out.contains("<title>T &amp; U</title>"), "{out}");
    assert!(out.contains("href=\"https://x/a?b=1&amp;c=2\""), "{out}");
    assert!(out.contains("lang=\"pt-BR\""), "{out}");
}
