#![no_main]

use dayzmake_core::paa::Paa;
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    // compress, then decompress: the input comes back
    let compressed = rust_lzo1x::compress(data);
    let back = rust_lzo1x::decompress(&compressed, data.len());
    assert_eq!(back.as_deref().ok(), Some(data));

    // raw input as a stream must not panic
    let _ = rust_lzo1x::decompress(data, data.len());

    // the same bytes as one LZO DXT1 mipmap of the PAA reader (a row of blocks, 4 pixels high)
    if !data.is_empty() && data.len() % 8 == 0 && data.len() <= 0x7fff {
        let width = u16::try_from(data.len() / 2).unwrap();
        let mut file = Vec::new();
        file.extend(0xff01_u16.to_le_bytes());
        file.extend(0_u16.to_le_bytes());
        file.extend((width | 0x8000).to_le_bytes());
        file.extend(4_u16.to_le_bytes());
        file.extend(&u32::try_from(compressed.len()).unwrap().to_le_bytes()[..3]);
        file.extend(&compressed);
        file.extend([0_u8; 6]);
        let paa = Paa::read(&mut Cursor::new(&file)).unwrap();
        assert_eq!(paa.mipmap(0).unwrap().bytes, data);
    }
});
