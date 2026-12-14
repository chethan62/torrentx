# Anneal (google/anneal) on TorrentX

Formal MIR verifier. Alpha; `0.2.0-alpha.18` as of 2026-12.

## Install

```sh
cargo install cargo-anneal --version 0.2.0-alpha.18 --locked   # `*` does NOT match a pre-release
cargo anneal setup --clear-old < /dev/null                    # 842 MiB archive -> 3.6 GiB toolchain
```

Toolchain lands in `~/.cache/anneal/toolchain/<sha>/`. `--clear-old` (or stdin from
`/dev/null`) is required in non-interactive shells or the cleanup prompt blocks.

## What it can take

- **Profile v1** — call-free, pointer-free scalars. The only TorrentX functions in
  this class are trivial (`is_unproductive`, `should_start_hidden`, `next_visible`).
- **Profile v2** — anything with a call, a struct/tuple return, or a reference.
  `page_count` (one `coreCall numDivCeil`) and `page_bounds` (tuple return,
  `saturating_mul`/`min`) both capture as v2. Check with
  `capture/capture.json` -> `program.mir_profile_version`.
- `--manifest-path` is **refused** on a box whose `~/.cargo/config.toml` has a
  `[build]` table. Use `--request <file>` (standalone) instead.

## Capture is cheap and useful on its own

`cargo anneal verify --request ./request.json --artifacts ./artN` writes
`artN/capture/Captured.lean` — the MIR as Lean data. Reading it against the
function's doc comment is how the `page_bounds` overflow was found: capture runs
`overflow_checks: false`, i.e. release semantics, which is exactly the case where
`s + page_size` wraps to `e < s` and the caller's `&v[s..e]` panics.

## Proof skeleton (Profile v2, selected_unit)

`cargo anneal init --profile v2` in a Cargo package gives the starter. The
`UnitTheoremV2` decomposition that actually checks:

```lean
-- `wellFormedV2_of_runsV2` lives in V2StepShield, which `Anneal.MirWp` does
-- not re-export; without this import the proof fails with "Unknown identifier".
import Anneal.MirWp.V2StepShield

refine ⟨rfl, rfl, rfl, rfl, rfl, rfl, ?_, True.intro⟩   -- scope + 5 ProgramVerifiedV2 conjuncts + property
intro defId body found
cases defId with
| zero =>                                                -- DefId ctors are positional: zero, succ
    have same : Captured.program.bodies[0] = body := Option.some.inj found
    subst body
    refine ⟨found, rfl, ?_⟩                              -- found, BodyStaticAdmittedV2 by rfl, WellFormedV2
    intro q valid _
    refine wellFormedV2_of_runsV2 (s₀ := ?s₀) (post := fun _ => True) ?hInit ?hRuns
| succ id => cases found
```

`BodyVerifiedWithCallSafetyV2` reduces to `BodyVerifiedV2` by `rfl` when the
program has no call to an `unsafe fn` (the `CallSiteSafetyV2` conjunct is vacuous).

## Where it stalls

**`hInit` is solved — do not grind the guards.** `initStateV2_ok_of_admitted`
(`Anneal.MirWp.V2Memory.InitPlaces`) takes exactly the three facts already in
scope and returns the whole entry state:

```lean
dsimp only [entryProgForBody] at ⊢          -- or `p` stays wrapped
let s₀ : State :=
  ⟨[⟨0, 0, 0,
      initLocalsLoop Captured.program.bodies[0] q.args 0 Captured.program.bodies[0].locals,
      none, none, none⟩],
    q.callerMem,
    entryMemoryForArgsV2 q.callerMem
      ((Captured.program.bodies[0].locals.drop 1).take
        Captured.program.bodies[0].argumentCount) q.args⟩
refine wellFormedV2_of_runsV2 (s₀ := s₀) (post := fun _ => True) ?_ ?_
· exact initStateV2_ok_of_admitted found rfl valid   -- hEntry, hAdm (rfl!), hValid
```

`hAdm` is `rfl` because `BodyStaticAdmittedV2` is definitional for a captured
body. The 12-guard `decide` grind below is unnecessary — it was the wrong path.
The `s₀` term must be written out: `initStateV2_ok_of_admitted`'s conclusion is
the only thing that pins it, and leaving it as `?_` fails with *"don't know how
to synthesize implicit argument `s₀`"*.

**`hRuns` is the only remaining goal.** `RunsV2 p post s := ∃ fuel,
 execOutcomeStateV2 p post (fun _ => False) fuel s`, and `evalStepV2` steps **one
statement** (or one terminator once `stmtIdx` is past the end). `page_count`
captures as 8 blocks / 25 statements, so the proof is ~33 `runsV2_step`
applications. There is no automation for a straight-line DAG: `AutoCuts` only
places cutpoints for loops, and `MirSymExec` works at the WP level, never
producing `RunsV2`. Fuel unfolding does not work either — `simp only
[execOutcomeStateV2]` leaves a 40-deep `Nat.rec`.

