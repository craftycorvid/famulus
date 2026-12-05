# M0 spec 3: macOS app bundle, signing and notarization

*Spec, 2026-12-05. The last of M0's three specs (see `docs/DESIGN.md`, section 11). It builds on
spec 1 (repository and CI) and spec 2 (the `famulus`, `famulusd` and `famulusctl` binaries).*

## Problem statement

M0's exit criteria include "a signed, notarized macOS test build", and design decision P8 needs a
reverse-DNS app ID before that build exists. Today there is:

- no app ID;
- no `Famulus.app`: the three macOS binaries are loose files, one architecture at a time;
- no way to sign them with the project's Developer ID, or to notarize them, either on the
  maintainer's Mac or in CI;
- no place for the signing credentials that keeps them away from pull-request code.

Without a signed, notarized build, Gatekeeper blocks Famulus on every Mac it is downloaded to, and
the permission questions spec 2 left open (Input Monitoring, a tray in a LaunchAgent) can't be
tried the way users will meet them.

## Approach

### App ID

- **`io.github.craftycorvid.Famulus`**, the convention for projects hosted on GitHub without a
  domain of their own (Flathub uses the same rule, so the Linux Flatpak can share it later).
- The app bundle uses it as `CFBundleIdentifier`. The two helper executables are signed with
  `io.github.craftycorvid.Famulus.famulusd` and `io.github.craftycorvid.Famulus.famulusctl`.
- Recorded in `docs/DESIGN.md` as decision P8.
- Changing a bundle ID later loses users' permission grants (TCC) and preferences, so a move to a
  domain of the project's own has to happen before the first public release. That's an open
  question, not a blocker.

### `Famulus.app`

```
Famulus.app/Contents/
  Info.plist
  MacOS/famulus       the UI (CFBundleExecutable): opening the app opens the window
  MacOS/famulusd      the daemon; its tray's "Open Famulus…" finds famulus next to it
  MacOS/famulusctl
```

- **Universal binaries.** Each binary is built for `aarch64-apple-darwin` and
  `x86_64-apple-darwin` with the release profile and `MACOSX_DEPLOYMENT_TARGET=11.0`, then merged
  with `lipo -create`.
- **`Info.plist`**, written by a small Rust tool, `tools/bundle` (`famulus-bundle`), which also
  lays out the bundle. Keys:
  - `CFBundleIdentifier`, `CFBundleName` and `CFBundleDisplayName` ("Famulus"),
    `CFBundleExecutable` ("famulus"), `CFBundlePackageType` ("APPL"),
    `CFBundleInfoDictionaryVersion` ("6.0");
  - `CFBundleShortVersionString`: the workspace version without its pre-release part
    (`0.1.0-dev` becomes `0.1.0`), because macOS wants up to three integers;
  - `CFBundleVersion`: a build number given on the command line (CI's run number, or the commit
    count locally);
  - `LSMinimumSystemVersion` ("11.0"), `LSApplicationCategoryType`
    ("public.app-category.utilities"), `NSHighResolutionCapable` (true);
  - `NSHumanReadableCopyright`: "Famulus contributors. GPL-3.0-or-later."
- Why a Rust tool and not a shell template: it can be unit-tested on every OS in `verify.sh`, and
  it escapes XML properly. It has no dependencies beyond std.
- No icon yet (no `CFBundleIconFile`); a placeholder icon is M2's job.
- **No entitlements file.** Famulus isn't sandboxed, and HID access outside the sandbox needs no
  entitlement. Input Monitoring is a TCC permission, not an entitlement.

### Signing

`scripts/macos/sign.sh <Famulus.app>`:

- Signs inside out, never with `--deep`: `famulusd` and `famulusctl` first, each with its own
  identifier, then the bundle (which signs `famulus` as the main executable).
- Every signature uses the hardened runtime (`--options runtime`) and a secure timestamp
  (`--timestamp`).
- **Identity:** `FAMULUS_SIGN_IDENTITY` names it. In CI the script finds the
  "Developer ID Application" identity in a temporary keychain, so the maintainer's name never
  appears in the repository.
