#!/usr/bin/env bash
# Build `build/lib/librattle_json.so` (`-O3 --whole-program`) exporting the C ABI (`include/rattle_json.h`)
# backed directly by the verified `candidate/dom_parser.rattle` (`json_dom_candidate`) and `json_dom_spec`.
#
# Works out of the box on any x86-64 Linux machine with EITHER:
#   - Docker + `gcc` (uses the pre-bootstrapped `ghcr.io/muncleuscles/rattle-json-ratchet-v1` toolchain in ~8s), OR
#   - Local `RATCHET_BIN` (`rattle`) + `RATCHET_PREBUILT` (`prebuilt/`).
#
# Usage:
#   ./scripts/build_ffi_lib.sh [candidate/dom_parser.rattle]
set -euo pipefail

DOM_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CAND_RATTLE="${1:-$DOM_ROOT/candidate/dom_parser.rattle}"
OUT_LIB_DIR="$DOM_ROOT/build/lib"
WORK="$DOM_ROOT/build/ffi"
THREADS="${RATTLE_THREADS:-4}"
DOCKER_IMAGE="${RATCHET_V1_IMAGE:-ghcr.io/muncleuscles/rattle-json-ratchet-v1@sha256:127f8c814a0c3c9563d1e4bef9bd3ecaac23a545c4eff61a23424d64c1d25b43}"

mkdir -p "$OUT_LIB_DIR" "$WORK/cand"

# Extract `src/lib.rt` from the `.rattle` bundle (or accept a directory directly)
if [[ -d "$CAND_RATTLE" ]]; then
  cp -f "$CAND_RATTLE/src/lib.rt" "$WORK/cand/lib.rt"
else
  python3 -B - "$DOM_ROOT/scripts/rattle_bundle.py" "$CAND_RATTLE" "$WORK/cand/lib.rt" <<'PY'
import importlib.util, sys
from pathlib import Path
spec = importlib.util.spec_from_file_location("rb", sys.argv[1])
rb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rb)
art = rb.unpack_rattle_text(Path(sys.argv[2]).read_text(encoding="utf-8"), target="rfc8259-dom-tape-x86")
Path(sys.argv[3]).write_text(art["source"], encoding="utf-8")
PY
fi

if [[ -n "${RATCHET_BIN:-}" && -x "${RATCHET_BIN}" && -d "${RATCHET_PREBUILT:-$DOM_ROOT/prebuilt}" ]]; then
  RATTLE="$RATCHET_BIN"
  PREBUILT="${RATCHET_PREBUILT:-$DOM_ROOT/prebuilt}"
  export GLIBC_TUNABLES="glibc.malloc.top_pad=67108864:glibc.malloc.hugetlb=1:glibc.malloc.tcache_count=1000"

  "$RATTLE" interface --crate-name json_dom_candidate --threads "$THREADS" \
    --output "$WORK/json_dom_candidate.rti" --codegen-output "$WORK/json_dom_candidate.rtc" \
    --interface "$PREBUILT/crates/core.interface" --interface "$PREBUILT/crates/alloc.interface" --interface "$PREBUILT/crates/json_dom_spec.interface" \
    --codegen-interface "$PREBUILT/crates/core.codegen-interface" --codegen-interface "$PREBUILT/crates/alloc.codegen-interface" --codegen-interface "$PREBUILT/crates/json_dom_spec.codegen-interface" \
    "$WORK/cand/lib.rt"

  "$RATTLE" bodies --crate-name json_dom_candidate --threads "$THREADS" \
    --output "$WORK/json_dom_candidate.bodies" \
    --interface "$PREBUILT/crates/core.interface" --interface "$PREBUILT/crates/alloc.interface" --interface "$PREBUILT/crates/json_dom_spec.interface" \
    --codegen-interface "$PREBUILT/crates/core.codegen-interface" --codegen-interface "$PREBUILT/crates/alloc.codegen-interface" --codegen-interface "$PREBUILT/crates/json_dom_spec.codegen-interface" \
    "$WORK/cand/lib.rt"

  "$RATTLE" bodies --crate-name rattle_json_ffi --threads "$THREADS" \
    --output "$WORK/rattle_json_ffi.rtb" \
    --interface "$PREBUILT/crates/core.interface" --interface "$PREBUILT/crates/std.interface" --interface "$PREBUILT/crates/json_dom_spec.interface" --interface "$WORK/json_dom_candidate.rti" \
    --codegen-interface "$PREBUILT/crates/core.codegen-interface" --codegen-interface "$PREBUILT/crates/std.codegen-interface" --codegen-interface "$PREBUILT/crates/json_dom_spec.codegen-interface" --codegen-interface "$WORK/json_dom_candidate.rtc" \
    "$DOM_ROOT/ffi/rattle_json_ffi/src/lib.rt"

  "$RATTLE" object --crate-name rattle_json_ffi --threads "$THREADS" -O3 --whole-program \
    --output "$WORK/rattle_json_ffi.program.rts" "$WORK/rattle_json_ffi.rtb" \
    "$PREBUILT/crates/core.bodies" "$PREBUILT/crates/os.bodies" "$PREBUILT/crates/access.bodies" \
    "$PREBUILT/crates/heap.bodies" "$PREBUILT/crates/global.bodies" "$PREBUILT/crates/alloc.bodies" \
    "$PREBUILT/crates/std.bodies" "$PREBUILT/crates/json_dom_spec.bodies" "$WORK/json_dom_candidate.bodies"

  "$RATTLE" imports --crate-name rattle_json_ffi --threads "$THREADS" \
    --output "$WORK/imports.o" "$WORK/rattle_json_ffi.program.rts"

  gcc -shared -Wl,-z,nodelete -Wl,--whole-archive "$WORK/imports.o" -Wl,--no-whole-archive \
    -o "$WORK/shared_image.so" -lc -lpthread

  "$RATTLE" link --unproved --crate-name rattle_json_ffi --threads "$THREADS" \
    --image "$WORK/shared_image.so" --output "$OUT_LIB_DIR/librattle_json.so" \
    "$WORK/rattle_json_ffi.program.rts"
