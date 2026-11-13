use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

use super::{Page, page};
use crate::{Error, GZIP_LEVEL, decode, encode};

const MAGIC: [u8; 3] = [0x1f, 0x8b, 0x08];

fn gunzip(frame: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    GzDecoder::new(frame).read_to_end(&mut raw).unwrap();
    raw
}

#[test]
fn a_gzip_pipeline_is_one_plain_gzip_member_and_nothing_else() {
    let p = page();
    let bytes = encode(&p).compress_gzip().to_bytes().unwrap();
    assert_eq!(bytes[..3], MAGIC, "the gzip magic and the deflate method");
    assert!(bytes.len() < encode(&p).to_bytes().len());
    assert_eq!(
        gunzip(&bytes),
        encode(&p).to_bytes(),
        "flate2's own reader agrees"
    );
    let trailer = bytes[bytes.len() - 4..].try_into().unwrap();
    let size = u32::from_le_bytes(trailer);
    assert_eq!(
        size as usize,
        encode(&p).to_bytes().len(),
        "ISIZE is the size"
    );
    assert_eq!(decode(&bytes).decompress_gzip().value::<Page>().unwrap(), p);
    assert_eq!(
        decode(&bytes).decompress_gzip().bytes().unwrap(),
        encode(&p).to_bytes()
    );
}

#[test]
fn a_member_flate2_wrote_decodes() {
    let p = page();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&encode(&p).to_bytes()).unwrap();
    let theirs = encoder.finish().unwrap();
    assert_eq!(
        decode(&theirs).decompress_gzip().value::<Page>().unwrap(),
        p
    );
}

#[test]
fn a_decompressed_wire_holds_its_own_buffer() {
    let p = page();
    let bytes = encode(&p).compress_gzip().to_bytes().unwrap();
    let wire = decode(&bytes).decompress_gzip().wire::<Page>().unwrap();
    drop(bytes);
    assert_eq!(wire.view().unwrap().name, p.name.as_str());
}

#[test]
fn a_level_is_the_writers_and_a_wild_one_is_clamped() {
    let p = page();
    let default = encode(&p).compress_gzip().to_bytes().unwrap();
    assert_eq!(
        default,
        encode(&p).compress_gzip_at(GZIP_LEVEL).to_bytes().unwrap()
    );
    for level in [0, 1, 9, 99, -5] {
        let bytes = encode(&p).compress_gzip_at(level).to_bytes().unwrap();
        assert_eq!(
            decode(&bytes).decompress_gzip().value::<Page>().unwrap(),
            p
        );
    }
    let stored = encode(&p).compress_gzip_at(0).to_bytes().unwrap();
    assert!(stored.len() > encode(&p).to_bytes().len(), "level 0 stores");
    let clamped = encode(&p).compress_gzip_at(99).to_bytes().unwrap();
    assert_eq!(clamped, encode(&p).compress_gzip_at(9).to_bytes().unwrap());
}

#[test]
fn an_empty_encoding_is_a_whole_member() {
    let bytes = encode(&()).compress_gzip().to_bytes().unwrap();
    assert_eq!(bytes[..3], MAGIC);
    assert_eq!(decode(&bytes).decompress_gzip().value::<()>(), Ok(()));
}

#[test]
fn bytes_that_are_no_member_do_not_decompress() {
    let plain = encode(&page()).to_bytes();
    assert_eq!(
        decode(&plain).decompress_gzip().value::<Page>(),
        Err(Error::Decompress)
    );
    assert_eq!(
        decode(&[]).decompress_gzip().bytes(),
        Err(Error::Decompress)
    );
}

#[cfg(feature = "compress")]
#[test]
fn a_zstd_frame_is_not_a_gzip_member_and_the_reverse() {
    let p = page();
    let zstd = encode(&p).compress().to_bytes().unwrap();
    let gzip = encode(&p).compress_gzip().to_bytes().unwrap();
    assert_eq!(
        decode(&zstd).decompress_gzip().bytes(),
        Err(Error::Decompress)
    );
    assert_eq!(decode(&gzip).decompress().bytes(), Err(Error::Decompress));
}

#[test]
fn a_corrupted_member_is_decompress() {
    let bytes = encode(&page()).compress_gzip().to_bytes().unwrap();
    let last = bytes.len() - 1;
    // The deflate body, the CRC32 and the size in the trailer.
    for at in [bytes.len() / 2, last - 7, last - 3, last] {
        let mut bad = bytes.clone();
        bad[at] ^= 0x10;
        assert_eq!(
            decode(&bad).decompress_gzip().bytes(),
            Err(Error::Decompress),
            "byte {at}"
        );
    }
}

#[test]
fn a_truncated_member_is_decompress_never_eof() {
    let bytes = encode(&page()).compress_gzip().to_bytes().unwrap();
    for keep in [bytes.len() - 3, bytes.len() / 2, 17, 10, 3, 1] {
        assert_eq!(
            decode(&bytes[..keep]).decompress_gzip().bytes(),
            Err(Error::Decompress),
            "kept {keep} bytes"
        );
    }
}

#[test]
fn a_trailer_claiming_more_than_deflate_can_hold_is_refused_unallocated() {
    let mut bytes = encode(&page()).compress_gzip().to_bytes().unwrap();
    let at = bytes.len() - 4;
    bytes[at..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        decode(&bytes).decompress_gzip().bytes(),
        Err(Error::Decompress)
    );
}

