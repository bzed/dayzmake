# LZO without GPL-2.0-only code (dayzmake-core 0.6.1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dayzmake-core` no longer links `lzo1x` (licence `GPL-2.0`, only), so that programs under GPL-3.0 or
AGPL-3.0 (Náves) can use it; PAA LZO compression and decompression use `rust-lzo1x` (MIT, `#![forbid(unsafe_code)]`, no
dependencies), after its review (Task 1). ODOL keeps `lzokay-native`'s decompressor. Release as `dayzmake-core` 0.6.1.

**Architecture:** Two call sites change, both in `crates/dayzmake-core/src/paa.rs`: the mipmap decompressor
(`lzo1x::decompress`, line ~104) and `Paa::lzo_compress` (`lzo1x::compress`, line ~768); both move to `rust-lzo1x` 0.4.0 (`compress(&[u8]) -> Vec<u8>`,
`decompress(input, max_out) -> Result<Vec<u8>>`, default features, never `cli`). `lzo1x` stays only as a **dev-dependency**, as an independent reference decoder in the tests
(dev-dependencies never reach the dependents of the crate). A make target proves that no normal dependency path
reaches `lzo1x`.

**Tech Stack:** Rust 1.99 (edition 2024), `rust-lzo1x` 0.4.0 (default features), `lzo1x` 0.2.2 (dev-dependency
only), `lzokay-native` 0.2.1 (unchanged, ODOL), `cargo tree`, `cargo deny`.

**Spec:** no design document. Found in Náves (2026-12-03): adding `dayzmake-core` 0.6.0 to Náves fails `cargo deny`
because `lzo1x` 0.2.2 declares `license = "GPL-2.0"` (no "or later"; LICENSE is GPL v2, sources have no headers).
GPL-2.0-only code cannot be combined with AGPL-3.0-or-later. `dayzmake`'s own `deny.toml` has an exception for it
(lines 16–19). Maintainer (2026-12-03): fix it in dayzmake with `rust-lzo1x`, after a review. Considered and
rejected: `lzo` 0.1.4 (Apache-2.0, safe, but decompress only), `lzokay-native`'s compressor (about 40 `unsafe`
blocks), `rust-lzo`/`minilzo-rs`/`lzo-sys` (GPL or C).

## Global Constraints

- All of `AGENTS.md`: test first, `make check` per commit, coverage ≥ 70 %, library rules (no prints, options
  structs, `#[non_exhaustive]`), documentation in ASD-STE100.
- Read `/home/bzed/.claude/skills/linux-basics/SKILL.md` and follow it; every subagent brief repeats this line.
  Heavy jobs: `CARGO_BUILD_JOBS=12 nice -n 19 ionice -c 3 systemd-run --user --scope --quiet -p CPUQuota=1200% -p MemoryMax=16G -p MemorySwapMax=1G make check`.
- Branch `fix/lzo-licence` from `main` (c187764). One PR, ending in the release commit (like `5d29954`): 
  `dayzmake-core` 0.6.1, `dayzmake` 3.2.3. Publishing only when the maintainer says so (AGENTS.md, Release).
- The public API of `dayzmake-core` does not change (0.6.1 is a patch release): `Paa::lzo_compress`, `Paa::read`,
  `Paa::write`, the mipmap accessors keep their signatures and behaviour; error texts may change.
- Same input, same output: `lzo_compress` gives the same bytes on every run and platform.
- `rust-lzo1x` is used only after it passes the AGENTS.md review (Task 1). If it fails, stop and ask the maintainer;
  the fallback is `lzokay-native` with its `compress` feature (then with a Miri run of the compressor).
- A controller-side review of `rust-lzo1x` 0.4.0 was run on 2026-12-03 (result: see Task 1, step 1); the executor
  still checks it against the source and adds what is missing.

## Review Focus

1. **A stream with bytes after the LZO end marker** (`11 00 00`): the game rejects such a mipmap (the reason for
   the comment at `paa.rs` ~766; Náves strips stray bytes). The new compressor must end on the marker. Task 3 test
   `lzo_stream_ends_with_the_end_marker`.
2. **A mipmap that decodes to fewer or more bytes than its DXT size** (a truncated or hostile PAA): `lzo1x::decompress`
   fills a fixed buffer; the replacement must give an error, not short data or a panic. Task 2 tests
   `a_short_lzo_mipmap_is_an_error` and `a_long_lzo_mipmap_is_an_error`.
