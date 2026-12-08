//! The extraction proof: the rendered pt-BR page, section by section, equals
//! the slides as they were before text moved into `locales/pt-BR.toml`.

use std::path::Path;

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sections(page: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = page;
    while let Some(start) = rest.find("<section") {
        let tail = &rest[start..];
        let end = tail.find("</section>").expect("unclosed section")
            + "</section>".len();
        out.push(&tail[..end]);
        rest = &tail[end..];
    }
    out
}

fn id_of(section: &str) -> &str {
    let at = section.find("id=\"").expect("section without id") + 4;
    let tail = &section[at..];
    &tail[..tail.find('"').unwrap()]
}

#[test]
fn rendered_slides_equal_the_golden_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let page = slides::render_page(&root.join("../docs/presentation"), "pt-BR")
        .unwrap();
    assert!(!page.contains("{{"), "a tag was left unresolved");
    let found = sections(&page);
    assert_eq!(found.len(), 34);
    for s in found {
        let id = id_of(s);
        let golden = std::fs::read_to_string(
            root.join("tests/golden").join(format!("{id}.html")),
        )
        .unwrap_or_else(|e| panic!("golden for `{id}`: {e}"));
        assert_eq!(normalize(s), normalize(&golden), "slide `{id}` differs");
    }
}
