use super::{Page, page};
use crate::{
    EncryptionKey, Error, NONCE_LEN, Nonce, OVERHEAD, TAG_LEN, decode, encode,
};

fn key() -> EncryptionKey {
    EncryptionKey::new([7; 32])
}

fn nonce() -> Nonce {
    Nonce::new([9; 12])
}

#[test]
fn an_encrypted_frame_is_nonce_ciphertext_tag() {
    let p = page();
    let plain = encode(&p).to_bytes();
    let bytes = encode(&p).encrypt(&key(), nonce()).to_bytes().unwrap();
    assert_eq!(bytes.len(), plain.len() + OVERHEAD);
    assert_eq!(&bytes[..NONCE_LEN], nonce().as_bytes());
    assert_ne!(&bytes[NONCE_LEN..bytes.len() - TAG_LEN], plain.as_slice());
    assert_eq!(decode(&bytes).decrypt(&key()).value::<Page>().unwrap(), p);
    assert_eq!(decode(&bytes).decrypt(&key()).bytes().unwrap(), plain);
    let wire = decode(&bytes).decrypt(&key()).wire::<Page>().unwrap();
    assert_eq!(wire.view().unwrap().name, p.name.as_str());
}

#[test]
fn the_same_key_nonce_and_value_make_the_same_bytes() {
    let p = page();
    let a = encode(&p).encrypt(&key(), nonce()).to_bytes().unwrap();
    let b = encode(&p).encrypt(&key(), nonce()).to_bytes().unwrap();
    let other = Nonce::new([1; 12]);
    let c = encode(&p).encrypt(&key(), other).to_bytes().unwrap();
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(&c[..NONCE_LEN], other.as_bytes());
    assert_eq!(decode(&c).decrypt(&key()).value::<Page>().unwrap(), p);
}

#[test]
fn the_wrong_key_is_decrypt() {
    let bytes = encode(&page()).encrypt(&key(), nonce()).to_bytes().unwrap();
    let wrong = EncryptionKey::new([8; 32]);
    assert_eq!(
        decode(&bytes).decrypt(&wrong).value::<Page>(),
        Err(Error::Decrypt)
    );
}

#[test]
fn a_flipped_bit_without_a_crc_is_decrypt() {
    let mut bytes =
        encode(&page()).encrypt(&key(), nonce()).to_bytes().unwrap();
    bytes[NONCE_LEN + 3] ^= 1;
    assert_eq!(
        decode(&bytes).decrypt(&key()).value::<Page>(),
        Err(Error::Decrypt)
    );
}

#[test]
fn a_frame_shorter_than_nonce_and_tag_is_decrypt() {
    for len in [0, 1, NONCE_LEN, OVERHEAD - 1] {
        let short = vec![0; len];
        assert_eq!(decode(&short).decrypt(&key()).bytes(), Err(Error::Decrypt));
    }
}

#[test]
fn a_frame_of_nothing_but_nonce_and_tag_is_authenticated_first() {
    let empty = [0; OVERHEAD];
    assert_eq!(decode(&empty).decrypt(&key()).bytes(), Err(Error::Decrypt));
}

#[cfg(feature = "validation")]
mod checked {
    use super::{Page, key, nonce, page};
    use crate::{CRC_PREFIX_LEN, Error, NONCE_LEN, OVERHEAD, decode, encode};