else
  docker run --rm --platform=linux/amd64 --user "$(id -u):$(id -g)" \
    -v "$DOM_ROOT:/work" -w /work --entrypoint /bin/bash "$DOCKER_IMAGE" -c "
      set -euo pipefail
      P=/opt/rattle/prebuilt
      R=/opt/rattle/bin/rattle
      W=/work/build/ffi
      export GLIBC_TUNABLES='glibc.malloc.top_pad=67108864:glibc.malloc.hugetlb=1:glibc.malloc.tcache_count=1000'
      \"\$R\" interface --crate-name json_dom_candidate --threads $THREADS \
        --output \"\$W/json_dom_candidate.rti\" --codegen-output \"\$W/json_dom_candidate.rtc\" \
        --interface \"\$P/crates/core.interface\" --interface \"\$P/crates/alloc.interface\" --interface \"\$P/crates/json_dom_spec.interface\" \
        --codegen-interface \"\$P/crates/core.codegen-interface\" --codegen-interface \"\$P/crates/alloc.codegen-interface\" --codegen-interface \"\$P/crates/json_dom_spec.codegen-interface\" \
        \"\$W/cand/lib.rt\"
      \"\$R\" bodies --crate-name json_dom_candidate --threads $THREADS \
        --output \"\$W/json_dom_candidate.bodies\" \
        --interface \"\$P/crates/core.interface\" --interface \"\$P/crates/alloc.interface\" --interface \"\$P/crates/json_dom_spec.interface\" \
        --codegen-interface \"\$P/crates/core.codegen-interface\" --codegen-interface \"\$P/crates/alloc.codegen-interface\" --codegen-interface \"\$P/crates/json_dom_spec.codegen-interface\" \
        \"\$W/cand/lib.rt\"
      \"\$R\" bodies --crate-name rattle_json_ffi --threads $THREADS \
        --output \"\$W/rattle_json_ffi.rtb\" \
        --interface \"\$P/crates/core.interface\" --interface \"\$P/crates/std.interface\" --interface \"\$P/crates/json_dom_spec.interface\" --interface \"\$W/json_dom_candidate.rti\" \
        --codegen-interface \"\$P/crates/core.codegen-interface\" --codegen-interface \"\$P/crates/std.codegen-interface\" --codegen-interface \"\$P/crates/json_dom_spec.codegen-interface\" --codegen-interface \"\$W/json_dom_candidate.rtc\" \
        /work/ffi/rattle_json_ffi/src/lib.rt
      \"\$R\" object --crate-name rattle_json_ffi --threads $THREADS -O3 --whole-program \
        --output \"\$W/rattle_json_ffi.program.rts\" \"\$W/rattle_json_ffi.rtb\" \
        \"\$P/crates/core.bodies\" \"\$P/crates/os.bodies\" \"\$P/crates/access.bodies\" \
        \"\$P/crates/heap.bodies\" \"\$P/crates/global.bodies\" \"\$P/crates/alloc.bodies\" \
        \"\$P/crates/std.bodies\" \"\$P/crates/json_dom_spec.bodies\" \"\$W/json_dom_candidate.bodies\"
      \"\$R\" imports --crate-name rattle_json_ffi --threads $THREADS \
        --output \"\$W/imports.o\" \"\$W/rattle_json_ffi.program.rts\"
    "
  gcc -shared -Wl,-z,nodelete -Wl,--whole-archive "$WORK/imports.o" -Wl,--no-whole-archive \
    -o "$WORK/shared_image.so" -lc -lpthread
  docker run --rm --platform=linux/amd64 --user "$(id -u):$(id -g)" \
    -v "$DOM_ROOT:/work" -w /work --entrypoint /bin/bash "$DOCKER_IMAGE" -c "
      set -euo pipefail
      /opt/rattle/bin/rattle link --unproved --crate-name rattle_json_ffi --threads $THREADS \
        --image /work/build/ffi/shared_image.so --output /work/build/lib/librattle_json.so \
        /work/build/ffi/rattle_json_ffi.program.rts
    "
fi

chmod 0755 "$OUT_LIB_DIR/librattle_json.so"
echo "=== Built $OUT_LIB_DIR/librattle_json.so ==="
