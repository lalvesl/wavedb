use crate::{WaveWire, decode, encode};

#[derive(Debug, Clone, PartialEq, Eq, WaveWire)]
struct Page {
    id: u64,
    name: String,
    keys: Vec<u32>,
}

fn page() -> Page {
    Page {
        id: 7,
        name: "a page of many repeated keys".repeat(4),
        keys: (0..512).map(|i| i % 17).collect(),
    }
}

#[test]
fn a_plain_pipeline_is_the_plain_encoding() {
    let p = page();
    let bytes = encode(&p).to_bytes();
    assert_eq!(bytes, encode(&p).to_bytes());
    assert_eq!(decode(&bytes).value::<Page>().unwrap(), p);
    assert_eq!(decode(&bytes).wire::<Page>().unwrap().value().unwrap(), p);
}

#[test]
fn a_plain_view_borrows_the_bytes() {
    let p = page();
    let bytes = encode(&p).to_bytes();
    let view = decode(&bytes).view::<Page>().unwrap();
    assert_eq!(view.name, p.name.as_str());
    assert_eq!(view.id, p.id);
}

#[cfg(feature = "validation")]
mod checked {
    use super::{Page, page};
    use crate::{Error, decode, encode};

    #[test]
    fn a_checked_pipeline_is_the_checked_encoding() {
        let p = page();
        let bytes = encode(&p).checked().to_bytes();
        assert_eq!(bytes, encode(&p).checked().to_bytes());
        assert_eq!(decode(&bytes).checked().value::<Page>().unwrap(), p);
        assert_eq!(decode(&bytes).checked().view::<Page>().unwrap().id, 7);
    }

    #[test]
    fn a_flipped_byte_is_a_crc_mismatch() {
        let mut bytes = encode(&page()).checked().to_bytes();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(matches!(
            decode(&bytes).checked().value::<Page>(),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn a_checked_frame_verifies_and_a_flipped_byte_does_not() {
        let mut bytes = encode(&page()).checked().to_bytes();
        assert_eq!(decode(&bytes).checked().verify(), Ok(()));
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert!(matches!(
            decode(&bytes).checked().verify(),
            Err(Error::CrcMismatch { .. })
        ));
    }

    #[test]
    fn a_frame_shorter_than_its_crc_is_eof() {
        assert_eq!(
            decode(&[1, 2]).checked().value::<Page>(),
            Err(Error::UnexpectedEof)
        );
    }
}

#[cfg(feature = "compress")]
mod compressed {
    use super::{Page, page};
    use crate::{Error, LEVEL, decode, encode};

    #[test]
    fn a_compressed_pipeline_is_one_zstd_frame_and_nothing_else() {
        let p = page();
        let bytes = encode(&p).compress().to_bytes().unwrap();
        let frame =
            zstd::bulk::compress(&encode(&p).to_bytes(), LEVEL).unwrap();
        assert_eq!(bytes, frame, "no flag, no length, no algorithm beside it");
        assert!(bytes.len() < encode(&p).to_bytes().len());
        assert_eq!(decode(&bytes).decompress().value::<Page>().unwrap(), p);
        assert_eq!(
            decode(&bytes).decompress().bytes().unwrap(),
            encode(&p).to_bytes()
        );
    }

    #[test]
    fn a_decompressed_wire_holds_its_own_buffer() {
        let p = page();
        let bytes = encode(&p).compress().to_bytes().unwrap();
        let wire = decode(&bytes).decompress().wire::<Page>().unwrap();
        drop(bytes);
        assert_eq!(wire.view().unwrap().name, p.name.as_str());
    }

    #[test]
    fn a_level_is_the_writers_and_reads_back_the_same() {
        let p = page();
        let fast = encode(&p).compress().to_bytes().unwrap();
        let slow = encode(&p).compress_at(19).to_bytes().unwrap();
        for bytes in [fast, slow] {
            assert_eq!(decode(&bytes).decompress().value::<Page>().unwrap(), p);
        }
    }

    #[test]
    fn bytes_that_are_no_frame_do_not_decompress() {
        let plain = encode(&page()).to_bytes();
        assert_eq!(
            decode(&plain).decompress().value::<Page>(),
            Err(Error::Decompress)
        );
        assert_eq!(decode(&[]).decompress().bytes(), Err(Error::Decompress));
    }

    #[test]
    fn a_frame_cut_short_does_not_decompress() {
        let bytes = encode(&page()).compress().to_bytes().unwrap();
        let cut = &bytes[..bytes.len() - 3];
        assert_eq!(decode(cut).decompress().bytes(), Err(Error::Decompress));
    }
}

#[cfg(all(feature = "validation", feature = "compress"))]
mod both {
    use super::{Page, page};
    use crate::{CRC_PREFIX_LEN, Error, decode, encode};

    #[test]
    fn the_order_of_the_stages_makes_the_same_bytes() {
        let p = page();
        let a = encode(&p).checked().compress().to_bytes().unwrap();
        let b = encode(&p).compress().checked().to_bytes().unwrap();
        assert_eq!(a, b);
        assert_eq!(
            decode(&a).checked().decompress().value::<Page>().unwrap(),
            p
        );
        assert_eq!(
            decode(&a).decompress().checked().value::<Page>().unwrap(),
            p
        );
    }

    #[test]
    fn the_crc_is_outside_the_frame() {
        let p = page();
        let framed = encode(&p).checked().compress().to_bytes().unwrap();
        let frame = encode(&p).compress().to_bytes().unwrap();
        assert_eq!(&framed[CRC_PREFIX_LEN..], frame.as_slice());
        let crc = crc32fast::hash(&frame).to_le_bytes();
        assert_eq!(&framed[..CRC_PREFIX_LEN], crc.as_slice());
    }

    #[test]
    fn a_flipped_byte_is_caught_before_the_decompressor_reads_it() {
        let mut bytes =
            encode(&page()).checked().compress().to_bytes().unwrap();
        bytes[CRC_PREFIX_LEN + 1] ^= 0xFF;
        assert!(matches!(
            decode(&bytes).checked().decompress().value::<Page>(),
            Err(Error::CrcMismatch { .. })
        ));
    }
}

#[cfg(feature = "encrypt")]
mod encrypted;
#[cfg(feature = "encrypt-gcm")]
mod gcm;
#[cfg(feature = "compress-gzip")]
mod gzip;

#[test]
fn a_plain_encoding_is_one_block_of_its_exact_length() {
    let p = page();
    let bytes = encode(&p).to_bytes();
    assert_eq!(bytes.len(), Page::STACK_SIZE + p.heap_size());
}

#[test]
fn a_value_goes_into_a_wire_buffer_and_back_either_way() {
    let p = page();
    let w = encode(&p).wire();
    assert_eq!(w.bytes(), &encode(&p).to_bytes()[..]);
    assert_eq!(w.view().unwrap().id, p.id);
    assert_eq!(w.value().unwrap(), p);
    assert_eq!(Page::try_from(w).unwrap(), p);
}
