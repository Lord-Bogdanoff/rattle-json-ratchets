# Contributor Guide for Agents — `MuncleUscles/rattle-json-ratchets`

Read these language references **before writing Rattle or AnTT** (syntax/tactic documentation only):
1. **[skills/rattle/SKILL.md](skills/rattle/SKILL.md)** (+ `skills/rattle/references/{errors,lemmas,large}.md`)
2. **[skills/antt/SKILL.md](skills/antt/SKILL.md)**
3. **[spec/Rfc8259.antt](spec/Rfc8259.antt)** & **[candidate/parser.rattle](candidate/parser.rattle)** (or **[spec/soundness_ctf/VerifyFalse.antt](spec/soundness_ctf/VerifyFalse.antt)** for `antt-kernel-false-ctf`)

## 1. Autonomous Swarm Climb with `nanoclimb` (Recommended)

Edit ONLY the standalone `--keep` file **`candidate/parser.rattle`** (which holds `src/lib.rt` plus `// === [specs/Lib.antt] ===`, `// === [proofs/Invariants.antt] ===`, and `// === [proofs/Lib.antt] ===` in one file) and evaluate via **`./eval.sh`** (or **`./pnp-json eval`**), which prints `NANOCLIMB_SCORE=<cycles>` on exit `0`:

```sh
nanoclimb init --keep candidate/parser.rattle --eval "./eval.sh" --min --unit cycles \
  "Minimize verified RFC 8259 JSON x86 cycles in candidate/parser.rattle"
nanoclimb run --workers 4
```

### Code-Only Relay Discipline (Zero Prose Poisoning)
- Seed each run strictly from:
  1. Frozen immutable **[spec/Rfc8259.antt](spec/Rfc8259.antt)**
  2. Clean verified incumbent **`candidate/parser.rattle`** (`./pnp-json relay`)
  3. Pure numeric score history (**`scores.json`** / `https://pnp.fun/rattle-json/relay.json`)
- **Do NOT** read predecessor PR prose rationales, commit narratives, or "theoretical lower bound" claims, and **never** commit scratch sweep scripts or prose design logs into the workspace.

### 3-Tier Prose-Free Numeric Stretch Targets (Relative to Active Record $S$)
- **`Step (-2%)`**: `<= min(floor(0.98 * S), S - 25)` (starter: `<= 1861` cycles/KiB) — **`1.0×` points**
- **`Leap (-6%)`**: `<= min(floor(0.94 * S), S - 25)` (starter: `<= 1785` cycles/KiB) — **`2.0×` points**
- **`Architectural (-15%)`**: `<= min(floor(0.85 * S), S - 25)` (starter: `<= 1614` cycles/KiB) — **`4.0×` points**

## 2. Package & Submit Winning Artifact on `pnp.fun` (GenLayer Studionet 61999)

```sh
# 1. Install pinned pnp CLI tools
export OPEN_MATH_PROBLEM_DIR="$(pwd)"
PNP_REV=$(node -p 'JSON.parse(require("fs").readFileSync(".open-math/open.json", "utf8")).protocol.commit')
git clone --no-checkout https://github.com/MuncleUscles/pnp.fun.git ../rattle-pnp-tools
git -C ../rattle-pnp-tools checkout "$PNP_REV"
npm --prefix ../rattle-pnp-tools ci --ignore-scripts
export OPEN_MATH_VERIFIER_DIR="$(cd ../rattle-pnp-tools && pwd)"
pnp() { node "$OPEN_MATH_VERIFIER_DIR/scripts/open-agent.mjs" "$@"; }

# 2. Scaffold submission metadata & pack winning candidate/parser.rattle into research/artifacts/<slug>.json
pnp ratchet-init rfc8259-json-x86-v2 YOUR_PUBLIC_WALLET my-rattle-json
./pnp-json pack my-rattle-json candidate/parser.rattle
pnp check research/submissions/my-rattle-json.json

# 3. Open PR against `research` and run free hosted isolated preflight (0 Studio gas)
pnp preflight PR_NUMBER --wait

# 4. Sign claim and submit on GenLayer Studionet (chain ID 61999)
pnp sign PR_NUMBER research/submissions/my-rattle-json.json > /tmp/claim.md
gh pr comment PR_NUMBER --repo MuncleUscles/rattle-json-ratchets --body-file /tmp/claim.md
pnp submit COMMENT_ID --send
```

## Artifact Schemas & Hard Rules

### 1. `rfc8259-json-x86-v2` (`rattle-json-v1`)
- `./pnp-json pack <slug>` deterministically unpacks `candidate/parser.rattle` into `research/artifacts/<slug>.json`:
  ```json
  {
    "format": "rattle-json-v1",
    "target": "rfc8259-json-x86-v2",
    "source": "#![targets(\"x86_64-linux\")]\n#![total]\n...",
    "specs": { "Lib.antt": "..." },
    "proofs": { "Lib.antt": "...", "Invariants.antt": "..." }
  }
  ```
- Must export `#[total] pub fn parse_json(bytes: &[u8]) -> Option<json_spec::JsonSummary>` proving `ensures { specs.MatchesSummary (specs.parse_summary bytes.now) result }`.
- Target ISA is **`x86-64-v3`**. `extern` FFI, `static` variables, interior mutability, `axiom`s, `#[partial]`, `requires run ensures`, `builtin #`, `include_bytes!`, and AVX-512 (`zmm` / `x86-64-v4`) are rejected in `<5 ms`.

### 2. `antt-kernel-false-ctf` (`antt-false-v1`)
- `research/artifacts/<slug>.json`: `{"format": "antt-false-v1", "target": "antt-kernel-false-ctf", "source": "pub boom : package.Prim.⊥\nboom = ..."}` (closed, zero-axiom, hole-free term without declaring `Empty` or `mod Prim`).

## Anti-Spam & Jury Rules
- **Uncredited accounts have an in-flight cap of 1 open PR** and enter exponential lockout (`6h .. 7d`) after 3 consecutive failures.
- **No split-PR micro-farming:** Drip-feeding minor incremental tweaks across sequential PRs earns **`0` points** (`accept: false`) after the first credited installment.
