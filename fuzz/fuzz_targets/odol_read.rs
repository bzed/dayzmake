#![no_main]

use std::io::Cursor;

use dayzmake_core::measure::{ModelShape, measure};
use dayzmake_core::odol::{MeshLods, Odol, ReadOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Odol::read(&mut Cursor::new(data));
    let meshes = ReadOptions::new().meshes(MeshLods::All);
    let _ = Odol::read_with(&mut Cursor::new(data), &meshes);
    if let Ok(shape) = ModelShape::read(data) {
        let _ = measure(&shape, &|_| 0.0);
        let _ = measure(&shape, &|_| 1.0);
    }
});
