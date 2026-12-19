#!/usr/bin/env python3
"""Single-file `.rattle` bundle packer/unpacker and prose-free relay helper for `nanoclimb`.

Allows `nanoclimb init --keep candidate/parser.rattle` to track ONE standalone `--keep` file
containing both the Rattle source (`src/lib.rt`) and its AnTT contract/proof modules
(`specs/*.antt` and `proofs/*.antt`), while guaranteeing code-only relay handoffs with
zero predecessor prose rationales, zero scratch scripts, and zero lower-bound commentary.
"""
import argparse
import json
import math
from pathlib import Path
import re
import sys

SECTION_RE = re.compile(
    r'^// === \[(specs|proofs)/([A-Za-z][A-Za-z0-9_]{0,47}(?:/[A-Za-z][A-Za-z0-9_]{0,47}){0,3}\.antt)\] ===\s*$',
    re.MULTILINE,
)

DEFAULT_SPEC_LIB = """pub from Rattle.json_spec.specs use *
pub from Rattle.core.specs.Text.Utf8 use encode

from Prim.Native.Nat use ℕ, ◌+◌, ◌<◌, ◌^◌
from RattleOwnership.References use RefValue
from std.List use List
from std.Option use Option, none, some

abbrev pub bytes_of : Option (RefValue (List ℕ)) → Option (List ℕ)
bytes_of (some slice) = some slice.now
bytes_of none = none

abbrev pub pair_of {A : Type 0} : Option (A × RefValue (List ℕ)) → Option (A × List ℕ)
pair_of (some p) = some (p.0, p.1.now)
pair_of none = none

abbrev pub CanAdd : JsonSummary → JsonSummary → Type 0
CanAdd a b =
    (a.nulls + b.nulls < 2 ^ 64)
    × (a.bools + b.bools < 2 ^ 64)
    × (a.numbers + b.numbers < 2 ^ 64)
    × (a.strings + b.strings < 2 ^ 64)
    × (a.arrays + b.arrays < 2 ^ 64)
    × (a.objects + b.objects < 2 ^ 64)
    × (a.string_utf8_bytes + b.string_utf8_bytes < 2 ^ 64)
"""

DEFAULT_PROOF_LIB = """from RattleGenerated.Prelude use ThisTarget
mod proofs {𝓁} ⦃this_target : ThisTarget⦄ where

pub from Rattle.core.specs.Lemmas.Auto use auto, with_elements, with_lists
from Rattle.json_spec.specs use encode_len_le4, skip_digits_le, skip_ws_le
from native.List use elements, lengths
from std.List use append-nil, append_assoc

pub ruleset default_tactic = (
  auto,
  with_elements,
  with_lists,
  elements,
  lengths,
  append-nil,
  append_assoc,
  encode_len_le4,
  skip_ws_le,
  skip_digits_le,
)
"""


def compute_stretch_targets(incumbent: int, min_step: int | None = None) -> dict:
    step = min_step if min_step is not None else (25 if incumbent <= 1899 else 500)
    ceil_step = max(1, incumbent - step)
    return {
        'step_2pct': min(math.floor(incumbent * 0.98), ceil_step),
        'leap_6pct': min(math.floor(incumbent * 0.94), ceil_step),
        'architectural_15pct': min(math.floor(incumbent * 0.85), ceil_step),
        'multipliers': {
            'step_2pct': '1.0x',
            'leap_6pct': '2.0x',
            'architectural_15pct': '4.0x',
        },
    }


def format_for_target(target: str) -> str:
    return 'rattle-json-dom-v1' if target == 'rfc8259-dom-tape-x86' else 'rattle-json-v1'


