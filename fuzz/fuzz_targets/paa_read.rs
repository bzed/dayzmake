#![no_main]

use dayzmake_core::paa::Paa;
use libfuzzer_sys::fuzz_target;
use std::io::Cursor;

fuzz_target!(|data: &[u8]| {
    if let Ok(paa) = Paa::read(&mut Cursor::new(data)) {
        let _ = paa.to_dynamic_image();
        // one index past the last one covers the error of an index that is not there
        for index in 0..=paa.mipmap_count() {
            let _ = paa.mipmap(index);
        }
    }
});
