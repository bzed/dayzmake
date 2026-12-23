//! A scene from any bytes as a model, with the same bytes as every file it needs, and its picture. The limits
//! are small, so that one input stays fast.
#![no_main]

use std::collections::BTreeMap;
use std::io;

use dayzmake_core::render::{Assets, RenderOptions, SceneOptions, model_scene, render};
use dayzmake_core::warning::Warnings;
use libfuzzer_sys::fuzz_target;

struct Same<'a>(&'a [u8]);

impl Assets for Same<'_> {
    fn read(&mut self, _path: &str) -> Option<Result<Vec<u8>, io::Error>> {
        Some(Ok(self.0.to_vec()))
    }
}

fuzz_target!(|data: &[u8]| {
    let mut options = SceneOptions::default();
    options.start_values = Some(BTreeMap::new());
    options.textures = BTreeMap::from([("camo".to_owned(), "camo_co.paa".to_owned())]);
    options.materials = BTreeMap::from([("body".to_owned(), "body.rvmat".to_owned())]);
    options.max_triangles = 2000;
    options.max_texture_bytes = 1 << 20;
    let mut warnings = Warnings::new();
    let Ok(scene) = model_scene(data, &mut Same(data), &options, &mut warnings) else {
        return;
    };
    let _ = render(&scene, &RenderOptions::new(64, 64, None));
});
