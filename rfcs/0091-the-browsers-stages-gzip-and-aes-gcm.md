# RFC 0091 — The browser's stages: gzip and AES-GCM

- **Status:** Implemented (opened 2026-12-03, built the same day)
- **Builds on:** [RFC 0090] (the stages of the wire's pipelines and their
  order), the pipelines of `wavedb-wire` (`docs/wire_format.md`)
- **Crates:** `wavedb-wire` (features `compress-gzip`, `encrypt-gcm`), then `wavedb-wasm`
- **Code:** `crates/wavedb-wire/src/pipe/` (a stage beside
  `zip.rs`), `crates/wavedb-wire/Cargo.toml`, `docs/wire_format.md`

## Summary

A second compression stage, gzip, behind a feature `compress-gzip`:
`encode(&v).compress_gzip()` and `decode(&b).decompress_gzip()`. It takes
zstd's place in the stage order — compress, encrypt, crc32 — and a
pipeline compresses with one or the other, never both. The wasm build
compresses with gzip alone: zstd in wasm is not dependable yet, and gzip is
what the browser itself speaks (`CompressionStream("gzip")`). A third,
AES-256-GCM, joins them in §3: the browser's cipher, beside RFC 0090's
GCM-SIV.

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

`wavedb-wasm` builds `wavedb-wire` with `compress-gzip` and `encrypt-gcm`
(§3) and without `compress` and `encrypt`; zstd and GCM-SIV stay off its
tree. The browser's own APIs (`CompressionStream`, the WebCrypto) are a
later step.

### §3 A second cipher: AES-256-GCM

The browser encrypts through the WebCrypto, which has AES-GCM and not
GCM-SIV. So a second cipher, behind a feature `encrypt-gcm`, named by its
algorithm as `compress_gzip` is by its codec:

```
encode(&v).compress_gzip().encrypt_gcm(&key, nonce).checked().to_bytes()?
decode(&b).checked().decrypt_gcm(&key).decompress_gzip().value::<T>()?
```

- **The same frame and the same place** as RFC 0090: `[nonce 12 B]
  [ciphertext][tag 16 B]`, no associated data; compress → encrypt → crc32,
  whatever the order of the calls. The key is the same `EncryptionKey`, the
  nonce the same `Nonce`.
- **One cipher a pipeline**: the encryption type-state names the cipher
  (`On` is GCM-SIV, `Gcm` is GCM), so `encrypt` with `encrypt_gcm`, or
  `decrypt` with `decrypt_gcm`, on one chain do not compile.
- **Disk, the object store and every node-side use stay on `encrypt`**
  (GCM-SIV). GCM is for what the browser stores in IndexedDB, its own format
  that is never a node's page.
- **The nonce is the caller's, and it must be fresh.** GCM is **not**
  nonce-misuse resistant: a nonce repeated under one key leaks the keystream
  and lets an attacker forge. Every write draws a new random 96-bit nonce
  (the browser's `crypto.getRandomValues`); the API says so. (GCM-SIV makes a
  repeat harmless, GCM does not.)
- **Pure Rust for now:** RustCrypto's `aes-gcm` (MIT/Apache-2.0) and
  `zeroize`, so the stage runs and tests natively and in wasm. A GCM frame
  and a GCM-SIV frame do not decrypt as each other (`Error::Decrypt`).
- Errors and terminals are RFC 0090's: `Error::Decrypt` / `Error::Encrypt`;
  `value`, `wire`, `bytes` after the decrypt, no `view`; `verify()` ignores
  the cipher.

## Not in this RFC

Using gzip or GCM on the node (pages stay zstd and GCM-SIV); dictionaries;
levels beyond a default and an `_at(level)` twin; **binding the stages to
the browser's own APIs**: the WebCrypto (`SubtleCrypto`, async) and
`CompressionStream` / `DecompressionStream`, which will replace these pure
Rust bodies in the browser build behind the same frames; associated data.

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
- `wavedb-wasm` takes `wavedb-wire` with `compress-gzip` and `encrypt-gcm`
  (wasm32 target dependency) and never `compress` or `encrypt`; `cargo tree`
  shows `miniz_oxide` and `aes-gcm` there, and no `zstd` nor `aes-gcm-siv`.
  Nothing in the browser build calls a pipeline yet: the features are what
  the later IndexedDB, `CompressionStream` and WebCrypto work builds on.

### Built: AES-256-GCM (§3)

- Feature `encrypt-gcm` (off by default): `aes-gcm` 0.11 (`aes`, `alloc`;
  the RustCrypto family of `aes-gcm-siv`) and `zeroize`, a workspace
  dependency. `pipe/gcm.rs` beside `pipe/siv.rs` (RFC 0090's cipher moved out
  of `crypt.rs`, which keeps what both share: `EncryptionKey`, `Nonce`,
  sizes).
- `Encode::encrypt_gcm(&key, nonce)` and `Decode::decrypt_gcm(&key)`, any
  position, once. The encryption type-state is `Off`, `On` (GCM-SIV) or the
  new `Gcm`; the sealed trait `Cipher` (`encrypt`/`decrypt`) is implemented
  by `On` and `Gcm`, and the encrypting `to_bytes` and the decrypting
  `bytes` are written once over it. `compile_fail` doc tests on `Cipher`
  cover SIV with GCM in both orders, encode and decode.
- The frame is RFC 0090's; a test checks the ciphertext and tag equal
  RustCrypto's own `Aes256Gcm`. A GCM frame under `decrypt` (and a SIV
  frame under `decrypt_gcm`) is `Error::Decrypt`.
- The nonce warning is on `encrypt_gcm`, on `Nonce` and on `Cipher`.