    #[test]
    fn the_crc_is_outside_the_frame_and_any_order_is_the_same_bytes() {
        let p = page();
        let k = key();
        let frame = encode(&p).encrypt(&k, nonce()).to_bytes().unwrap();
        let a = encode(&p).encrypt(&k, nonce()).checked().to_bytes();
        let b = encode(&p).checked().encrypt(&k, nonce()).to_bytes();
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a, b);
        assert_eq!(
            a.len(),
            encode(&p).to_bytes().len() + OVERHEAD + CRC_PREFIX_LEN
        );
        assert_eq!(&a[CRC_PREFIX_LEN..], frame.as_slice());
        assert_eq!(
            &a[CRC_PREFIX_LEN..CRC_PREFIX_LEN + NONCE_LEN],
            nonce().as_bytes()
        );
        let crc = crc32fast::hash(&frame).to_le_bytes();
        assert_eq!(&a[..CRC_PREFIX_LEN], crc.as_slice());
        for read in [
            decode(&a).checked().decrypt(&k).value::<Page>(),
            decode(&a).decrypt(&k).checked().value::<Page>(),
        ] {
            assert_eq!(read.unwrap(), p);
        }
    }

    #[test]
    fn a_flipped_bit_under_the_crc_is_a_crc_mismatch() {
        let mut bytes = encode(&page())
            .checked()
            .encrypt(&key(), nonce())
            .to_bytes()
            .unwrap();
        bytes[CRC_PREFIX_LEN + NONCE_LEN + 3] ^= 1;
        assert!(matches!(
            decode(&bytes).checked().decrypt(&key()).value::<Page>(),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn a_scrub_checks_the_frame_without_the_key() {
        // `verify()` reads the CRC and nothing else: the frame is sound
        // without a key, and a flipped bit is not.
        let mut bytes = encode(&page())
            .encrypt(&key(), nonce())
            .checked()
            .to_bytes()
            .unwrap();
        assert_eq!(decode(&bytes).checked().verify(), Ok(()));
        assert_eq!(
            bytes.len(),
            encode(&page()).to_bytes().len() + OVERHEAD + CRC_PREFIX_LEN
        );
        bytes[CRC_PREFIX_LEN + 5] ^= 1;
        assert!(matches!(
            decode(&bytes).checked().verify(),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn a_checked_frame_cut_before_its_crc_is_eof() {
        assert_eq!(
            decode(&[1, 2]).checked().decrypt(&key()).bytes(),
            Err(Error::UnexpectedEof)
        );
    }
}

#[cfg(feature = "compress")]
mod compressed {
    use super::{Page, key, nonce, page};
    use crate::{EncryptionKey, Error, NONCE_LEN, OVERHEAD, decode, encode};

    #[test]
    fn the_frame_is_encrypted_around_the_zstd_frame() {
        let p = page();
        let k = key();
        let zstd = encode(&p).compress().to_bytes().unwrap();
        let bytes = encode(&p).compress().encrypt(&k, nonce()).to_bytes();
        let swapped = encode(&p).encrypt(&k, nonce()).compress().to_bytes();
        let bytes = bytes.unwrap();
        assert_eq!(bytes, swapped.unwrap());
        assert_eq!(bytes.len(), zstd.len() + OVERHEAD);
        assert!(bytes.len() < encode(&p).to_bytes().len());
        assert_eq!(&bytes[..NONCE_LEN], nonce().as_bytes());
        let read = decode(&bytes).decrypt(&k).decompress();
        assert_eq!(read.value::<Page>().unwrap(), p);
        let read = decode(&bytes).decompress().decrypt(&k);
        assert_eq!(read.bytes().unwrap(), encode(&p).to_bytes());
    }

    #[test]
    fn a_compressed_frame_with_the_wrong_key_is_decrypt() {
        let bytes = encode(&page())
            .compress()
            .encrypt(&key(), nonce())
            .to_bytes()
            .unwrap();
        let wrong = EncryptionKey::new([0; 32]);
        assert_eq!(
            decode(&bytes).decrypt(&wrong).decompress().value::<Page>(),
            Err(Error::Decrypt)
        );
    }

    #[cfg(feature = "validation")]
    #[test]
    fn all_three_stages_in_any_order_make_the_same_bytes() {
        let value = page();
        let secret = key();
        let at = nonce();
        let first = encode(&value).compress().encrypt(&secret, at).checked();
        let second = encode(&value).checked().encrypt(&secret, at).compress();
        let third = encode(&value)
            .encrypt(&secret, at)
            .checked()
            .compress_at(19);
        let fourth = encode(&value)
            .encrypt(&secret, at)
            .compress_at(19)
            .checked();
        let (first, second) =
            (first.to_bytes().unwrap(), second.to_bytes().unwrap());
        let (third, fourth) =
            (third.to_bytes().unwrap(), fourth.to_bytes().unwrap());
        assert_eq!(first, second);
        assert_eq!(third, fourth);
        assert_eq!(
            first.len(),
            encode(&value).compress().to_bytes().unwrap().len()
                + OVERHEAD
                + crate::CRC_PREFIX_LEN
        );
        for bytes in [&first, &third] {
            let read = decode(bytes).checked().decrypt(&secret).decompress();
            assert_eq!(read.value::<Page>().unwrap(), value);
            let read = decode(bytes).decompress().decrypt(&secret).checked();
            assert_eq!(read.wire::<Page>().unwrap().value().unwrap(), value);
        }
    }
}

#[cfg(all(feature = "validation", feature = "compress"))]
mod scrub {
    use super::{Page, key, nonce, page};
    use crate::{Error, decode, encode};

    #[test]
    fn a_sound_encrypted_and_compressed_frame_verifies_without_a_key() {
        let bytes = encode(&page())
            .compress()
            .encrypt(&key(), nonce())
            .checked()
            .to_bytes()
            .unwrap();
        assert_eq!(decode(&bytes).checked().verify(), Ok(()));
        assert_eq!(decode(&bytes).checked().decrypt(&key()).verify(), Ok(()));
        assert_eq!(decode(&bytes).decompress().checked().verify(), Ok(()));
        assert!(
            decode(&bytes)
                .checked()
                .decrypt(&key())
                .decompress()
                .value::<Page>()
                .is_ok()
        );
    }

    #[test]
    fn a_bit_flipped_anywhere_fails_the_scrub() {
        let bytes = encode(&page())
            .compress()
            .encrypt(&key(), nonce())
            .checked()
            .to_bytes()
            .unwrap();
        for at in 0..bytes.len() {
            for bit in 0..8 {
                let mut bad = bytes.clone();
                bad[at] ^= 1 << bit;
                assert!(
                    matches!(
                        decode(&bad).checked().verify(),
                        Err(Error::CrcMismatch { .. })
                    ),
                    "byte {at} bit {bit}"
                );
            }
        }
    }

    #[test]
    fn a_frame_too_short_for_a_crc_does_not_verify() {
        assert_eq!(
            decode(&[1, 2]).checked().verify(),
            Err(Error::UnexpectedEof)
        );
    }
}
