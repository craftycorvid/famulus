# M0 spec 1: repository, Rust workspace and CI

*Spec, 2026-12-05. Implements the foundations part of milestone M0 in the design plan (`PLAN.md`,
which this spec moves to `docs/DESIGN.md`). M0 is delivered as three specs:*

1. *This one: the repository, the Rust workspace, and CI on three OSes.*
2. *Runtime spike: daemon, hotplug, tray, IPC v0, a Slint window, and memory budgets from real
   measurements.*
3. *macOS release pipeline: app ID, app bundle, Developer ID signing and notarization.*

*Specs 2 and 3 depend on this one; they don't depend on each other.*

## Problem statement

Famulus has a working Python prototype, a GPL-3.0-or-later `LICENSE` and a design plan. It has
none of the things the Rust rewrite needs before any code is written:

- no version control
- no Rust workspace
- no automated checks
- no CI on the three target OSes
- no guard against dependencies whose licences are incompatible with GPL-3.0-or-later

On the development machine, rustup has no default toolchain, so `cargo` fails in this folder.

Every later piece needs three things:

- a place to land;
- one set of checks that gives the same answer locally, in implementer worktrees and on Linux,
  macOS and Windows CI;
- a layout that keeps the frozen Python prototype apart from the new code.

## Approach

### Repository and history

- **Initialise git.**
  - `git init -b main`.
  - The first commit is the tree as it was before this spec, unchanged and without this spec
    file, plus a `.gitignore` (`__pycache__/`, `target/`).
  - The second commit is this spec (`spec: m0-repo-workspace-ci`).
  - The moves below come after it, so they show as renames in history.
- **Prototype moves to `prototype/`:**
  - `famulus/`, `tests/` and `pyproject.toml` move there.
  - The current `README.md`, which describes only the prototype, becomes `prototype/README.md`,
    with its commands changed to run from `prototype/`.
  - The moved `pyproject.toml` keeps `license = "GPL-3.0-or-later"` but drops
    `license-files`: PEP 639 forbids `..` paths, and the root `LICENSE` covers the whole repository.
- **Design plan:**
  - `PLAN.md` moves to `docs/DESIGN.md`, where the powers workflow finds it.
  - Its reference to the prototype README is updated.
  - Its M0 section notes the three-spec split above.
  - Specs live in `docs/specs/`.
- **New root `README.md`** (about 30 lines):
  - what Famulus is;
  - its status: the Rust rewrite is starting, and the prototype works;
  - a table of what lives where;
  - build and verify commands;
  - a CI status badge;
  - the GPL-3.0-or-later notice, moved from the current README. `prototype/README.md`
    points to it instead of repeating it.
- **Line endings:** `.gitattributes` contains `* text=auto eol=lf`. This keeps shell scripts
  runnable by Git Bash on Windows CI.
- **SPDX headers:**
  - Every `.rs`, `.py` and `.sh` file starts with `SPDX-License-Identifier: GPL-3.0-or-later`,
    in that language's comment syntax. If the file starts with a shebang, the header goes on the
    second line.
  - The prototype files get the header too.
  - Ported files, when they exist, also keep their upstream copyright notice and say where they
    came from (design plan D1).

### Rust workspace

- **Root `Cargo.toml`:**
  - A workspace with `resolver = "3"` and `members = ["apps/*"]`. `crates/*` is added when the
    first library crate exists.
  - `[workspace.package]`:
    - version `0.1.0-dev`
    - edition `2024`
    - `rust-version = "1.100"`
    - license `GPL-3.0-or-later`
    - `publish = false`
    - the repository URL
  - `[workspace.lints]`:
    - rust `unsafe_op_in_unsafe_fn = "deny"`
    - clippy `undocumented_unsafe_blocks = "deny"`
  - Every member inherits the package fields and has `[lints] workspace = true`.
  - `Cargo.lock` is committed.
- **`rust-toolchain.toml`:**
  - Pins channel `1.100.1`, with components `rustfmt` and `clippy` (profile `minimal`).
  - Moving to a newer toolchain is a deliberate commit.
- **Stub binaries:** `apps/famulusd` and `apps/famulusctl`, with no dependencies.
  - With exactly one argument, `--version` or `-V`, each prints `<name> <version>` (for example
    `famulusd 0.1.0-dev`) to stdout and exits 0.
  - Any other invocation, including no arguments, prints a one-line usage message to stderr and
    exits 2.
  - Each crate has an integration test, `tests/cli.rs`, that runs the built binary and checks
    both behaviours.
  - Spec 2 replaces these stubs.
- **`deny.toml` (cargo-deny):**
  - **Allowed licences:** MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause,
    BSD-3-Clause, ISC, Zlib, 0BSD, Unicode-3.0, CC0-1.0, BSL-1.0, MPL-2.0, LGPL-2.1-or-later,
    LGPL-3.0-only, LGPL-3.0-or-later, GPL-3.0-only and GPL-3.0-or-later.
  - Anything not on the list fails, including GPL-2.0-only, the pre-3.0 OpenSSL licence and
    unknown licences.
  - An allowed licence that no dependency uses is not an error.
  - **Sources:** crates.io only.
  - **Duplicate crate versions:** warning.

