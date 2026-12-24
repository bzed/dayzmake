#![no_main]

use dayzmake_core::p3d::P3D;
use dayzmake_core::p3d::json::{from_json, to_json};
use libfuzzer_sys::fuzz_target;

/// The JSON of a model that `write` accepts gives the same bytes again.
fn round_trip(model: &P3D) {
    let mut bytes = Vec::new();
    if model.write(&mut bytes).is_err() {
        return;
    }
    // Only a model above the size limit has no JSON form, and the inputs are much smaller.
    let text = to_json(model).expect("a model that `write` accepts");
    let mut again = Vec::new();
    let back = from_json(&text).expect("the JSON of a model");
    back.write(&mut again).expect("a model from JSON");
    assert_eq!(again, bytes);
}

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data)
        && let Ok(model) = from_json(text)
    {
        model.write(&mut std::io::sink()).expect("a model from JSON");
        round_trip(&model);
    }
    let mut input = data;
    if let Ok(model) = P3D::read(&mut input) {
        round_trip(&model);
    }
});
