//! Indenting compact JSON, as a stream over its text.
//!
//! A decoded body arrives as JSON text already written (a `u128` stays
//! whole, which a `serde_json::Value` could not hold), so the document is
//! indented by reading its text, not by re-serializing a tree: two spaces a
//! level, `key: value`, empty objects and arrays on one line.

use std::io::{self, Write};

fn newline<W: Write>(out: &mut W, depth: usize) -> io::Result<()> {
    out.write_all(b"\n")?;
    for _ in 0..depth {
        out.write_all(b"  ")?;
    }
    Ok(())
}

/// Write `compact` (valid JSON without whitespace outside strings) indented.
///
/// # Errors
/// The writer's.
pub fn reindent<W: Write>(compact: &[u8], out: &mut W) -> io::Result<()> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut at = 0;
    while let Some(&b) = compact.get(at) {
        at += 1;
        if in_string {
            out.write_all(&[b])?;
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                out.write_all(&[b])?;
            }
            b'{' | b'[' => {
                out.write_all(&[b])?;
                if matches!(compact.get(at), Some(b'}' | b']')) {
                    out.write_all(&[compact[at]])?;
                    at += 1;
                } else {
                    depth += 1;
                    newline(out, depth)?;
                }
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                newline(out, depth)?;
                out.write_all(&[b])?;
            }
            b',' => {
                out.write_all(b",")?;
                newline(out, depth)?;
            }
            b':' => out.write_all(b": ")?,
            _ => out.write_all(&[b])?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::reindent;

    fn pretty(text: &str) -> String {
        let mut out = Vec::new();
        reindent(text.as_bytes(), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn objects_and_arrays_indent_two_spaces_a_level() {
        assert_eq!(
            pretty(r#"{"a":1,"b":[2,{"c":null}]}"#),
            "{\n  \"a\": 1,\n  \"b\": [\n    2,\n    {\n      \"c\": null\n    }\n  ]\n}"
        );
    }

    #[test]
    fn empty_containers_and_awkward_strings_stay_whole() {
        assert_eq!(
            pretty(r#"{"a":[],"b":{},"c":"x,{:\"}]"}"#),
            "{\n  \"a\": [],\n  \"b\": {},\n  \"c\": \"x,{:\\\"}]\"\n}"
        );
    }

    #[test]
    fn a_number_past_64_bits_is_untouched() {
        assert_eq!(
            pretty("[340282366920938463463374607431768211455]"),
            "[\n  340282366920938463463374607431768211455\n]"
        );
    }
}
