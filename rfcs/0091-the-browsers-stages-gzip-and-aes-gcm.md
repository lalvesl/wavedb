# RFC 0091 — A gzip stage for the browser

- **Status:** Implemented (opened 2026-12-03, built the same day)
- **Builds on:** [RFC 0090] (the stages of the wire's pipelines and their
  order), the pipelines of `wavedb-wire` (`docs/wire_format.md`)
- **Crates:** `wavedb-wire` (feature `compress-gzip`), then `wavedb-wasm`
- **Code:** `crates/wavedb-wire/src/pipe/` (a stage beside
  `zip.rs`), `crates/wavedb-wire/Cargo.toml`, `docs/wire_format.md`

## Summary

A second compression stage, gzip, behind a feature `compress-gzip`:
`encode(&v).compress_gzip()` and `decode(&b).decompress_gzip()`. It takes
zstd's place in the stage order — compress, encrypt, crc32 — and a
pipeline compresses with one or the other, never both. The wasm build
compresses with gzip alone: zstd in wasm is not dependable yet, and gzip is
what the browser itself speaks (`CompressionStream("gzip")`).

## Design

### §1 The stage

- `compress_gzip()` on `Encode`, `decompress_gzip()` on `Decode`, at any
  position of the chain, once — as `compress()`/`decompress()` are.
- **One codec a pipeline:** the compression type-state says which codec,
  so `compress()` and `compress_gzip()` on one chain do not compile, nor
  `decompress_gzip()` over a zstd chain.
- **The order is RFC 0090's:** compress (zstd or gzip) → encrypt → crc32
  on the way out, the reverse on the way in.
- **The frame is plain gzip** (RFC 1952): what the browser's
  `CompressionStream("gzip")` writes and `DecompressionStream("gzip")`
  reads, so a later browser-native path reads the same bytes. Its trailer
  holds the size (mod 2^32): the decompressor allocates the output once;
  a size past `u32` is refused, as zstd's capacity is.
- **Pure Rust:** `flate2` on its `miniz_oxide` backend (MIT/Apache-2.0),
  which builds for wasm.
- Failures are errors of their own (`Error::Compress` / `Error::Decompress`,
  as zstd's).

### §2 The browser

`wavedb-wasm` builds `wavedb-wire` with `compress-gzip` and without
`compress`; zstd stays off its tree. The browser's own APIs
(`CompressionStream`) are a later step.

## Not in this RFC

Using gzip on the node (pages stay zstd); dictionaries; levels beyond a
default and an `_at(level)` twin, if `compress_at` has one.

[RFC 0090]: 0090-an-encrypt-stage-in-the-wire-pipelines.md

## Built

- Feature `compress-gzip` (off by default): `flate2` 1.1 with
  `default-features = false, features = ["rust_backend"]` (`miniz_oxide`, no
  C zlib), a workspace dependency. `crates/wavedb-wire/src/pipe/gzip.rs`.
- `Encode::compress_gzip()` / `compress_gzip_at(level: i32)` (0 through 9,
  clamped; `GZIP_LEVEL` 6, flate2's default) and
  `Decode::decompress_gzip()`, once, at any position.
- **One codec a pipeline is a type.** The compression type-state is `Off`,
  `On` (zstd, as before) or the new `Gzip`; the sealed trait `Codec`
  (`compress`/`decompress`) is implemented by `On` and `Gzip`, and
  `to_bytes` / `bytes` are written once over it. `compress()` exists only
  while the state is `Off`, so a second codec has no method to call
  (`compile_fail` doc tests on `Codec`, under both features).
- Terminals after `decompress_gzip`: `value`, `wire`, `bytes`; no `view`.
- Errors: `Error::Compress` / `Error::Decompress` are shared with zstd; only
  their messages and docs lost the word zstd. A frame under 18 bytes, a
  damaged or cut member and a foreign frame are all `Decompress` (never
  `UnexpectedEof`: that is the CRC's, under `checked()`). The output is
  allocated once from the trailer's ISIZE, which is a `u32` by construction,
  so "a size past `u32`" cannot occur; instead a size no deflate stream
  could fill (over 1032 times the frame) is refused before allocating, and
  the length that came out is checked.
- `wavedb-wasm` takes `wavedb-wire` with `compress-gzip` (wasm32 target
  dependency) and never `compress`; `cargo tree` shows `miniz_oxide` and no
  `zstd` there. Nothing in the browser build calls a pipeline yet: the
  feature is what the later IndexedDB and `CompressionStream` work builds on.
