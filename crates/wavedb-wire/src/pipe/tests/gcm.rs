use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key};

use super::{Page, page};
use crate::{
    EncryptionKey, Error, NONCE_LEN, Nonce, OVERHEAD, TAG_LEN, decode, encode,
    to_wire,
};

fn key() -> EncryptionKey {
    EncryptionKey::new([7; 32])
}

fn nonce() -> Nonce {
    Nonce::new([9; 12])
}

#[test]
fn a_gcm_frame_is_nonce_ciphertext_tag_of_plain_aes_gcm() {
    let p = page();
    let plain = to_wire(&p);
    let bytes = encode(&p).encrypt_gcm(&key(), nonce()).to_bytes().unwrap();
    assert_eq!(bytes.len(), plain.len() + OVERHEAD);
    assert_eq!(&bytes[..NONCE_LEN], nonce().as_bytes());
    assert_ne!(&bytes[NONCE_LEN..bytes.len() - TAG_LEN], plain.as_slice());
    // RustCrypto's own AES-256-GCM writes the same ciphertext and tag.
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from([7; 32]));
    let theirs = cipher.encrypt(&[9; 12].into(), plain.as_slice()).unwrap();
    assert_eq!(&bytes[NONCE_LEN..], theirs.as_slice());
    assert_eq!(
        decode(&bytes).decrypt_gcm(&key()).value::<Page>().unwrap(),
        p
    );
    assert_eq!(decode(&bytes).decrypt_gcm(&key()).bytes().unwrap(), plain);
    let wire = decode(&bytes).decrypt_gcm(&key()).wire::<Page>().unwrap();
    assert_eq!(wire.view().unwrap().name, p.name.as_str());
}

#[test]
fn the_same_key_nonce_and_value_make_the_same_bytes() {
    let p = page();
    let a = encode(&p).encrypt_gcm(&key(), nonce()).to_bytes().unwrap();
    let b = encode(&p).encrypt_gcm(&key(), nonce()).to_bytes().unwrap();
    let other = Nonce::new([1; 12]);
    let c = encode(&p).encrypt_gcm(&key(), other).to_bytes().unwrap();
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(&c[..NONCE_LEN], other.as_bytes());
    assert_eq!(decode(&c).decrypt_gcm(&key()).value::<Page>().unwrap(), p);
}

#[test]
fn the_wrong_key_is_decrypt() {
    let bytes = encode(&page())
        .encrypt_gcm(&key(), nonce())
        .to_bytes()
        .unwrap();
    let wrong = EncryptionKey::new([8; 32]);
    assert_eq!(
        decode(&bytes).decrypt_gcm(&wrong).value::<Page>(),
        Err(Error::Decrypt)
    );
}

#[test]
fn a_flipped_bit_without_a_crc_is_decrypt() {
    let bytes = encode(&page())
        .encrypt_gcm(&key(), nonce())
        .to_bytes()
        .unwrap();
    for at in [0, NONCE_LEN + 3, bytes.len() - 1] {
        let mut bad = bytes.clone();
        bad[at] ^= 1;
        assert_eq!(
            decode(&bad).decrypt_gcm(&key()).value::<Page>(),
            Err(Error::Decrypt),
            "byte {at}"
        );
    }
}

#[test]
fn a_frame_shorter_than_nonce_and_tag_is_decrypt() {
    for len in [0, 1, NONCE_LEN, OVERHEAD - 1] {
        let short = vec![0; len];
        assert_eq!(
            decode(&short).decrypt_gcm(&key()).bytes(),
            Err(Error::Decrypt)
        );
    }
}

#[cfg(feature = "encrypt")]
#[test]
fn a_gcm_frame_does_not_decrypt_as_siv_and_the_reverse() {
    let p = page();
    let gcm = encode(&p).encrypt_gcm(&key(), nonce()).to_bytes().unwrap();
    let siv = encode(&p).encrypt(&key(), nonce()).to_bytes().unwrap();
    assert_eq!(gcm.len(), siv.len(), "the same frame, another cipher");
    assert_ne!(gcm, siv);
    assert_eq!(
        decode(&gcm).decrypt(&key()).value::<Page>(),
        Err(Error::Decrypt)
    );
    assert_eq!(
        decode(&siv).decrypt_gcm(&key()).value::<Page>(),
        Err(Error::Decrypt)
    );
}

#[cfg(feature = "validation")]
mod checked {
    use super::{Page, key, nonce, page};
    use crate::{CRC_PREFIX_LEN, Error, NONCE_LEN, OVERHEAD, decode, encode};