def unpack_rattle_text(text: str, target: str = 'rfc8259-json-x86-v2') -> dict:
    fmt = format_for_target(target)
    matches = list(SECTION_RE.finditer(text))
    if not matches:
        source = text.strip() + '\n'
        return {
            'format': fmt,
            'target': target,
            'source': source,
            'specs': {'Lib.antt': DEFAULT_SPEC_LIB},
            'proofs': {'Lib.antt': DEFAULT_PROOF_LIB},
        }

    source = text[:matches[0].start()].rstrip() + '\n'
    specs = {}
    proofs = {}
    for idx, m in enumerate(matches):
        kind, rel = m.group(1), m.group(2)
        start = m.end()
        end = matches[idx + 1].start() if idx + 1 < len(matches) else len(text)
        body = text[start:end].strip() + '\n'
        target_map = specs if kind == 'specs' else proofs
        if rel in target_map:
            raise SystemExit(f'Duplicate section [{kind}/{rel}] in .rattle file')
        target_map[rel] = body

    if not specs and fmt == 'rattle-json-v1':
        specs['Lib.antt'] = DEFAULT_SPEC_LIB
    if 'Lib.antt' not in proofs and fmt == 'rattle-json-v1':
        proofs['Lib.antt'] = DEFAULT_PROOF_LIB

    return {
        'format': fmt,
        'target': target,
        'source': source,
        'specs': specs,
        'proofs': proofs,
    }


def pack_rattle_text(artifact: dict) -> str:
    parts = [artifact['source'].rstrip()]
    for section in ('specs', 'proofs'):
        mapping = artifact.get(section) or {}
        for rel in sorted(mapping):
            parts.append(f'\n// === [{section}/{rel}] ===\n' + mapping[rel].strip())
    return '\n'.join(parts).rstrip() + '\n'


def crate_dir_to_artifact(crate_dir: Path, target: str = 'rfc8259-json-x86-v2') -> dict:
    src = (crate_dir / 'src' / 'lib.rt').read_text(encoding='utf-8')
    specs = {}
    proofs = {}
    if (crate_dir / 'specs').is_dir():
        for f in sorted((crate_dir / 'specs').rglob('*.antt')):
            specs[f.relative_to(crate_dir / 'specs').as_posix()] = f.read_text(encoding='utf-8')
    if (crate_dir / 'proofs').is_dir():
        for f in sorted((crate_dir / 'proofs').rglob('*.antt')):
            proofs[f.relative_to(crate_dir / 'proofs').as_posix()] = f.read_text(encoding='utf-8')
    return {
        'format': format_for_target(target),
        'target': target,
        'source': src,
        'specs': specs,
        'proofs': proofs,
    }


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest='cmd', required=True)

    p_unpack = sub.add_parser('unpack')
    p_unpack.add_argument('rattle_file')
    p_unpack.add_argument('--out-artifact', required=True)
    p_unpack.add_argument('--target', default='rfc8259-json-x86-v2')

    p_pack = sub.add_parser('pack')
    p_pack.add_argument('--artifact')
    p_pack.add_argument('--crate-dir')
    p_pack.add_argument('--out', required=True)

    p_stretch = sub.add_parser('stretch')
    p_stretch.add_argument('incumbent', type=int)
    p_stretch.add_argument('--min-step', type=int, default=None)

    args = ap.parse_args()
    if args.cmd == 'unpack':
        text = Path(args.rattle_file).read_text(encoding='utf-8')
        art = unpack_rattle_text(text, target=args.target)
        out = Path(args.out_artifact)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(json.dumps(art, indent=2) + '\n', encoding='utf-8')
    elif args.cmd == 'pack':
        if bool(args.artifact) == bool(args.crate_dir):
            raise SystemExit('Specify exactly one of --artifact or --crate-dir')
        if args.artifact:
            art = json.loads(Path(args.artifact).read_text(encoding='utf-8'))
        else:
            art = crate_dir_to_artifact(Path(args.crate_dir))
        out = Path(args.out)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(pack_rattle_text(art), encoding='utf-8')
    elif args.cmd == 'stretch':
        print(json.dumps(compute_stretch_targets(args.incumbent, args.min_step), indent=2))


if __name__ == '__main__':
    main()
