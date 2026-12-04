//! The raw mipmaps of a PAA texture, read without the `image` feature.

use std::io::Cursor;

use dayzmake_core::paa::Paa;

/// Builds a PAA file byte by byte: the magic, an empty tagg section (the palette length doubles as
/// its terminator) and the given mipmaps, largest first. Each entry is width, height, the LZO flag
/// and the stored bytes.
#[expect(clippy::expect_used, reason = "test helper")]
fn paa_bytes(magic: u16, mipmaps: &[(u16, u16, bool, Vec<u8>)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(magic.to_le_bytes());
    bytes.extend(0u16.to_le_bytes()); // no palette, and the end of the tagg section
    for (width, height, lzo, data) in mipmaps {
        let width = if *lzo { width | 0x8000 } else { *width };
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        let size = u32::try_from(data.len()).expect("a test mipmap is small");
        bytes.extend(&size.to_le_bytes()[..3]);
        bytes.extend(data);
    }
    bytes.extend([0u8; 6]); // terminator
    bytes
}

/// A DXT1 mipmap stored as an LZO stream comes back as its blocks.
#[test]
fn lzo_compressed_mipmaps_come_back_uncompressed() {
    // 8 x 8 DXT1: two BC1 blocks of 8 bytes in each of the two block rows, all the same block
    let blocks = vec![0x5a_u8; 32];
    let compressed = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    assert!(
        compressed.len() < blocks.len(),
        "the test needs a stream shorter than the blocks it holds"
    );

    let bytes = paa_bytes(0xff01, &[(8, 8, true, compressed)]);
    let paa = Paa::read(&mut Cursor::new(&bytes)).expect("the texture reads");

    let mipmap = paa.mipmap(0).expect("mipmap 0 decompresses");
    assert_eq!((mipmap.width, mipmap.height), (8, 8));
    assert_eq!(mipmap.bytes, blocks);
}

/// Reads a 256 x 256 DXT1 texture whose only mipmap is the given LZO stream.
fn read_lzo_dxt1(stream: Vec<u8>) -> Result<Paa, std::io::Error> {
    Paa::read(&mut Cursor::new(&paa_bytes(
        0xff01,
        &[(256, 256, true, stream)],
    )))
}

/// 256 x 256 DXT1 is 32768 bytes of blocks.
const DXT1_256_RAW: usize = 256 * 256 / 2;

/// A stream that decodes to fewer bytes than the mipmap needs is an error.
#[test]
fn a_short_lzo_mipmap_is_an_error() {
    let blocks = vec![0x5a_u8; DXT1_256_RAW - 8];
    let stream = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    let error = read_lzo_dxt1(stream).expect_err("a short stream must not read");
    assert!(error.to_string().contains("LZO"), "{error}");
}

/// A stream that decodes to more bytes than the mipmap needs is an error.
#[test]
fn a_long_lzo_mipmap_is_an_error() {
    let blocks = vec![0x5a_u8; DXT1_256_RAW + 8];
    let stream = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    let error = read_lzo_dxt1(stream).expect_err("a long stream must not read");
    assert!(error.to_string().contains("LZO"), "{error}");
}

/// A stream with its end cut off is an error.
#[test]
fn a_truncated_lzo_stream_is_an_error() {
    let blocks = vec![0x5a_u8; DXT1_256_RAW];
    let mut stream = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    stream.truncate(stream.len() - 3);
    let error = read_lzo_dxt1(stream).expect_err("a truncated stream must not read");
    assert!(error.to_string().contains("LZO"), "{error}");
}

/// A stream cut in the middle is an LZO error. The blocks compress badly, so the half stream is
/// still long enough to pass the size-plausibility check and reaches the decoder.
#[test]
fn a_stream_cut_in_the_middle_is_an_error() {
    use rand_chacha::ChaCha20Rng;
    use rand_core::{Rng, SeedableRng};
    let mut rng = ChaCha20Rng::seed_from_u64(7);
    let mut blocks = vec![0u8; DXT1_256_RAW];
    rng.fill_bytes(&mut blocks);
    let mut stream = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    stream.truncate(stream.len() / 2);
    assert!(
        stream.len() * 256 > DXT1_256_RAW,
        "the stream must pass the size check"
    );
    let error = read_lzo_dxt1(stream).expect_err("a cut stream must not read");
    assert!(error.to_string().contains("LZO"), "{error}");
}

/// Bytes after the LZO end marker make the mipmap invalid, as the game and `lzo1x` treat it.
#[test]
fn an_lzo_mipmap_with_bytes_after_the_end_marker_is_an_error() {
    let blocks = vec![0x5a_u8; DXT1_256_RAW];
    let mut stream = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    assert!(
        stream.ends_with(&[0x11, 0x00, 0x00]),
        "the reference stream ends with the marker"
    );
    stream.push(0x00);
    let error = read_lzo_dxt1(stream).expect_err("trailing bytes must not read");
    assert!(error.to_string().contains("LZO"), "{error}");
}

/// A second end marker after the first one is input after the end marker. The reader stops at the
/// first marker, so only the consumed input tells the two apart.
#[test]
fn an_lzo_mipmap_with_two_end_markers_is_an_error() {
    let blocks = vec![0x5a_u8; DXT1_256_RAW];
    let mut stream = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    assert!(
        stream.ends_with(&[0x11, 0x00, 0x00]),
        "the reference stream ends with the marker"
    );
    stream.extend([0x11, 0x00, 0x00]);
    let error = read_lzo_dxt1(stream).expect_err("a second end marker must not read");
    assert!(error.to_string().contains("LZO"), "{error}");
}

/// A stream that ends with `13 00 00` instead of the end marker is an error.
#[test]
fn an_lzo_mipmap_with_a_wrong_end_marker_is_an_error() {
    let blocks = vec![0x5a_u8; DXT1_256_RAW];
    let mut stream = lzo1x::compress(&blocks, lzo1x::CompressLevel::default());
    let n = stream.len();
    stream[n - 3] = 0x13;
    let error = read_lzo_dxt1(stream).expect_err("a wrong marker must not read");
    assert!(error.to_string().contains("LZO"), "{error}");
}

/// A 16-bit format gives its packed pixels, from a file BI's `ImageToPAA.exe` made.
#[test]
fn a_16_bit_mipmap_gives_its_packed_pixels() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/bi/paa/rgbq_4444.paa");
    let bytes = std::fs::read(path).expect("the fixture reads");
    let paa = Paa::read(&mut Cursor::new(&bytes)).expect("the fixture texture reads");
    assert_eq!(paa.compression(), "ARGB4444");

    let mipmap = paa.mipmap(0).expect("mipmap 0 is in the file");
    assert_eq!((mipmap.width, mipmap.height), (8, 8));
    // two bytes for each pixel, with the LZSS stream and its checksum undone
    assert_eq!(mipmap.bytes.len(), 8 * 8 * 2);
    // red at the top left, white with alpha 8 of 15 at the bottom right (`bi_paa_golden.rs`)
    assert_eq!(mipmap.bytes.get(..2), Some(&[0x00_u8, 0xff][..]));
    assert_eq!(mipmap.bytes.get(126..), Some(&[0xff_u8, 0x8f][..]));
}

