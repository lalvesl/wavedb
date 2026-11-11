# RFC 0090 — An encrypt stage in the wire pipelines

- **Status:** Implemented (opened 2026-12-03; the stage and the scrub's `verify()` terminal built the same day)
- **Builds on:** [RFC 0003] (the wire format), the pipelines of
  `wavedb-wire` (`encode(&v).checked().compress()`, `docs/wire_format.md`,
  "Framing: checked, compressed and encrypted")
- **Crates:** `wavedb-wire` (feature `encrypt`)
- **Code:** `crates/wavedb-wire/src/pipe.rs`,
  `crates/wavedb-wire/src/pipe/` (a stage beside `zip.rs`),
  `docs/wire_format.md`

## Summary

A third stage in the wire's pipelines, behind a feature `encrypt`:
AES-256-GCM-SIV over the bytes, between the compression and the CRC. The
stages always apply in one order, whatever order the calls name them:

```
write: [stack][heap] → compress → encrypt → crc32
read:  crc32 → decrypt → decompress → [stack][heap]

encode(&v).compress().encrypt(&key, nonce).checked().to_bytes()?
decode(&bytes).checked().decrypt(&key).decompress().value::<T>()?
```

This RFC is the wire's stage only: where a key comes from, and the store
encrypting its pages, are later work.

## Motivation

Pages leave the node: to its disk, and to an object store run by someone
else. Encrypting them is the store's choice; the wire is where a value
becomes bytes, so the stage belongs beside `compress` and `checked`, and
any caller — a page, a pack, a header — takes it the same way.

## Design

### §1 The order, and why the CRC is last

- **Compress before encrypt:** ciphertext does not compress.
- **The CRC over the ciphertext, last:** the CRC checks the bytes as
  stored, so a scrub can verify every page — and compare a page's copies
  on disk and in the object store, to tell the broken one from the sound
  one — **without the key**. The AEAD tag already detects corruption for a
  reader holding the key; the CRC is kept for the scrub (and redundancy
  across disk and object store, later).
- **The scrub's read is a terminal:** `decode(&b).checked().verify()`
  checks the CRC of the frame as stored and nothing else — no key, no
  decompression, no decode — and says whether the bytes are sound.

### §2 The cipher: AES-256-GCM-SIV

- **Authenticated** (an AEAD): a tampered or corrupted ciphertext fails to
  decrypt, it never yields wrong plaintext.
- **Nonce-misuse resistant:** pages are rewritten all the time; with plain
  GCM a nonce repeated under one key leaks the keystream and lets an
  attacker forge. With GCM-SIV a repeat reveals only that two plaintexts
  were equal.
- **Pure Rust:** RustCrypto's `aes-gcm-siv` (MIT/Apache-2.0), the family
  `wavedb-platform` already uses for SigV4; it uses the CPU's AES
  instructions where there are some.

### §3 The frame

```
[ nonce 12 B ][ ciphertext ][ tag 16 B ]
```

28 bytes a buffer. The nonce travels in the frame, so a reader needs only
the key.

### §4 Key and nonce come from the caller

`wavedb-wire` sits below `wavedb-platform` and takes no entropy of its own
(entropy goes through the platform seam). So `encrypt(&key, nonce)` takes
both: a key of 32 bytes (a type of its own, not a bare array) and a nonce
of 12. The store will draw a nonce from `platform::rand` per write (GCM-SIV
makes a repeat harmless, not desired). `decrypt(&key)` reads the nonce from
the frame.

### §5 The stage in the pipelines

- `Encode` gains a type-state parameter for the stage, as `Crc` and `Zip`
  are: `encrypt` once, in any call position; `to_bytes()` applies the
  stages in §1's order and returns a `Result` when it encrypts.
- `Decode` gains `decrypt(&key)`: `value`, `wire` and `bytes` as after
  `decompress` (the plaintext needs an owner, so no `view` straight from
  ciphertext — `wire()` then `view()`).
- A failed authentication is an error of its own, `Error::Decrypt`, never
  a CRC or wire error.
- The feature is off by default; a build without it compiles none of it.

## Not in this RFC

- **Associated data** (binding a ciphertext to its address and slot, so a
  sound page copied elsewhere fails): wanted, later.
- **The key**: where it lives (`StoreOptions`, the `MANIFEST`), rotation,
  and the store encrypting its pages, packs and headers.
- **The browser**: the wasm target will use the browser's own APIs — the
  WebCrypto for encryption and gzip through `CompressionStream` for
  compression (zstd in wasm is not dependable yet). The WebCrypto offers
  AES-GCM, not GCM-SIV: what the browser stores in IndexedDB is its own
  format, never a node's page, so the two need not match.
- **Streaming** (a chunked AEAD, a seekable zstd): a page is bounded and
  read whole.

[RFC 0003]: 0003-wavewire-wire-format.md

## Built

- `crates/wavedb-wire/src/pipe/crypt.rs`: `EncryptionKey` (32 bytes, zeroed
  on drop through `zeroize`, a redacted `Debug`), `Nonce` (12 bytes), and
  the two functions over `aes-gcm-siv` 0.12 (no associated data).
- `Encode` and `Decode` gained a third type-state parameter (`Enc`);
  `Decode` moved to `pipe/decode.rs`. `to_bytes` applies compress, encrypt,
  crc32 by the type, so the order of the calls is irrelevant.
- `Error::Decrypt` (wrong key, damaged bytes, a frame under 28 bytes) and
  `Error::Encrypt` (a plaintext too long for the cipher), both under the
  feature. A CRC fault is still `CrcMismatch` and is found first.
- A scrub needs no key: the CRC is over the frame as stored. `Decode::verify()`
  (feature `validation`) is its terminal: after `checked()`, in any
  combination with `decrypt`, `decompress` or `decompress_gzip` (all ignored:
  no key, nothing decrypted, decompressed or decoded), it returns `Ok(())` when
  the CRC matches the frame as stored, `Error::CrcMismatch` or
  `Error::UnexpectedEof` (too short for a CRC) otherwise.