### Checks

- **`scripts/verify.sh`** is generated by `/powers:setup` and filled in to run, in order:
  1. **SPDX check.** Covers all `.rs`, `.py` and `.sh` files that are tracked, or untracked but
     not ignored (from `git ls-files --cached --others --exclude-standard`). It fails if the
     header isn't on the first line, or on the second line after a shebang, and lists the
     offending files.
  2. `cargo fmt --all --check`.
  3. `cargo clippy --workspace --all-targets --locked -- -D warnings`.
  4. `cargo test --workspace --locked`.

  Beyond `bash`, `git`, the pinned toolchain and the crates in `Cargo.lock`, it needs no
  network access and no other tools. It works in a fresh checkout and in a git worktree.
- **`CLAUDE.md`** is generated by `/powers:setup`:
  - `VERIFY_LEVEL=tdd`.
  - Build, test and verify commands.
  - Pointers to `docs/DESIGN.md`, `docs/specs/`, the two app entry points, and `prototype/`
    (reference only).
  - These invariants:
    - Every `.rs`, `.py` and `.sh` file starts with the SPDX header.
    - Never copy code from GPL-2.0-only projects, such as ckb-next.
    - Ported code keeps its upstream copyright notice and says where it came from.
    - `prototype/` is frozen, except for changes that produce reference data (such as golden
      test vectors).
- **`.claude/settings.json`:** `"worktree": { "baseRef": "head" }`.

### GitHub and CI

- **Repository:**
  - A public `famulus` repository on the user's GitHub account, created with
    `gh repo create --public --source . --remote origin`, then pushed over SSH.
  - Description: "Configure gaming peripherals across brands: DPI, polling rate, sidetone,
    battery and per-game profiles."
  - Default branch: `main`.
  - Commits use the user's global git identity, as the user chose.
- **Pushing:** the `origin` remote uses SSH (`git@github.com:…`), which already authenticates on
  the development machine. Pushing over HTTPS with gh's token would first need
  `gh auth refresh -s workflow`: the token lacks the `workflow` scope, so GitHub would reject the
  push that adds `.github/workflows/`.
- **`.github/workflows/ci.yml`:**
  - **Triggers:** pushes to `main`, pull requests, and `workflow_dispatch`.
  - **`permissions: contents: read`.**
  - **Concurrency:** the group is the workflow and ref, with `cancel-in-progress: true`.
  - **Job `verify`:**
    - Matrix: `ubuntu-latest`, `macos-latest` and `windows-latest`, with `fail-fast: false`.
    - 20-minute timeout.
    - Steps:
      1. checkout
      2. install the toolchain named in `rust-toolchain.toml`
      3. Rust build cache
      4. `bash scripts/verify.sh`
  - **Job `deny`** (Ubuntu): `cargo deny check licenses bans sources`, which blocks. A separate
    step runs `cargo deny check advisories` with `continue-on-error: true`.
  - **Action pinning:** every action is pinned to a full 40-character commit SHA, with its
    version tag in a trailing comment.
- **`.github/dependabot.yml`:** updates `github-actions` monthly.

### Rejected alternatives

| Alternative | Why it lost |
|---|---|
| One spec for all of M0 | Too many independent pieces to review and implement as one unit. The split lets specs 2 and 3 run in parallel. |
| All ten crates from the design plan as empty stubs | Names would be fixed before any code exists, and empty crates linger. Spec 2 adds crates when it has code for them. |
| Stubs that already link hidapi and Slint | Overlaps spec 2 and pulls system-library setup into a spec that has no use for it. |
| Keep `PLAN.md` at the root | The powers workflow reads `docs/DESIGN.md` automatically; at the root, every spec and agent would need to be pointed at it. |
| CI calls cargo steps directly instead of `verify.sh` | Local, worktree and CI checks would drift apart. |
| cargo-deny inside `verify.sh` | Needs an extra tool and network access (advisory database), so the check would differ between machines. |
| Track the `stable` channel | New clippy lints would turn CI red without any change in the repository. |
| Advisories block CI | A newly published advisory would fail unrelated changes. It is reported instead. |
| Pin actions by version tag | Tags can be moved. SHAs matter once spec 3 puts signing credentials into CI secrets. |
| Private repository, or local git only | Private repositories pay for macOS CI minutes at a premium. Local-only defeats the "CI on three OSes" exit criterion. |
| GitHub noreply address for commits | The user chose to use their global git identity. |

## Scope boundaries

This spec does not:

- create any library crates, add dependencies, or write daemon, IPC, hotplug, tray or UI code
  (spec 2);
- tune the release profile (LTO, `panic`, `strip`, `opt-level`), because those choices follow
  spec 2's memory measurements;