- **Ad-hoc fallback:** with no identity, it signs ad-hoc (`--sign -`), still with the hardened
  runtime and without a timestamp. Pull requests, forks and other contributors get a bundle that
  runs on their own Mac.
- Afterwards it checks `codesign --verify --strict --verbose=2` on the bundle and on each helper.

### Disk image and notarization

- `scripts/macos/dmg.sh` makes `Famulus-<version>.dmg` with `hdiutil` (UDZO): the app, plus an
  `/Applications` symlink to drag it to. When signing for real, the DMG is signed too.
- `scripts/macos/notarize.sh <file>` submits with `xcrun notarytool submit --wait`, prints the
  log if Apple rejects the file, then staples the ticket with `xcrun stapler staple`.
  - Credentials come from an App Store Connect API key (`--key`, `--key-id`, `--issuer`) in CI,
    or from a keychain profile (`--keychain-profile`, made once with
    `xcrun notarytool store-credentials`) on the maintainer's Mac.
- **Order:** sign the app; zip it with `ditto` and notarize it; staple the app; build the DMG
  from the stapled app; sign the DMG; notarize it; staple it. That's two submissions, so both
  the DMG and the app, once it's copied out of the DMG, carry their own ticket and pass
  Gatekeeper offline.
- `scripts/macos/package.sh` runs the whole chain on a Mac (build, lipo, bundle, sign, DMG,
  notarize when credentials are set). The scripts work with macOS's bash 3.2.

### CI: `.github/workflows/macos-release.yml`

Two jobs, so signing credentials never meet code they didn't build:

- **`bundle`** (`macos-latest`). Runs on pull requests, on `workflow_dispatch`, and on pushes of
  `v*` tags.
  - Builds both architectures, merges them with `lipo` (and checks `lipo -archs`), and lays out
    `Famulus.app`.
  - Ad-hoc signs it, makes a DMG, and checks the signatures and `plutil -lint`.
  - Uploads two artifacts: the unsigned universal `Famulus.app` (zipped with `ditto`, for the
    signing job) and the ad-hoc DMG (for testers).
  - Runs with `contents: read` and no secrets.
- **`sign`**. Needs `bundle`, runs only for `workflow_dispatch` and `v*` tags (never for pull
  requests), and uses the GitHub environment **`macos-signing`**, which holds the secrets. The
  maintainer can add required reviewers to that environment.
  - It compiles nothing: it downloads the unsigned app from `bundle`, imports the certificate
    into a temporary keychain with a random password, signs, notarizes and staples the app and
    the DMG.
  - It checks the result with `scripts/macos/assess.sh` (Gatekeeper, through `spctl --assess`)
    and uploads the notarized DMG.
  - Its log never names the certificate holder: `sign.sh` doesn't print the `Authority=` lines
    and `assess.sh` drops `spctl`'s `origin=` line, because a public repository's CI logs are
    public.
  - The keychain and the key file are deleted at the end, even when a step fails.
- Actions are pinned by commit SHA, as in spec 1: `actions/upload-artifact` v7.0.2
  (`cf430e030ddbb5b0abf93d22962f4752f3646cd9`) and `actions/download-artifact` v8.0.2
  (`9000827ccba6bdab643e8b6fd33ac0654aef8333`) join the existing pins.

### Secrets (environment `macos-signing`)

| Secret | What it is |
|---|---|
| `MACOS_CERTIFICATE_P12_BASE64` | The "Developer ID Application" certificate with its private key, exported as `.p12`, base64-encoded |
| `MACOS_CERTIFICATE_PASSWORD` | The `.p12` export password |
| `APPLE_API_KEY_P8_BASE64` | An App Store Connect API key (`.p8`, role "Developer"), base64-encoded |
| `APPLE_API_KEY_ID` | That key's ID |
| `APPLE_API_ISSUER_ID` | The issuer ID shown above the keys list |

`docs/release/macos.md` explains how to create each of these, how to set up the environment, how
to start a signed build, and how to package locally.

