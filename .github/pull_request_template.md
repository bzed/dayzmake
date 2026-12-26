## Summary

<!-- What does this pull request change, and why? -->

## Documentation checklist

Tick each item, or write "n/a" and the reason. See *Pull requests* in `AGENTS.md`. Do not merge with an open item.

- [ ] `README.md` and the `USAGE` text in `src/run.rs` describe the new behaviour.
- [ ] The book (`docs/book/src/reference/`, `docs/book/src/guides/`) describes each changed command, option, MCP tool
      and warning. I ran the changed examples again.
- [ ] The rustdoc of each changed public item and of its module is correct.
- [ ] For a `dayzmake-core` change: the crate documentation in `crates/dayzmake-core/src/lib.rs` (module list,
      features, example), `crates/dayzmake-core/README.md` and the `description` in its `Cargo.toml` are correct.
- [ ] The *Changes* section of `README.md` (and of `crates/dayzmake-core/README.md` for a core change) has an entry.
- [ ] New and changed text follows ASD-STE100 (about 80 % compliance).
- [ ] I checked the documentation again after the last commit of this pull request.

## Checks

- [ ] `make check` passes.
- [ ] For a change of the building finder, the rules or the corrections: I ran `building-corrections status` and
      followed `docs/building-corrections.md`.