    #[test]
    fn the_crc_is_outside_the_frame_and_any_order_is_the_same_bytes() {
        let p = page();
        let k = key();
        let frame = encode(&p).encrypt_gcm(&k, nonce()).to_bytes().unwrap();
        let a = encode(&p).encrypt_gcm(&k, nonce()).checked().to_bytes();
        let b = encode(&p).checked().encrypt_gcm(&k, nonce()).to_bytes();
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a, b);
        assert_eq!(a.len(), frame.len() + CRC_PREFIX_LEN);
        assert_eq!(&a[CRC_PREFIX_LEN..], frame.as_slice());
        let crc = crc32fast::hash(&frame).to_le_bytes();
        assert_eq!(&a[..CRC_PREFIX_LEN], crc.as_slice());
        for read in [
            decode(&a).checked().decrypt_gcm(&k).value::<Page>(),
            decode(&a).decrypt_gcm(&k).checked().value::<Page>(),
        ] {
            assert_eq!(read.unwrap(), p);
        }
        assert!(a.len() > OVERHEAD);
    }

    #[test]
    fn a_flipped_bit_under_the_crc_is_a_crc_mismatch() {
        let mut bytes = encode(&page())
            .checked()
            .encrypt_gcm(&key(), nonce())
            .to_bytes()
            .unwrap();
        bytes[CRC_PREFIX_LEN + NONCE_LEN + 3] ^= 1;
        assert!(matches!(
            decode(&bytes).checked().decrypt_gcm(&key()).value::<Page>(),
            Err(Error::CrcMismatch { .. })
        ));
        assert!(matches!(
            decode(&bytes).checked().verify(),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn a_scrub_verifies_a_gcm_frame_without_the_key() {
        let bytes = encode(&page())
            .encrypt_gcm(&key(), nonce())
            .checked()
            .to_bytes()
            .unwrap();
        assert_eq!(decode(&bytes).checked().verify(), Ok(()));
        assert_eq!(
            decode(&bytes).checked().decrypt_gcm(&key()).verify(),
            Ok(())
        );
    }
}

#[cfg(feature = "compress-gzip")]
mod gzipped {
    use super::{Page, key, nonce, page};
    use crate::{
        EncryptionKey, Error, NONCE_LEN, OVERHEAD, decode, encode, to_wire,
    };

    #[test]
    fn the_frame_is_gcm_around_the_gzip_member() {
        let p = page();
        let k = key();
        let member = encode(&p).compress_gzip().to_bytes().unwrap();
        let a = encode(&p)
            .compress_gzip()
            .encrypt_gcm(&k, nonce())
            .to_bytes();
        let b = encode(&p)
            .encrypt_gcm(&k, nonce())
            .compress_gzip()
            .to_bytes();
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a, b);
        assert_eq!(a.len(), member.len() + OVERHEAD);
        assert_eq!(&a[..NONCE_LEN], nonce().as_bytes());
        let read = decode(&a).decrypt_gcm(&k).decompress_gzip();
        assert_eq!(read.value::<Page>().unwrap(), p);
        let read = decode(&a).decompress_gzip().decrypt_gcm(&k);
        assert_eq!(read.bytes().unwrap(), to_wire(&p));
    }

    #[test]
    fn a_gzip_gcm_frame_with_the_wrong_key_is_decrypt() {
        let bytes = encode(&page())
            .compress_gzip()
            .encrypt_gcm(&key(), nonce())
            .to_bytes()
            .unwrap();
        let wrong = EncryptionKey::new([0; 32]);
        assert_eq!(
            decode(&bytes)
                .decrypt_gcm(&wrong)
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
            .encrypt_gcm(&secret, at)
            .checked();
        let second = encode(&value)
            .checked()
            .encrypt_gcm(&secret, at)
            .compress_gzip();
        let third = encode(&value)
            .encrypt_gcm(&secret, at)
            .checked()
            .compress_gzip_at(9);
        let fourth = encode(&value)
            .encrypt_gcm(&secret, at)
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
            let read = decode(bytes)
                .checked()
                .decrypt_gcm(&secret)
                .decompress_gzip();
            assert_eq!(read.value::<Page>().unwrap(), value);
            let read = decode(bytes)
                .decompress_gzip()
                .decrypt_gcm(&secret)
                .checked();
            assert_eq!(read.wire::<Page>().unwrap().decode().unwrap(), value);
            assert_eq!(decode(bytes).checked().verify(), Ok(()));
        }
    }
}
