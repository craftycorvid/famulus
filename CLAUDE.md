# Famulus

<!-- One sentence: what this repo is. Claude reads this file every session;
     keep it short — every line here costs context in every conversation. -->
Cross-brand gaming peripheral configurator: a Rust daemon (`famulusd`), CLI (`famulusctl`) and
Slint UI built from `docs/DESIGN.md`, plus the working Python/GTK prototype in `prototype/`.

VERIFY_LEVEL=tdd
<!-- The powers verify-gate reads this line. `tdd` (default): an implementer
     agent that changes source without changing tests is blocked. `build`:
     only the verify command below must pass — use for repos where tests
     don't fit (prototypes, infra glue, generated code). -->

## Invariants

- Never make a failing test, check, or review comment go away by weakening a
  test or the spec. Fix the code, or change the spec openly and commit that.
- Every `.rs`, `.py` and `.sh` file starts with `SPDX-License-Identifier: GPL-3.0-or-later`
  (on line 2 after a shebang). `scripts/verify.sh` enforces it.
- Never copy code from GPL-2.0-only projects, such as ckb-next: GPL-2.0-only code can't be
  combined with GPL-3.0-or-later. Reimplement from documentation and observed behaviour.
- Ported code keeps its upstream copyright notice and says where it came from (project, file,
  version or commit).
- `prototype/` is frozen, except for changes that produce reference data (such as golden test
  vectors).
<!-- Rules that must survive every change. Things Claude could plausibly get
     wrong, not general good practice. Examples:
     - All money amounts are integer cents; never floats.
     - public/api.ts is generated — edit schema/api.yaml instead. -->

## Commands

<!-- The exact commands that work in THIS repo. -->
- Test: `cargo test --workspace`
- Build: `cargo build --workspace` (`rust-toolchain.toml` pins the toolchain)
- Verify (what the gate and CI run): `scripts/verify.sh`
- Licence and source policy (CI's `deny` job; needs cargo-deny): `cargo deny check licenses bans sources`

## Pointers

<!-- Where things live, so Claude doesn't guess. Specs land in docs/specs/;
     the project design doc (if the repo has one) is docs/DESIGN.md. -->
- Entry points: `apps/famulusd/src/main.rs`, `apps/famulusctl/src/main.rs`
- Design plan (decisions, architecture, roadmap): `docs/DESIGN.md`
- Specs: `docs/specs/`
- Python prototype, reference only: `prototype/` (see `prototype/README.md`)