- build an app bundle, sign or notarize anything, or choose the app ID (spec 3);
- produce release artifacts or packages;
- set up branch protection or required status checks;
- run the prototype's Python tests in CI (they need Solaar and GTK typelibs);
- change the prototype's behaviour. Only file locations, SPDX headers, README paths and the
  `license-files` key change;
- run builds on the Mac or the win11 VM (spec 2);
- enable Dependabot for Cargo dependencies;
- change the user's global git or rustup configuration.

## Acceptance criteria

**History and layout**

1. `git log --oneline` on `main` starts with the initial commit of the pre-spec tree, followed by
   `spec: m0-repo-workspace-ci`. `git log --follow prototype/famulus/model.py` reaches the
   initial commit's `famulus/model.py`.
2. The repository root contains no `famulus/`, `tests/`, `pyproject.toml` or `PLAN.md`.
   `prototype/` contains `famulus/`, `tests/`, `pyproject.toml` and `README.md`.
   `docs/DESIGN.md` and `docs/specs/` exist.
3. Every relative link in `README.md`, `prototype/README.md` and `docs/DESIGN.md` points to an
   existing file.
4. `LICENSE` is unchanged. Its SHA-256 is
   `3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986`.
5. `.gitattributes` contains `* text=auto eol=lf`, and `git ls-files --eol` shows no
   `i/crlf` entries.

**Prototype**

6. From `prototype/`, `python3 -m unittest tests.test_wire tests.test_logitech_recovery` passes
   (7 tests).
7. From `prototype/`, `python3 -m famulus --demo` opens the window with the demo devices
   (checked by hand).
8. setuptools reads `prototype/pyproject.toml` with license `GPL-3.0-or-later` and no
   `license-files` key.

**Licence headers**

9. Every tracked `.rs`, `.py` and `.sh` file has `SPDX-License-Identifier: GPL-3.0-or-later` on
   line 1, or on line 2 after a shebang.
10. Removing the header from any one such file makes `scripts/verify.sh` exit non-zero and name
    that file. The same holds for a new untracked, non-ignored `.rs` file without the header.

**Workspace**

11. `cargo metadata --no-deps` lists exactly `famulusd` and `famulusctl`. Both have:
    - version `0.1.0-dev`
    - edition `2024`
    - rust-version `1.100`
    - license `GPL-3.0-or-later`
    - `publish = []`

    `Cargo.lock` is tracked.
12. With no rustup default toolchain set, `cargo --version` run in the repository reports
    1.100.1.
13. Both stubs behave as specified:
    - `famulusd --version` and `famulusd -V` print `famulusd 0.1.0-dev` and exit 0.
    - `famulusd` with no arguments, or with any other arguments, prints usage to stderr and
      exits 2.
    - `famulusctl` behaves the same way.

    The integration tests in `apps/*/tests/cli.rs` assert all of this.

**Checks**

14. `scripts/verify.sh` exits 0 on a clean checkout. It runs the SPDX check, fmt, clippy with
    `-D warnings --locked`, and tests with `--locked`, in that order. It also passes when run in
    a `git worktree` of the repository.
15. `cargo deny check licenses bans sources` passes. `deny.toml`'s licence allow-list is exactly
    the list in this spec.
16. `CLAUDE.md` contains:
    - `VERIFY_LEVEL=tdd`
    - the commands
    - the pointers
    - the four invariants listed in this spec

    `.claude/settings.json` sets `worktree.baseRef` to `"head"`.

**GitHub and CI**

17. The GitHub repository is public, has the stated description, and its default branch is `main`.
18. `ci.yml` matches the CI section of this spec:
    - its triggers
    - `permissions: contents: read`
    - its concurrency settings
    - the three-OS matrix with `fail-fast: false` and a 20-minute timeout
    - `bash scripts/verify.sh`
    - the blocking `deny` step and the non-blocking advisories step

    Every `uses:` line references a 40-character SHA with a version comment.
    `.github/dependabot.yml` configures monthly `github-actions` updates.
19. The CI run for the final pushed commit on `main` shows `verify` green on Linux, macOS and
    Windows, and `deny` green. The README badge links to that workflow.

**Privacy**

20. Tracked files contain none of the following: home-directory paths, device serial numbers, the
    local username, or email addresses. The repository's own GitHub URL, in the README badge and
    `Cargo.toml`, is the only exception.

## Open questions

- **Repository name.** If `famulus` is already taken on the user's GitHub account, ask the user
  before choosing another name.
- **Advisories.** Should `cargo deny check advisories` block release builds once releases exist
  (M2)? It does not block CI in this spec.
- **Branch protection.** When should required checks and branch protection on `main` be turned
  on? At the 0.1 preview, or when outside contributors arrive?
- **Prototype CI.** If M1's golden-vector tooling runs the prototype or rivalcfg in CI, a Python
  job with Solaar and the GTK typelibs will be needed. That is decided in M1, not here.
