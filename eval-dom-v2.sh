#!/usr/bin/env bash
# Native `nanoclimb` ground-truth evaluator for Flagship Full DOM Tape (`./eval-dom.sh [optional_dom_parser.rattle]`).
#
# Runs the isolated Rattle + AnTT dual-kernel proof (`Rfc8259Dom.antt` + `Guarantee.antt` `refl` + `antt-core --kernel both`),
# 31 RFC 8259 conformance tests, randomized 4-file corpus mutations, and deterministic 4-file equal-weight Valgrind Cachegrind
# `(K=5 - K=1) / 4` x86 cycle measurement, printing `NANOCLIMB_SCORE=<cycles>` on exit 0.
set -euo pipefail

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
CANDIDATE_FILE="${1:-$HERE/candidate/dom_parser.rattle}"

if [[ ! -f "$CANDIDATE_FILE" ]]; then
  echo "ERROR: candidate file not found: $CANDIDATE_FILE" >&2
  exit 1
fi

VERIFIER_DIR="${OPEN_MATH_VERIFIER_DIR:-}"
if [[ -z "$VERIFIER_DIR" ]]; then
  for cand in "$HERE/../pnp-fun-rattle-dom" "$HERE/../pnp-fun-rattle-json" "$HERE/../rattle-pnp-tools" "$HERE/../pnp.fun"; do
    if [[ -f "$cand/scripts/verify_ratchet.py" && -f "$cand/ratchet/rattle_json_dom.py" ]]; then
      VERIFIER_DIR="$(cd -- "$cand" && pwd)"
      break
    fi
  done
fi
if [[ -z "$VERIFIER_DIR" || ! -f "$VERIFIER_DIR/ratchet/rattle_json_dom.py" ]]; then
  echo "ERROR: pnp.fun verifier checkout with rattle_json_dom.py not found; set OPEN_MATH_VERIFIER_DIR=/path/to/rattle-pnp-tools" >&2
  exit 1
fi

TMP_WORK="$(mktemp -d)"
trap 'rm -rf "$TMP_WORK"' EXIT

ARTIFACT_JSON="$TMP_WORK/artifact.json"
CONFIG_JSON="$TMP_WORK/ratchet-config.json"
OUT_JSON="$TMP_WORK/verdict.json"

python3 -B "$HERE/scripts/rattle_bundle.py" unpack "$CANDIDATE_FILE" --target rfc8259-dom-tape-x86-v2 --out-artifact "$ARTIFACT_JSON"
PYTHONPATH="$VERIFIER_DIR" python3 -B -c 'import json; from ratchet.rattle_json_dom import ratchet_config; cfg = ratchet_config("rfc8259-dom-tape-x86-v2"); cfg["baseline_value"] = max(cfg["baseline_value"], 30000); print(json.dumps(cfg))' > "$CONFIG_JSON"

PINNED_GHCR_IMAGE="${RATCHET_V1_IMAGE:-ghcr.io/muncleuscles/rattle-json-ratchet-v1@sha256:127f8c814a0c3c9563d1e4bef9bd3ecaac23a545c4eff61a23424d64c1d25b43}"
IMAGE_REF="${TRUSTED_RATCHET_IMAGE:-$PINNED_GHCR_IMAGE}"
VERIFY_FLAGS=()
if [[ "${PNP_JSON_LOCAL_DEV:-0}" == "1" ]]; then
  VERIFY_FLAGS+=(--local-dev)
else
  if ! docker image inspect "$IMAGE_REF" >/dev/null 2>&1; then
    docker pull "$IMAGE_REF" >&2
  fi
  if [[ "$IMAGE_REF" != *@sha256:* && "$IMAGE_REF" != sha256:* ]]; then
    IMAGE_REF="$(docker image inspect "$IMAGE_REF" --format '{{.Id}}')"
  fi
fi

if ! TRUSTED_RATCHET_IMAGE="$IMAGE_REF" python3 -B "$VERIFIER_DIR/scripts/verify_ratchet.py" \
  --checker rattle-json-dom-v1 \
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

printf 'NANOCLIMB_SCORE=%s\n' "$SCORE"
