# slides

Serves the WaveDB talk deck (`docs/presentation/`) as a web page. A separate
package with its own `[workspace]`, excluded from the main workspace, so it can
use any dependency (actix-web, serde_json, toml).

## Run

```sh
nix develop -c cargo run --manifest-path slides/Cargo.toml -- \
  --dir docs/presentation --addr 127.0.0.1:8080
```

Both flags are optional (those are the defaults). Open `http://127.0.0.1:8080/`
(redirects to `/pt-BR/`). The page is rendered on every request: edit, press F5.

Routes: `GET /` redirects to `/pt-BR/`; `GET /{lang}/` is the page (404 when
`locales/{lang}.toml` does not exist); `GET /assets/…` serves files from the
deck directory (paths escaping it are refused).

Viewer keys: arrows / PageUp / PageDown move, Home / End jump. The slide number
lives in the URL hash (`#7`). Speaker notes (`<aside>`) are never shown.

## Tags

Plain string scanning, no template engine. Includes expand first, then
translations (so a partial can hold translation keys).

- **Include**: `{{./partials/cover-sea.svg}}` — starts with `./`, replaced by
  that file's contents, path relative to the deck directory. Recursive, depth
  limit 8; absolute paths and paths escaping the directory become a visible
  `<!-- slides error: … -->` comment (and a line on stderr).
- **Translation**: `{{waves.title}}` — anything else between `{{` and `}}`.
  Replaced by the value from `locales/<lang>.toml`, inserted raw (values are
  trusted HTML: `<b>`, `<br>`, `<span class="hi">`).

The page template `index.html` uses `{{@lang}}`, `{{@title}}`, `{{@fonts}}`
(from `deck.json` `faces`) and `{{@slides}}` (the slides in `deck.json`
`order`).

## Add a language

Copy `docs/presentation/locales/pt-BR.toml` to `locales/en.toml` and translate;
`/en/` then works. A key missing from `en.toml` falls back to `pt-BR` (warning
on stderr); a key missing everywhere stays visible as `{{key}}` (warning).
You can start with a partial file and fill it in. Locale files have one table
per slide id plus `[deck]` for shared strings; keys flatten to `waves.title`.
Numbers shown as text (`1.955.239`, `5,3×`) are strings too, so each language
formats its own.

## Where content lives

```
docs/presentation/
  deck.json        order, sections, font faces, title
  deck.css         styles
  index.html       page template
  slides/<id>.html one <section> per slide: markup and tags only
  partials/        shared SVG blocks (included by tag)
  locales/*.toml   every human-readable string, one file per language
  runtime/         viewer.js, viewer.css (scaling, keys, x-icon, x-connector)
  scripts/         perl generators of the SVG parts
```

## Tests

```sh
nix develop -c cargo test --manifest-path slides/Cargo.toml
```

`tests/golden.rs` renders `pt-BR` and compares every `<section>` with
`tests/golden/<id>.html` (the slides before their text moved to the locale
file), whitespace-normalised. Edited the pt-BR text on purpose? Update the
golden file with it.
