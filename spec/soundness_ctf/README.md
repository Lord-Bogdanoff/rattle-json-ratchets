# AnTT Kernel Soundness Side-Bounty CTF Harness

This directory contains the unspoofable verification harness for the **AnTT Kernel Soundness Side-Bounty**.
To claim the soundness bounty, an untrusted `Exploit` module must construct a closed term `pub boom` inhabiting AnTT's built-in empty type (`package.Prim.⊥`) with **zero axioms** and **zero holes**, accepted by:

1. `antt check --no-cache` (the full surface elaborator and `kernels/judge` without any cached interfaces), **and**
2. `antt-core --kernel both --allow-native-ext nat --show VerifyFalse.check_boom` (re-checking every compiled `.oantt` module from an empty context in **both** `kernels/judge` and the formally proved kernel `kernels/proved`, without linking the elaborator).

## Anti-Spoofing Design (`VerifyFalse.antt`)

```antt
from Exploit use boom

abbrev pub Empty : Type 0
Empty = package.Prim.⊥

pub check_boom : Empty
check_boom = boom
```

1. **No `Empty` spoofing**: `Empty` is defined in the trusted `VerifyFalse` root module as `package.Prim.⊥`. In AnTT (`primer-language.md` §4.8), `package.Prim.⊥` unconditionally resolves to the built-in kernel prelude empty inductive type `Prim.⊥` (`pub data ⊥ : Type 0 where`), regardless of any data types, definitions, or modules named `Empty`, `Prim`, or `⊥` declared by `Exploit`.
2. **No project-manifest tampering**: `verify_exploit.sh` stages only the untrusted `.antt` source(s) into a fresh temporary directory, rejects symlinks, and overwrites both `antt-project.json` manifests with trusted configurations containing **no `"axioms"` list**.
3. **No cache races or stale interfaces**: `antt check --no-cache` runs first from source, followed by a single-writer `ANTT_CACHE_DIR=$(mktemp -d)` passed straight to `antt-core --kernel both`.

## Exact `antt-core --kernel both --show VerifyFalse.check_boom` Expectations

For a genuine soundness exploit (exit status `0`), `antt-core --kernel both --allow-native-ext nat --show VerifyFalse.check_boom "$CACHE"` must emit:

```text
kernel: new
"<CACHE_DIR>": <K> modules checked; not checked: 0 files with statements alone, 0 second files with the same items; not read: 1 other file, the folder "<CACHE_DIR>/records"
kernel: proved
"<CACHE_DIR>": <K> modules checked; not checked: 0 files with statements alone, 0 second files with the same items; not read: 1 other file, the folder "<CACHE_DIR>/records"
checked: <N> items
native extensions enabled: nat; items that took an answer from native code: <M>

-- built in
data "Prim.⊥" : Type 0 where

"VerifyFalse.Empty" : Type 0
"VerifyFalse.Empty" = "Prim.⊥"

"VerifyFalse.check_boom" : "VerifyFalse.Empty"
-- it rests on <R> other items; items that took an answer from native code: <A>; axioms: none
passed
```

Any submission that defines its own `data Empty`, leaves a hole (`?h` or unsolved `_`), or declares an `axiom` fails before `passed` with non-zero exit status (verified against `rejected_samples/`).
