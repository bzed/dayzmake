#![no_main]

use dayzmake_core::building::{Meshes, building_shape};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // the models of mods: an error, no shape, or one of plain numbers, never a panic
    if let Ok(Some(meshes)) = Meshes::read(data)
        && let Ok(Some(shape)) = building_shape(&meshes)
    {
        assert!(shape.height.is_finite() && shape.depth >= 0.0);
        for entrance in &shape.entrances {
            assert!((entrance.dir.0.hypot(entrance.dir.1) - 1.0).abs() < 1e-6);
            assert!(entrance.at.0.is_finite() && entrance.at.1.is_finite());
        }
        for door in &shape.inner_doors {
            assert!((door.dir.0.hypot(door.dir.1) - 1.0).abs() < 1e-6);
            assert!(door.at.0.is_finite() && door.at.1.is_finite());
            assert!(door.sill < door.top && door.width > 0.0);
        }
    }
});
