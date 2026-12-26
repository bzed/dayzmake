#![no_main]

use dayzmake_core::measure::{ModelShape, measure};
use dayzmake_core::p3d::check::CheckOptions;
use dayzmake_core::p3d::glb::{GlbOptions, to_glb};
use dayzmake_core::p3d::{P3D, TagData};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut input = data;
    if let Ok(model) = P3D::read(&mut input) {
        let _ = model.check(&CheckOptions::new());
        let _ = to_glb(&model, &GlbOptions::new());
        for (index, lod) in model.lods.iter().enumerate() {
            let counts = lod.counts();
            for tagg in &lod.taggs {
                // an error is fine, only a panic is a failure
                let _ = TagData::decode(tagg, counts);
            }
            let _ = to_glb(&model, &GlbOptions::new().with_lod(index));
            let _ = to_glb(&model, &GlbOptions::new().with_lod(index).without_proxies());
        }
    }
    if let Ok(shape) = ModelShape::read(data) {
        let _ = measure(&shape, &|_| 0.0);
    }
});
