# LZO without GPL-2.0-only code (dayzmake-core 0.6.1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dayzmake-core` no longer links `lzo1x` (licence `GPL-2.0`, only), so that programs under GPL-3.0 or
AGPL-3.0 (Náves) can use it; PAA LZO compression and decompression use `lzokay-native` (MIT), which the core
already uses for ODOL. Release as `dayzmake-core` 0.6.1.

**Architecture:** Two call sites change, both in `crates/dayzmake-core/src/paa.rs`: the mipmap decompressor
(`lzo1x::decompress`, line ~104) and `Paa::lzo_compress` (`lzo1x::compress`, line ~768). `lzokay-native` gets its
`compress` feature. `lzo1x` stays only as a **dev-dependency**, as an independent reference decoder in the tests
(dev-dependencies never reach the dependents of the crate). A make target proves that no normal dependency path
reaches `lzo1x`.

**Tech Stack:** Rust 1.99 (edition 2024), `lzokay-native` 0.2.1 (`compress`, `decompress`), `lzo1x` 0.2.2
(dev-dependency only), `cargo tree`, `cargo deny`.

**Spec:** no design document. Found in Náves (2026-12-03): adding `dayzmake-core` 0.6.0 to Náves fails `cargo deny`
because `lzo1x` 0.2.2 declares `license = "GPL-2.0"` (no "or later"; LICENSE is GPL v2, sources have no headers).
GPL-2.0-only code cannot be combined with AGPL-3.0-or-later. `dayzmake`'s own `deny.toml` has an exception for it
(lines 16–19). Maintainer: fix it in dayzmake.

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
- The `lzokay-native` review (AGENTS.md *Dependencies*) is redone for the `compress` feature, which adds code with
  about 40 `unsafe` occurrences (`src/compress.rs`); the result goes into the commit message of Task 2.

## Review Focus

1. **A stream with bytes after the LZO end marker** (`11 00 00`): the game rejects such a mipmap (the reason for
   the comment at `paa.rs` ~766; Náves strips stray bytes). The new compressor must end on the marker. Task 2 test
   `lzo_stream_ends_with_the_end_marker`.
2. **A mipmap that decodes to fewer or more bytes than its DXT size** (a truncated or hostile PAA): `lzo1x::decompress`
   fills a fixed buffer; the replacement must give an error, not short data or a panic. Task 1 tests
   `a_short_lzo_mipmap_is_an_error` and `a_long_lzo_mipmap_is_an_error`.
3. **Undefined behaviour in `lzokay-native`'s compressor** (its `unsafe` blocks on odd sizes: 0, 1, 3 bytes, sizes
   near the window size 0xBFFF, highly repetitive data). Task 2 runs the round-trip test under Miri and adds the fuzz
   target `paa_lzo_roundtrip`.
4. **Interoperability:** a stream from the new compressor must decode with an independent LZO1X decoder (the game's
   is not available in tests). Task 2 test `lzo_compressed_mipmaps_decode_with_the_reference_decoder` (`lzo1x` as
   dev-dependency).
5. **`lzo1x` comes back through another path** (a later dependency, a feature, the binary). Task 3 target
   `make no-gpl2-only` in `make check` and in CI.

---

### Task 1: decompress PAA mipmaps with `lzokay-native`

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
- [ ] **Step 3: Implement.** Replace `lzo1x::decompress` with
  `lzokay_native::decompress_all_bounded(mip_data, decompressed_size)` and return
  `error!("Failed to decompress LZO-compressed mipmap: ...")` when it fails **or** when the result length is not
  `decompressed_size`. Keep the size checks before it unchanged.
- [ ] **Step 4: Run** `cargo test -p dayzmake-core` and `cargo test -p dayzmake-core --test fuzz_seeds`.
  Expected: all pass, including `lzo_compressed_mipmaps_come_back_uncompressed` and the PAA golden tests.
- [ ] **Step 5: Commit** `fix: PAA mipmaps decompress with lzokay-native`.

### Task 2: compress PAA mipmaps with `lzokay-native`

**Files:**
- Modify: `crates/dayzmake-core/Cargo.toml` (`lzokay-native` features `["compress", "decompress"]`), `src/paa.rs`
  (`Paa::lzo_compress`, ~756–779)
- Create: `fuzz/fuzz_targets/paa_lzo_roundtrip.rs` (and its `[[bin]]` in `fuzz/Cargo.toml`, seeds in the corpus
  folder the other targets use)
- Test: `crates/dayzmake-core/tests/paa_api.rs`, `crates/dayzmake-core/tests/fuzz_seeds.rs`

