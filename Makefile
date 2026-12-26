COVERAGE_MIN = 70

# Temporary and build folders never go under $HOME.
export TMPDIR ?= /tmp
export CARGO_TARGET_DIR ?= /var/tmp/dayzmake-target

CARGO = cargo
LOCKED = --locked
FUZZ_TIME ?= 10
# cargo-fuzz binaries from prebuilt releases default to a musl target, where sanitizers do not work.
FUZZ_HOST = $(shell rustc +nightly -vV | sed -n "s/^host: //p")

.PHONY: fmt fmt-check lint doc deny no-gpl2-only test fuzz cover coverage-check miri features docsrs book package-check check

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all --check

lint:
	$(CARGO) clippy --workspace --all-targets $(LOCKED) -- -D warnings

doc:
	RUSTDOCFLAGS="-D warnings" $(CARGO) doc --workspace --no-deps $(LOCKED)

deny:
	$(CARGO) deny check

# lzo1x is GPL-2.0-only. It may serve tests, but no normal or build dependency may reach it, on any target.
# `cargo tree -i` exits 0 and prints the path when it finds the package. Without a normal path it exits 0 and
# prints "nothing to print" (package only in dev-dependencies) or fails with "did not match" (not in the graph).
# Any other result, for example a cargo error, fails the gate.
no-gpl2-only:
	@set -u; \
	for pkg in dayzmake-core dayzmake; do \
	  rc=0; out=$$($(CARGO) tree -p $$pkg --all-features --target all -e normal,build -i lzo1x $(LOCKED) 2>&1) || rc=$$?; \
	  if [ $$rc -eq 0 ] && echo "$$out" | grep -q 'nothing to print'; then \
	    echo "ok: $$pkg has no normal or build dependency on lzo1x"; \
	  elif [ $$rc -ne 0 ] && echo "$$out" | grep -qE 'did not match any packages'; then \
	    echo "ok: $$pkg has no normal or build dependency on lzo1x"; \
	  elif [ $$rc -eq 0 ]; then \
	    echo "error: $$pkg depends on GPL-2.0-only lzo1x outside tests:"; echo "$$out"; exit 1; \
	  else \
	    echo "error: cargo tree failed for $$pkg:"; echo "$$out"; exit 1; \
	  fi; \
	done

test:
	$(CARGO) test --workspace --all-targets $(LOCKED)
	$(CARGO) test --workspace --doc $(LOCKED)

# Each target runs FUZZ_TIME seconds (10 by default; `make fuzz FUZZ_TIME=60` for longer).
fuzz:
	@if [ -d fuzz ] && $(CARGO) +nightly fuzz --help >/dev/null 2>&1; then \
	  cd fuzz && for t in $$($(CARGO) +nightly fuzz list 2>/dev/null); do \
	    mkdir -p $(TMPDIR)/dayzmake-fuzz/$$t; \
	    $(CARGO) +nightly fuzz run --target $(FUZZ_HOST) $$t $(TMPDIR)/dayzmake-fuzz/$$t corpus/$$t -- -max_total_time=$(FUZZ_TIME) || exit 1; \
	  done; \
	else \
	  echo "skipping fuzz: cargo-fuzz or nightly missing"; \
	fi

cover:
	$(CARGO) llvm-cov --workspace --all-features --lcov --output-path lcov.info

coverage-check:
	$(CARGO) llvm-cov --workspace --all-features --fail-under-lines $(COVERAGE_MIN)

miri:
	$(CARGO) +nightly miri test --workspace $(LOCKED)

# The library must build with each feature alone and with none.
features:
	$(CARGO) clippy -p dayzmake-core --no-default-features --lib $(LOCKED) -- -D warnings
	$(CARGO) clippy -p dayzmake-core --no-default-features --features sign --lib $(LOCKED) -- -D warnings
	$(CARGO) clippy -p dayzmake-core --no-default-features --features image --lib $(LOCKED) -- -D warnings
	$(CARGO) clippy -p dayzmake-core --no-default-features --features no-replace --lib $(LOCKED) -- -D warnings
	$(CARGO) clippy -p dayzmake-core --no-default-features --features navmesh --lib $(LOCKED) -- -D warnings
	$(CARGO) clippy -p dayzmake-core --no-default-features --features navmesh-testing --lib $(LOCKED) -- -D warnings
	$(CARGO) clippy -p dayzmake-core --no-default-features --features index --lib $(LOCKED) -- -D warnings
	$(CARGO) test -p dayzmake-core --features navmesh-testing --test navmesh_testing $(LOCKED)
	$(CARGO) test -p dayzmake-core --features navmesh-testing --doc $(LOCKED)
	$(CARGO) clippy -p dayzmake-core --no-default-features --features render --lib $(LOCKED) -- -D warnings
	$(CARGO) clippy -p dayzmake-core --no-default-features --features p3d-json --lib $(LOCKED) -- -D warnings
	$(CARGO) test -p dayzmake-core --features p3d-json --lib --test p3d_json --test p3d_glb --test fuzz_seeds $(LOCKED)
	$(CARGO) clippy -p dayzmake-core --all-features --all-targets $(LOCKED) -- -D warnings
	$(CARGO) test -p dayzmake-core --features render --lib --test render --test render_plan --test render_scene $(LOCKED)
	$(CARGO) test -p dayzmake-core --features render --doc $(LOCKED)
	$(CARGO) test -p dayzmake-core --no-default-features $(LOCKED)

# docs.rs builds with nightly, `--cfg docsrs` and all features.
docsrs:
	@if $(CARGO) +nightly --version >/dev/null 2>&1; then \
	  RUSTDOCFLAGS="--cfg docsrs -D warnings" $(CARGO) +nightly doc -p dayzmake-core --all-features --no-deps $(LOCKED); \
	else \
	  echo "skipping docsrs: nightly missing"; \
	fi

# The HTML documentation (mdBook, docs/book). The output goes below the target dir, never into the source tree.
book:
	@if command -v mdbook >/dev/null 2>&1; then \
	  mdbook build docs/book -d $(CARGO_TARGET_DIR)/book; \
	else \
	  echo "skipping book: mdbook missing"; \
	fi

# Packages both crates (the CLI against the packaged core). CI runs it without --allow-dirty.
#
# cargo verifies the CLI against a temporary local registry: it unpacks the packaged dayzmake-core into
# $CARGO_HOME/registry/src/-<hash>/ and builds it in the dev profile of the target dir. Registry crates are
# never rebuilt for the same version, so both the unpacked copy and its build go stale when the core changes
# and the CLI would be checked against an old core (#29). Remove both first: only the local-registry copies
# (directory names starting with "-", never the crates.io sources) and only the dev-profile core artifacts.
package-check:
	cargo_home="$${CARGO_HOME:-$${HOME:?}/.cargo}"; rm -rf "$$cargo_home"/registry/src/-*/dayzmake-core-*
	$(CARGO) clean -p dayzmake-core --profile dev
	$(CARGO) package --workspace $(LOCKED) --allow-dirty

check: fmt-check lint doc deny no-gpl2-only test features docsrs book package-check fuzz coverage-check
