#![no_main]

use dayzmake_core::measure::{ModelShape, measure};
use dayzmake_core::p3d::check::CheckOptions;
use dayzmake_core::p3d::{P3D, TagData};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut input = data;
    if let Ok(model) = P3D::read(&mut input) {
        let _ = model.check(&CheckOptions::new());
        for lod in &model.lods {
            let counts = lod.counts();
            for tagg in &lod.taggs {
                // an error is fine, only a panic is a failure
                let _ = TagData::decode(tagg, counts);
            }
        }
    }
    if let Ok(shape) = ModelShape::read(data) {
        let _ = measure(&shape, &|_| 0.0);
    }
});
