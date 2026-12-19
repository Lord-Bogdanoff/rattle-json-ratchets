#!/usr/bin/env bash
# Native `nanoclimb` ground-truth evaluator (`./eval.sh [optional_candidate.rattle]`).
#
# Runs the isolated Rattle + AnTT dual-kernel proof (`Guarantee.antt` `refl` + `antt-core --kernel both`),
# 31 RFC 8259 conformance tests, salted corpus mutations, and deterministic Valgrind Cachegrind
# `(K=5 - K=1) / 4` x86 cycle measurement, printing `NANOCLIMB_SCORE=<cycles>` on exit 0.
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
CANDIDATE_FILE="${1:-$HERE/candidate/parser.rattle}"

if [[ ! -f "$CANDIDATE_FILE" ]]; then
  echo "ERROR: candidate file not found: $CANDIDATE_FILE" >&2
  exit 1
fi

# Locate pinned pnp.fun verifier checkout (`OPEN_MATH_VERIFIER_DIR`, `../pnp-fun-rattle-json`, or `../rattle-pnp-tools`)
VERIFIER_DIR="${OPEN_MATH_VERIFIER_DIR:-}"
if [[ -z "$VERIFIER_DIR" ]]; then
  for cand in "$HERE/../pnp-fun-rattle-json" "$HERE/../rattle-pnp-tools" "$HERE/../pnp.fun"; do
    if [[ -f "$cand/scripts/verify_ratchet.py" ]]; then
      VERIFIER_DIR="$(cd -- "$cand" && pwd)"
      break
    fi
  done
fi
if [[ -z "$VERIFIER_DIR" || ! -f "$VERIFIER_DIR/scripts/verify_ratchet.py" ]]; then
  echo "ERROR: pnp.fun verifier checkout not found; set OPEN_MATH_VERIFIER_DIR=/path/to/rattle-pnp-tools" >&2
  exit 1
fi

TMP_WORK="$(mktemp -d)"
trap 'rm -rf "$TMP_WORK"' EXIT

ARTIFACT_JSON="$TMP_WORK/artifact.json"
CONFIG_JSON="$TMP_WORK/ratchet-config.json"
OUT_JSON="$TMP_WORK/verdict.json"

python3 -B "$HERE/scripts/rattle_bundle.py" unpack "$CANDIDATE_FILE" --out-artifact "$ARTIFACT_JSON"
PYTHONPATH="$VERIFIER_DIR" python3 -B -c 'import json, sys; from ratchet.rattle_json import ratchet_config; t = json.load(open(sys.argv[1], encoding="utf-8"))["target"]; print(json.dumps(ratchet_config(t)))' "$ARTIFACT_JSON" > "$CONFIG_JSON"

# Resolve pinned verifier Docker image (`TRUSTED_RATCHET_IMAGE` / `RATCHET_V1_IMAGE` / public GHCR digest)
PINNED_GHCR_IMAGE="ghcr.io/muncleuscles/rattle-json-ratchet-v1@sha256:127f8c814a0c3c9563d1e4bef9bd3ecaac23a545c4eff61a23424d64c1d25b43"
IMAGE_REF="${TRUSTED_RATCHET_IMAGE:-${RATCHET_V1_IMAGE:-}}"
VERIFY_FLAGS=()
if [[ "${PNP_JSON_LOCAL_DEV:-0}" == "1" ]]; then
  VERIFY_FLAGS+=(--local-dev)
else
  if [[ -z "$IMAGE_REF" ]]; then
    if command -v docker >/dev/null 2>&1 && docker image inspect "$PINNED_GHCR_IMAGE" >/dev/null 2>&1; then
      IMAGE_REF="$PINNED_GHCR_IMAGE"
    elif command -v docker >/dev/null 2>&1 && docker image inspect open-math-rattle-ratchet-v1 >/dev/null 2>&1; then
      IMAGE_REF="$(docker image inspect open-math-rattle-ratchet-v1 --format '{{.Id}}')"
    else
      IMAGE_REF="$PINNED_GHCR_IMAGE"
    fi
  fi
  if ! docker image inspect "$IMAGE_REF" >/dev/null 2>&1; then
    docker pull "$IMAGE_REF" >&2
  fi
fi

if ! TRUSTED_RATCHET_IMAGE="$IMAGE_REF" python3 -B "$VERIFIER_DIR/scripts/verify_ratchet.py" \
  --checker rattle-json-v1 \
  --artifact "$ARTIFACT_JSON" \
  --ratchet-config "$CONFIG_JSON" \
  --output "$OUT_JSON" \
  "${VERIFY_FLAGS[@]}" >&2; then
  if [[ -f "$OUT_JSON" ]]; then
    cat "$OUT_JSON" >&2
  fi
  exit 1
fi

SCORE="$(python3 -B -c '
import json, sys
v = json.loads(open(sys.argv[1], encoding="utf-8").read())
mv = v.get("ratchet", {}).get("metric_value")
if v.get("result") != "pass" or not isinstance(mv, int):
    sys.stderr.write(json.dumps(v, indent=2) + "\n")
    sys.exit(1)
print(mv)
' "$OUT_JSON")"

if [[ -f "$HERE/scores.json" ]]; then
  python3 -B - "$HERE/scores.json" "$SCORE" >&2 <<'PY'
import json, math, sys
from pathlib import Path
data = json.loads(Path(sys.argv[1]).read_text(encoding='utf-8'))
inc = int(data.get('incumbent', 1899))
cur = int(sys.argv[2])
step = 25 if inc <= 1899 else 500
ceil_step = max(1, inc - step)
s2 = min(math.floor(inc * 0.98), ceil_step)
s6 = min(math.floor(inc * 0.94), ceil_step)
s15 = min(math.floor(inc * 0.85), ceil_step)
print(f"[rattle-arena] incumbent={inc} candidate={cur} | stretch_targets: step_-2%={s2} (1.0x) leap_-6%={s6} (2.0x) architectural_-15%={s15} (4.0x)")
PY
fi

printf 'NANOCLIMB_SCORE=%s\n' "$SCORE"