The step lemmas do exist, in `Anneal.MirWp.ProofErgonomics` (import it; it is
not re-exported by `Anneal.MirWp`):

- `runsV2_switchInt_bool` — `[(0, tFalse)] / otherwise := tTrue`
- `runsV2_switchInt_bool_true_first` — the flipped form
- `runsV2_switchInt_scalar_case`, `runsV2_switchInt_nat_zero`, `runsV2_switchInt_discr2`
- `evalStepV2_storageLive_{uninit,immediate_none}`, `evalStepV2_storageDead_callers`,
  `evalStepV2_goto_callers`, `evalStepV2_nop_callers`

Each takes the state in `stateV2 (frameV2 defId b i l) cm m` form plus
`getElem?`/`setElem?`/`deallocateLocal` facts, and returns the next state — so
the locals list `l` must be tracked step by step.

**What actually discharges the side conditions** (measured on the first three
steps of `page_count`'s block 0):

```lean
refine runsV2_step (evalStepV2_storageLive_uninit (p := Captured.program)
  (defId := 0) (b := 0) (i := 0) (lid := 3) rfl rfl rfl rfl rfl rfl rfl) ?_
```

`storageLive`/`storageDead` need nothing but `rfl` — the body is concrete, so
`getElem?`/`setElem?`/`deallocateLocal` all compute. Three of those chain
cleanly.

**`assign` is the exception.** `evalStepV2_assign_local` needs `hRv`
(`evalRvalueV2`) and `hW` (`writePlaceDestV2`) as *explicit witnesses*: the
copied value comes from `q.args`, so it is symbolic and neither hypothesis is
`rfl`-able. `rfl` there fails with *"Application type mismatch … expected
`writePlaceDestV2 … = Except.ok (?, ?)`"*, and `decide` fails with *"Expected
type must not contain metavariables"*. Both `v`/`l1`/`m1` and `l2`/`m2` have to
be written out by hand.

**The structural blocker.** The natural fix is to make `q.args` concrete:
`checkArgsMatchV2_pair_inv valid.2.1` does yield `q.args = [v0, v1]`. But
`ValidEntryArgsV2 body q` and `WellFormedV2 p q` mention **`q` as a whole**, so
`rw [hArgs]` fails with *"Did not find an occurrence of the pattern `q.args`"*.
Reaching the field means rebuilding `q` record-wise (or case-splitting the
`Query` structure) before any step lemma applies — this, not step count, is what
makes hand-written `hRuns` expensive.

Under `prelude`, `obtain` is unavailable and `cases h := f x with` does not
bind — write `have h := f x` then `cases h with | intro …`, and keep every
subsequent tactic inside that `cases` branch (a `let` after the branch closes
lands in the wrong goal).

### Superseded: the guard grind

Kept only as a record of what does **not** need doing. `simp only
[initStateV2, ValidEntryArgsV2] at valid ⊢` + `dsimp only [entryProgForBody] at ⊢`,
then nine `have gN : (…) = false := by decide`, discharged with `simp only
[gN, Bool.false_eq_true, ite_false]` (`rw` fails on the dependent `if`). `g2` is
`by simp [valid.1]`, `g11` is `by simp [valid.2.1]`. The `match` on `getElem?`
splits with tags `h_1`/`h_2`. `tyListHasDynV2` on `[usize, usize]` is **false**,
so `!tyListHasDynV2 …` is `= true` — get the polarity right or `decide` reports
*"proved that the proposition is false"*. All of this is bypassed by
`initStateV2_ok_of_admitted`.

## Environment notes

- `prelude` alone has no `obtain`/`simp`; import `Init.Data.{BitVec,Nat,List}.Lemmas`
  like the bundled v2 example does.
- `--fast-check` skips kernel replay for fast iteration; it always exits 3 and
  never emits a receipt. Re-run without it before claiming verification.
- `--artifacts` and `--fast-check` are **mutually exclusive**; artifacts need the
  full run.
- The probe crate is disposable (it lives in scratch and is pruned). Rebuild it
  with `cargo anneal init --profile v2` plus this `request.json`
  (`proof.source_root` is `proof`, paths relative to it):

```json
{"schema_version": 1,
 "compilation": {"source_root": ".", "crate_root": "src/lib.rs",
                 "crate_name": "txprobe", "source_files": ["src/lib.rs"]},
 "scope": {"kind": "selected_unit", "roots": ["page_count"]},
 "proof": {"source_root": "proof", "sources": [
   {"module": "Spec", "path": "Spec.lean", "role": "specification"},
   {"module": "Proof", "path": "Proof.lean", "role": "proof"}]}}
```