3. **A panic in the young compressor or decoder** on odd sizes (0, 1, 3 bytes, sizes near the window 0xBFFF, highly
   repetitive data, a 2048×2048 DXT5 mipmap) or on hostile streams. Task 3 adds the fuzz target `paa_lzo_roundtrip`;
   Task 2's tests cover truncated and wrong-size streams.
4. **Interoperability:** a stream from the new compressor must decode with an independent LZO1X decoder (the game's
   is not available in tests). Task 3 test `lzo_compressed_mipmaps_decode_with_the_reference_decoder` (`lzo1x` as
   dev-dependency).
5. **`lzo1x` comes back through another path** (a later dependency, a feature, the binary). Task 4 target
   `make no-gpl2-only` in `make check` and in CI.

---

### Task 1: review `rust-lzo1x` 0.4.0

**Files:** none in the repository; the result goes into the commit message of Task 2.

- [ ] **Step 1: Read the controller's review** (2026-12-03, verdict PASS WITH NOTES):
  - Security: `#![forbid(unsafe_code)]` (`src/lib.rs:91`), no build script, no dependencies with default features;
    the decoder uses `get(..)` and checked arithmetic, rejects distances beyond the output and `max_out` overruns,
    caps its first allocation at `max_out.min(1 MiB)`; the compressor indexes directly but in bounds by construction,
    one unreachable `unreachable!` (`compress.rs:225`), `(pos + 1) as u32` truncates only above 4 GiB
    (`compress.rs:148`, `179`). RustSec: no advisories (local db 2026-12-03).
  - Interop: 10 283 round trips (sizes 0..300 000, runs, distances around 16 384 and 49 151, DXT1/DXT5 128..2048 px
    and mip chains) decode with `lzo1x` 0.2.2 and `lzokay-native` 0.2.1; every stream ends with exactly `11 00 00`;
    deterministic; `lzo1x`/`lzokay` streams decode with `rust-lzo1x`; 400 000 seeded corruptions: no panic, no hang.
  - Notes: (a) ratio on synthetic DXT data is worse: DXT1 ≈ 104 % of raw (so `lzo_compress` keeps most DXT1 mipmaps
    raw), DXT5 ≈ 99.5 %; `lzo1x` level 3 ≈ 94 %, `lzokay` ≈ 84–89 %. Real textures may differ — measure on 2–3 real
    PAAs from the install in a manual check and put the numbers in the commit message. (b) The decoder accepts bytes
    after the end marker and the markers `13 00 00`/`17 00 00`, so it is no validator: the end-marker tests decode
    with `lzo1x` (dev-dependency). (c) One maintainer, crate 3.5 months old (earlier name `am-lzo1x`), no MSRV
    declared (builds on 1.99). (d) Speed ≈ 250 MB/s compress, ≈ 850 MB/s decompress: enough.
  - Add a size guard in the wrapper: mipmaps above `MAX_PAA_TOTAL` are never passed to `compress` (concern 4 GiB).
- [ ] **Step 2: Check it against the source** (`~/.cargo/registry/src/*/rust-lzo1x-0.4.0/src/{lib,compress}.rs`):
  `#![forbid(unsafe_code)]`, no `unwrap`/indexing panics on hostile streams, `max_out` bounds every allocation, no
  `build.rs`, default features pull no dependencies (`cargo tree -p rust-lzo1x`), MIT in `LICENSE` and `Cargo.toml`,
  builds with Rust 1.99 on Linux and Windows (`cargo check --target x86_64-pc-windows-gnu` if the target is
  installed), RustSec, maintenance (releases, repository activity, maintainers).
- [ ] **Step 3: Gate.** PASS → go on. FAIL → stop and ask the maintainer (fallback: `lzokay-native` `compress`).

### Task 2: decompress PAA mipmaps with `rust-lzo1x`

**Files:**
- Modify: `crates/dayzmake-core/src/paa.rs` (the LZO branch of the mipmap reader, ~85–106)
- Test: `crates/dayzmake-core/tests/paa_mipmaps.rs`

**Interfaces:**
- Produces: nothing new; `Paa::read` behaves as before for valid input.