#[cfg(feature = "validation")]
mod checked {
    use super::{MAGIC, Page, page};
    use crate::{CRC_PREFIX_LEN, Error, decode, encode};

    #[test]
    fn the_crc_is_outside_the_member_and_any_order_is_the_same_bytes() {
        let p = page();
        let member = encode(&p).compress_gzip().to_bytes().unwrap();
        let a = encode(&p).checked().compress_gzip().to_bytes().unwrap();
        let b = encode(&p).compress_gzip().checked().to_bytes().unwrap();
        assert_eq!(a, b);
        assert_eq!(&a[CRC_PREFIX_LEN..], member.as_slice());
        assert_eq!(a[CRC_PREFIX_LEN..CRC_PREFIX_LEN + 3], MAGIC);
        let crc = crc32fast::hash(&member).to_le_bytes();
        assert_eq!(&a[..CRC_PREFIX_LEN], crc.as_slice());
        for read in [
            decode(&a).checked().decompress_gzip().value::<Page>(),
            decode(&a).decompress_gzip().checked().value::<Page>(),
        ] {
            assert_eq!(read.unwrap(), p);
        }
    }

    #[test]
    fn a_flipped_byte_is_caught_before_the_decompressor_reads_it() {
        let mut bytes = encode(&page())
            .checked()
            .compress_gzip()
            .to_bytes()
            .unwrap();
        bytes[CRC_PREFIX_LEN + 12] ^= 0xFF;
        assert!(matches!(
            decode(&bytes).checked().decompress_gzip().value::<Page>(),
            Err(Error::CrcMismatch { .. })
        ));
        assert!(matches!(
            decode(&bytes).decompress_gzip().checked().verify(),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn a_scrub_verifies_a_gzip_frame_without_decompressing_it() {
        let bytes = encode(&page())
            .compress_gzip()
            .checked()
            .to_bytes()
            .unwrap();
        assert_eq!(decode(&bytes).checked().verify(), Ok(()));
        assert_eq!(decode(&bytes).checked().decompress_gzip().verify(), Ok(()));
    }
}

#[cfg(feature = "encrypt")]
mod encrypted {
    use super::{MAGIC, Page, page};
    use crate::{
        EncryptionKey, Error, NONCE_LEN, Nonce, OVERHEAD, decode, encode,
    };

    fn key() -> EncryptionKey {
        EncryptionKey::new([7; 32])
    }

    fn nonce() -> Nonce {
        Nonce::new([9; 12])
    }

    #[test]
    fn the_frame_is_encrypted_around_the_gzip_member() {
        let p = page();
        let k = key();
        let member = encode(&p).compress_gzip().to_bytes().unwrap();
        let a = encode(&p).compress_gzip().encrypt(&k, nonce()).to_bytes();
        let b = encode(&p).encrypt(&k, nonce()).compress_gzip().to_bytes();
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a, b);
        assert_eq!(a.len(), member.len() + OVERHEAD);
        assert_eq!(&a[..NONCE_LEN], nonce().as_bytes());
        assert_ne!(a[NONCE_LEN..NONCE_LEN + 3], MAGIC, "the magic is hidden");
        let read = decode(&a).decrypt(&k).decompress_gzip();
        assert_eq!(read.value::<Page>().unwrap(), p);
        let read = decode(&a).decompress_gzip().decrypt(&k);
        assert_eq!(read.bytes().unwrap(), encode(&p).to_bytes());
    }

    #[test]
    fn a_gzip_frame_with_the_wrong_key_is_decrypt() {
        let bytes = encode(&page())
            .compress_gzip()
            .encrypt(&key(), nonce())
            .to_bytes()
            .unwrap();
        let wrong = EncryptionKey::new([0; 32]);
        assert_eq!(
            decode(&bytes)
                .decrypt(&wrong)
                .decompress_gzip()
                .value::<Page>(),
            Err(Error::Decrypt)
        );
    }

    #[cfg(feature = "validation")]
    #[test]
    fn all_three_stages_in_any_order_make_the_same_bytes() {
        let value = page();
        let secret = key();
        let at = nonce();
        let first = encode(&value)
            .compress_gzip()
            .encrypt(&secret, at)
            .checked();
        let second = encode(&value)
            .checked()
            .encrypt(&secret, at)
            .compress_gzip();
        let third = encode(&value)
            .encrypt(&secret, at)
            .checked()
            .compress_gzip_at(9);
        let fourth = encode(&value)
            .encrypt(&secret, at)
            .compress_gzip_at(9)
            .checked();
        let (first, second) =
            (first.to_bytes().unwrap(), second.to_bytes().unwrap());
        let (third, fourth) =
            (third.to_bytes().unwrap(), fourth.to_bytes().unwrap());
        assert_eq!(first, second);
        assert_eq!(third, fourth);
        assert_eq!(
            first.len(),
            encode(&value).compress_gzip().to_bytes().unwrap().len()
                + OVERHEAD
                + crate::CRC_PREFIX_LEN
        );
        for bytes in [&first, &third] {
            let read =
                decode(bytes).checked().decrypt(&secret).decompress_gzip();
            assert_eq!(read.value::<Page>().unwrap(), value);
            let read =
                decode(bytes).decompress_gzip().decrypt(&secret).checked();
            assert_eq!(read.wire::<Page>().unwrap().value().unwrap(), value);
            assert_eq!(decode(bytes).checked().verify(), Ok(()));
        }
    }
}