## Alternatives considered

| Alternative | Why not |
|---|---|
| `com.<maintainer's domain>.famulus` | Ties the project's identity to one person's domain; `io.github.craftycorvid` is already public. |
| `cargo-bundle` or `cargo-packager` | Another tool and its dependencies for what is a short `Info.plist` and three copies. Neither handles our helper-signing order. |
| `codesign --deep` | Apple advises against it: it signs nested code with the outer code's options and identifier. |
| One notarization (the DMG only) | The app, once copied out of the DMG, has no stapled ticket and needs Apple's servers on first launch. |
| Apple ID and app-specific password for `notarytool` | An API key can be scoped and revoked without touching the maintainer's Apple ID. |
| Signing in the same job that builds | Pull-request code would run with the credentials present. |
| Adding the macOS targets to `rust-toolchain.toml` | Every Linux and Windows machine would download two macOS standard libraries. |

## Non-goals

This spec doesn't:

- make the daemon start at login (`SMAppService`), or have the UI start it (M2);
- add an app icon, a Homebrew cask or an updater (M2 and later);
- sign or package anything for Windows or Linux;
- change any spec-2 code, except what bundling needs (nothing, if "Open Famulus…" already finds
  `famulus` next to `famulusd`).

## Acceptance criteria

**App ID**

1. `io.github.craftycorvid.Famulus` is recorded as P8 in `docs/DESIGN.md` and used as the bundle
   ID; the helpers use `.famulusd` and `.famulusctl` suffixes.

**Bundle tool**

2. `tools/bundle` has unit tests, run by `verify.sh` on all three OSes, for:
   - `Info.plist` content (every key above, well-formed XML, escaping);
   - the version mapping (`0.1.0-dev` → `0.1.0`, `1.2.3` → `1.2.3`) and rejecting a build number
     that isn't a non-negative integer;
   - the bundle layout, built from three stand-in files in a temporary directory, with the
     executables keeping their executable bit.

**CI**

3. On a pull request, `macos-release.yml`'s `bundle` job:
   - builds both architectures and `lipo -archs` reports `x86_64 arm64` for all three binaries;
   - ad-hoc signs with the hardened runtime, and `codesign --verify --strict` passes;
   - passes `plutil -lint`;
   - uploads the DMG.
4. The `sign` job doesn't run for pull requests. It is gated by the `macos-signing` environment
   and is the only job that reads secrets.
5. With the secrets in place, a `workflow_dispatch` run on `main` produces a DMG for which
   `spctl --assess --type open --context context:primary-signature` reports "Notarized Developer
   ID", and so does `spctl --assess --type execute` for the stapled app inside (`--type install`
   is for installer packages, not disk images). **Pending until the maintainer adds the secrets**; the
   PR says so.

**Local**

6. `scripts/macos/package.sh` on an Apple-silicon Mac produces an ad-hoc-signed DMG without any
   credentials, and a notarized one with `FAMULUS_SIGN_IDENTITY` and `FAMULUS_NOTARY_PROFILE`
   set. Checked by the maintainer at the M0 review.
7. The app runs: opening it shows the window, and `Famulus.app/Contents/MacOS/famulusd` shows the
   menu-bar item, whose "Open Famulus…" opens the window. Checked by the maintainer.

**Docs and hygiene**

8. `docs/release/macos.md` covers the certificate, the API key, the five secrets, the environment,
   starting a signed build, and local packaging.
9. All new `.rs` and `.sh` files carry the SPDX header. The scripts use no bash 4 features.

## Open questions

- **App ID.** Keep `io.github.craftycorvid.Famulus`, or register a domain for the project before
  the first public release? It must be settled before then.
- **Notarization on every `main` push?** For now signing runs only on demand and for tags, to
  keep secrets and Apple's notary service out of routine CI.
- **Minimum macOS.** 11.0 follows Rust's `aarch64-apple-darwin` floor. Nothing yet needs newer,
  but `SMAppService` (M2) needs macOS 13.