- [ ] **Step 1: Write the failing tests** in `paa_mipmaps.rs` (use the file's existing helper that builds a PAA from
  `(width, height, lzo, data)` mipmaps; the LZO stream from `lzo1x::compress` as the test already does):
  - `a_short_lzo_mipmap_is_an_error`: a 256×256 DXT1 mipmap whose LZO stream decodes to `raw - 8` bytes → `Paa::read`
    returns `Err`, and the message contains `"LZO"`.
  - `a_long_lzo_mipmap_is_an_error`: a stream that decodes to `raw + 8` bytes → `Err`.
  - `a_truncated_lzo_stream_is_an_error`: a valid stream with its last 3 bytes cut → `Err`.
- [ ] **Step 2: Run** `cargo test -p dayzmake-core --test paa_mipmaps`.
  Expected: the three new tests pass or fail depending on how `lzo1x` handles size mismatches; record which. Any of
  them that pass already pin the behaviour the switch must keep (note it in the report: no RED needed for those).
- [ ] **Step 3: Implement.** `cargo add -p dayzmake-core rust-lzo1x@0.4.0` (default features). Replace
  `lzo1x::decompress` with `rust_lzo1x::decompress(mip_data, decompressed_size)` and return
  `error!("Failed to decompress LZO-compressed mipmap: ...")` when it fails **or** when the result length is not
  `decompressed_size`. Keep the size checks before it unchanged.
- [ ] **Step 4: Run** `cargo test -p dayzmake-core` and `cargo test -p dayzmake-core --test fuzz_seeds`.
  Expected: all pass, including `lzo_compressed_mipmaps_come_back_uncompressed` and the PAA golden tests.
- [ ] **Step 5: Commit** `fix: PAA mipmaps decompress with rust-lzo1x` (message: the Task 1 review and the
  rejected alternatives from the Spec line).

### Task 3: compress PAA mipmaps with `rust-lzo1x`

**Files:**
- Modify: `crates/dayzmake-core/src/paa.rs` (`Paa::lzo_compress`, ~756–779)
- Create: `fuzz/fuzz_targets/paa_lzo_roundtrip.rs` (and its `[[bin]]` in `fuzz/Cargo.toml`, seeds in the corpus
  folder the other targets use)
- Test: `crates/dayzmake-core/tests/paa_api.rs`, `crates/dayzmake-core/tests/fuzz_seeds.rs`

**Interfaces:**
- Consumes: Task 2's decoder.
- Produces: `Paa::lzo_compress(&mut self) -> Result<(), Error>` unchanged (`rust_lzo1x::compress` cannot fail, so it
  still never fails).

- [ ] **Step 1: Write the failing tests** in `paa_api.rs`:
  - `lzo_compressed_mipmaps_decode_with_the_reference_decoder`: a 512×512 DXT1 and a 256×256 DXT5 texture with
    seeded pseudo-random blocks mixed with runs (fixed seed, `rand_chacha`); after `lzo_compress`, every mipmap with
    `lzo == true` decodes with `lzo1x::decompress` into exactly the raw size, equal to the original bytes.
  - `lzo_stream_ends_with_the_end_marker`: for the same textures, each compressed mipmap ends with `[0x11, 0, 0]`,
    and `lzo1x::decompress` of the stream with one byte appended is an error, while the stream itself decodes (the
    `rust-lzo1x` decoder accepts trailing bytes, so it cannot be the oracle here).
  - `lzo_compress_is_deterministic`: two runs on clones give equal `Paa::write` output.
  - `lzo_compress_uses_no_gpl2_only_code`: a compile-time pin is not possible; instead assert that the stream
    differs from `lzo1x::compress(.., CompressLevel::default())` for the 512×512 case **or** is shorter than the raw
    size — this test is RED only while `lzo1x` is still the compressor. If both compressors give identical bytes,
    drop this test and note it; Task 4's make target is then the only gate.
- [ ] **Step 2: Run** `cargo test -p dayzmake-core --test paa_api`.
  Expected: `lzo_compress_uses_no_gpl2_only_code` FAILS (the stream is `lzo1x`'s); the others pass (they pin the
  behaviour).
- [ ] **Step 3: Implement.** In `lzo_compress`, `rust_lzo1x::compress(&mipmap.data)`. Keep "replace only if
  shorter", the 128-pixel rule and the end-marker comment.
- [ ] **Step 4: Fuzz target** `paa_lzo_roundtrip`: input bytes → `rust_lzo1x::compress` →
  `rust_lzo1x::decompress(.., input.len())` → assert equal to input; also `rust_lzo1x::decompress` of the raw input
  must not panic; also decode with Task 2's PAA path
  by wrapping the input as one DXT1 mipmap when its length is a valid DXT1 size. Seeds: empty, 1 byte, 3 bytes,
  0xBFFF zero bytes, 0xC001 pseudo-random bytes. Add the seeds to `tests/fuzz_seeds.rs` like the other targets.
