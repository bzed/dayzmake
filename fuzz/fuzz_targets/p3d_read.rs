#![no_main]

use dayzmake_core::measure::{ModelShape, measure};
use dayzmake_core::p3d::P3D;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut input = data;
    let _ = P3D::read(&mut input);
    if let Ok(shape) = ModelShape::read(data) {
        let _ = measure(&shape, &|_| 0.0);
    }
});
