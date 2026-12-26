#![no_main]

use dayzmake_core::building::Corrections;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // a file of another person: an error, or entries in their ranges, never a panic
    if let Ok(text) = std::str::from_utf8(data)
        && let Ok(corrections) = Corrections::parse(text)
    {
        for (path, correction) in corrections.iter() {
            assert_eq!(corrections.get(path), Some(correction));
            assert!(!correction.made_for.is_empty());
            for entrance in correction.entrances.iter().flatten() {
                assert!((entrance.dir.0.hypot(entrance.dir.1) - 1.0).abs() < 1e-6);
                assert!(entrance.width > 0.0 && entrance.width <= 1000.0);
                assert!(entrance.at.0.abs() <= 1000.0 && entrance.at.1.abs() <= 1000.0);
            }
        }
    }
});