**Interfaces:**
- Consumes: Task 1's decoder.
- Produces: `Paa::lzo_compress(&mut self) -> Result<(), Error>` unchanged in signature; it now returns `Err` when the
  compressor fails (the doc comment's "Currently never fails" changes to say when).

- [ ] **Step 1: Write the failing tests** in `paa_api.rs`:
  - `lzo_compressed_mipmaps_decode_with_the_reference_decoder`: a 512×512 DXT1 and a 256×256 DXT5 texture with
    seeded pseudo-random blocks mixed with runs (fixed seed, `rand_chacha`); after `lzo_compress`, every mipmap with
    `lzo == true` decodes with `lzo1x::decompress` into exactly the raw size, equal to the original bytes.
  - `lzo_stream_ends_with_the_end_marker`: for the same textures, each compressed mipmap ends with `[0x11, 0, 0]`,
    and `lzokay_native::decompress_all` of the stream without its last byte is an error (no bytes after the marker).
  - `lzo_compress_is_deterministic`: two runs on clones give equal `Paa::write` output.
  - `lzo_compress_uses_no_gpl2_only_code`: a compile-time pin is not possible; instead assert that the stream
    differs from `lzo1x::compress(.., CompressLevel::default())` for the 512×512 case **or** is shorter than the raw
    size — this test is RED only while `lzo1x` is still the compressor. If both compressors give identical bytes,
    drop this test and note it; Task 3's make target is then the only gate.
- [ ] **Step 2: Run** `cargo test -p dayzmake-core --test paa_api`.
  Expected: `lzo_compress_uses_no_gpl2_only_code` FAILS (the stream is `lzo1x`'s); the others pass (they pin the
  behaviour).
- [ ] **Step 3: Implement.** In `lzo_compress`, `lzokay_native::compress(&mipmap.data)`; map its error to
  `error!("LZO compression of mipmap {index} failed: ...")`. Keep "replace only if shorter" and the 128-pixel rule.
  Update the doc comment (`# Errors`).
- [ ] **Step 4: Fuzz target** `paa_lzo_roundtrip`: input bytes → `lzokay_native::compress` → `lzo1x`-free
  `lzokay_native::decompress_all_bounded(.., input.len())` → assert equal to input; also decode with Task 1's PAA path
  by wrapping the input as one DXT1 mipmap when its length is a valid DXT1 size. Seeds: empty, 1 byte, 3 bytes,
  0xBFFF zero bytes, 0xC001 pseudo-random bytes. Add the seeds to `tests/fuzz_seeds.rs` like the other targets.
- [ ] **Step 5: Run** `cargo test -p dayzmake-core`, `cargo +nightly fuzz run paa_lzo_roundtrip -- -max_total_time=60`
  and `cargo +nightly miri test -p dayzmake-core --test paa_api lzo_` (the compressor's `unsafe` under Miri).
  Expected: all pass; Miri reports no undefined behaviour. If Miri reports UB in `lzokay-native`, stop and ask the
  maintainer (the crate then fails the review).
- [ ] **Step 6: Review `lzokay-native` 0.2.1 with `compress`** (AGENTS.md *Dependencies*): read `src/compress.rs`,
  judge each `unsafe` block (bounds, aliasing, uninitialised memory), RustSec, maintenance (repository
  `arma-tools/lzokay-native-rs`, last release, issues). Result into the commit message.
- [ ] **Step 7: Commit** `fix: PAA LZO compression uses lzokay-native instead of GPL-2.0-only lzo1x`.

### Task 3: `lzo1x` only as a dev-dependency, and a gate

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

### Task 4: release 0.6.1

**Files:** as in `5d29954`: `Cargo.toml` (dayzmake 3.2.3), `crates/dayzmake-core/Cargo.toml` (0.6.1, and the
root crate's dependency on it), `Cargo.lock`, `fuzz/Cargo.lock`, `README.md`, `crates/dayzmake-core/README.md`
(0.6.1: "PAA LZO uses lzokay-native; no GPL-2.0-only dependency"), `docs/book/src/reference/cli.md`,
`docs/book/src/reference/mcp.md`.

- [ ] **Step 1: Run** the full `make check` with the wrapper. Expected: pass.
- [ ] **Step 2: Check the packaged crate:** `cargo package -p dayzmake-core --locked --list` and
  `cargo tree -p dayzmake-core --all-features -e normal -i lzo1x` (expected: no match).
- [ ] **Step 3: Commit** `release: dayzmake 3.2.3 with dayzmake-core 0.6.1`; open the PR. Publishing and the tag
  wait for the maintainer.
- [ ] **Step 4 (after publishing, Náves side):** in Náves, `cargo update -p dayzmake-core` to 0.6.1 and
  `make deny` passes without a `lzo1x` exception; the in-game check of the terrain PAAs (readable LZO mipmaps, no
  flat tile colours, `AGENTS.md` of Náves) covers the new compressor's output.
