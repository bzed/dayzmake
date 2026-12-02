#![no_main]

use dayzmake_core::index::stringtable::{Stringtable, resolve};
use dayzmake_core::warning::Warnings;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut warnings = Warnings::new();
    let Ok(table) = Stringtable::read_csv(data, &mut warnings) else {
        return;
    };
    for language in table.languages() {
        let _ = table.lookup("$STR_a", language);
        let _ = resolve(&table, "$STR_a", language);
    }
    let mut merged = table.clone();
    merged.merge(table);
});
