#![no_main]

use std::io::Cursor;

use dayzmake_core::rvmat::{Rvmat, procedural_colour};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // The same calls as the seeds in `crates/dayzmake-core/tests/fuzz_seeds.rs`.
    let Ok(rvmat) = Rvmat::read(&mut Cursor::new(data)) else {
        return;
    };
    for stage in &rvmat.stages {
        let _ = procedural_colour(&stage.texture);
        let _ = procedural_colour(&stage.uv_source);
    }
});