/// Index 0 is the largest mipmap, and an index past the last one is an error.
#[test]
fn an_index_past_the_mipmaps_is_an_error() {
    let bytes = paa_bytes(0xff01, &[(4, 4, false, vec![0x5a; 8])]);
    let paa = Paa::read(&mut Cursor::new(&bytes)).expect("the texture reads");

    let mipmap = paa.mipmap(0).expect("mipmap 0 is in the file");
    assert_eq!((mipmap.width, mipmap.height), (4, 4));
    assert_eq!(mipmap.bytes.len(), 8);

    let err = paa.mipmap(1).expect_err("the file holds only one mipmap");
    assert!(
        err.to_string().contains("mipmap 1"),
        "unexpected message: {err}"
    );
}

/// A mipmap that holds fewer bytes than its dimensions and format need is an error, not a panic.
#[test]
fn a_short_mipmap_is_an_error() {
    // 8 x 8 DXT1 needs 32 bytes, and the file has 16
    let bytes = paa_bytes(0xff01, &[(8, 8, false, vec![0; 16])]);
    let paa = Paa::read(&mut Cursor::new(&bytes)).expect("the texture reads");

    let err = paa.mipmap(0).expect_err("the block set is short");
    assert!(
        err.to_string().contains("16 bytes"),
        "unexpected message: {err}"
    );
}

/// The DXT1 mipmap of a texture the writer made holds the BC1 blocks of the input pixels.
#[cfg(feature = "image")]
#[test]
fn dxt1_mipmap_bytes_are_the_blocks() {
    use dayzmake_core::image::{DynamicImage, Rgba, RgbaImage};
    use dayzmake_core::paa::PaaFormat;
    use texpresso::{Algorithm, Format, Params};

    let image = DynamicImage::ImageRgba8(RgbaImage::from_fn(8, 8, |x, y| {
        Rgba([
            u8::try_from(x * 4).unwrap_or(0),
            u8::try_from(y * 4).unwrap_or(0),
            64,
            255,
        ])
    }));
    let paa = Paa::from_dynamic_image(&image, PaaFormat::Dxt1).expect("the image converts");

    // the parameters the writer uses (see `Paa::from_dynamic_image`)
    let params = Params {
        algorithm: Algorithm::RangeFit,
        weights: [1.0, 1.0, 1.0],
        weigh_colour_by_alpha: false,
    };
    let mut expected = vec![0u8; Format::Bc1.compressed_size(8, 8)];
    Format::Bc1.compress(image.to_rgba8().as_raw(), 8, 8, params, &mut expected);
    assert_eq!(expected.len(), 32);

    let mipmap = paa.mipmap(0).expect("mipmap 0 is in the file");
    assert_eq!((mipmap.width, mipmap.height), (8, 8));
    assert_eq!(mipmap.bytes.len(), 32);
    assert_eq!(mipmap.bytes, expected);
}