- [ ] **Step 5: Run** `cargo test -p dayzmake-core` and
  `cargo +nightly fuzz run paa_lzo_roundtrip -- -max_total_time=60`. Expected: all pass, no crash.
- [ ] **Step 6: Commit** `fix: PAA LZO compression uses rust-lzo1x instead of GPL-2.0-only lzo1x`.

### Task 4: `lzo1x` only as a dev-dependency, and a gate

**Files:**
- Modify: `crates/dayzmake-core/Cargo.toml` (remove `lzo1x` from `[dependencies]`, keep it in
  `[dev-dependencies]`), root `Cargo.toml` (keep the dev-dependency if the binary's tests use it), `deny.toml`
  (the `lzo1x` exception's comment: "dev-dependency only, reference decoder in tests; must not be a normal
  dependency, see `make no-gpl2-only`"), `Makefile` (target `no-gpl2-only`, added to `check`),
  `.github/workflows/*.yml` (the job that runs `make deny` also runs `make no-gpl2-only`),
  `crates/dayzmake-core/README.md` (licence section: all normal dependencies are compatible with GPL-3.0 and
  AGPL-3.0)

**Interfaces:**
- Produces: `make no-gpl2-only`.

- [ ] **Step 1: Write the gate.** `no-gpl2-only` fails when
  `cargo tree -p dayzmake-core --all-features -e normal,build -i lzo1x --locked` and the same for `-p dayzmake`
  find the package (exit status 0 = found = fail; "did not match" = pass). Print the path to `lzo1x` when it fails.
- [ ] **Step 2: Run** `make no-gpl2-only` before the `Cargo.toml` change.
  Expected: FAIL, naming `dayzmake-core` → `lzo1x`.
- [ ] **Step 3: Move `lzo1x`** to dev-dependencies only; `cargo build -p dayzmake-core --all-features` builds.
- [ ] **Step 4: Run** `make no-gpl2-only`, `make deny`, `make features`.
  Expected: all pass.
- [ ] **Step 5: Commit** `build: lzo1x is a test-only dependency; make no-gpl2-only guards it`.

### Task 5: release 0.6.1

**Files:** as in `5d29954`: `Cargo.toml` (dayzmake 3.2.3), `crates/dayzmake-core/Cargo.toml` (0.6.1, and the
root crate's dependency on it), `Cargo.lock`, `fuzz/Cargo.lock`, `README.md`, `crates/dayzmake-core/README.md`
(0.6.1: "PAA LZO uses rust-lzo1x; no GPL-2.0-only dependency"), `docs/book/src/reference/cli.md`,
`docs/book/src/reference/mcp.md`.

- [ ] **Step 1: Run** the full `make check` with the wrapper. Expected: pass.
- [ ] **Step 2: Check the packaged crate:** `cargo package -p dayzmake-core --locked --list` and
  `cargo tree -p dayzmake-core --all-features -e normal -i lzo1x` (expected: no match).
- [ ] **Step 3: Commit** `release: dayzmake 3.2.3 with dayzmake-core 0.6.1`; open the PR. Publishing and the tag
  wait for the maintainer.
- [ ] **Step 4 (after publishing, Náves side):** in Náves, `cargo update -p dayzmake-core` to 0.6.1 and
  `make deny` passes without a `lzo1x` exception; the in-game check of the terrain PAAs (readable LZO mipmaps, no
  flat tile colours, `AGENTS.md` of Náves) covers the new compressor's output.

### Follow-up (issue #146): reject every byte after the first LZO end marker

Found in the final review. The reader checks only that an LZO mipmap ends with `11 00 00`, because
`rust_lzo1x::decompress` does not report the input it used. A stream with a second `11 00 00` after the first
marker still reads.

- [ ] **Step 1:** Test `an_lzo_mipmap_with_two_end_markers_is_an_error` in `crates/dayzmake-core/tests/paa_mipmaps.rs`
  (valid stream + `11 00 00` → `Err` containing "LZO"). Expected: FAIL.
- [ ] **Step 2:** Ask `rust-lzo1x` upstream for a decode function that returns the consumed input length (or
  rejects trailing input). When it is released, require `consumed == mip_data.len()` in `paa.rs`.
- [ ] **Step 3:** Commit `fix: PAA reader rejects every byte after the LZO end marker`.
