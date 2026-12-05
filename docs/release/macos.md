# macOS builds: signing and notarization

Famulus ships on macOS as `Famulus.app` (bundle ID `io.github.craftycorvid.Famulus`) inside a
disk image. The app holds three universal (Apple silicon and Intel) executables in
`Contents/MacOS`:

- `famulus`, the window and the app's main executable;
- `famulusd`, the daemon with the menu-bar item;
- `famulusctl`, the command-line client.

The scripts are in `scripts/macos/`; the design is in
[`docs/specs/2026-12-05-m0-macos-release.md`](../specs/2026-12-05-m0-macos-release.md).

## On your Mac

You need Xcode's command-line tools and rustup. From the repository:

```sh
scripts/macos/package.sh
```

Without credentials this makes `dist/Famulus.app` and `dist/Famulus-<version>.dmg`, signed
ad-hoc. That build runs on your Mac but not on anyone else's.

**To sign and notarize locally**, once:

1. Install your "Developer ID Application" certificate into your login keychain (Xcode ▸
   Settings ▸ Accounts ▸ Manage Certificates, or developer.apple.com ▸ Certificates).
2. Store notary credentials in the keychain under a profile name, for example `famulus`. Either
   use an App Store Connect API key (see below):

   ```sh
   xcrun notarytool store-credentials famulus --key AuthKey_XXXXXXXXXX.p8 --key-id XXXXXXXXXX --issuer <issuer UUID>
   ```

   or use your Apple ID with an app-specific password:

   ```sh
   xcrun notarytool store-credentials famulus --apple-id <you> --team-id <TEAMID>
   ```

Then:

```sh
FAMULUS_SIGN_IDENTITY="Developer ID Application" FAMULUS_NOTARY_PROFILE=famulus scripts/macos/package.sh
```

(`codesign` accepts the start of the identity's name if only one matches. `security find-identity
-v -p codesigning` lists them.) The script notarizes and staples the app, builds the disk image
from it, then notarizes and staples the image. At the end `scripts/macos/assess.sh` asks
Gatekeeper about both, and both must be accepted as "Notarized Developer ID". It leaves out
`spctl`'s `origin=` line, as `sign.sh` leaves out the `Authority=` lines, because they name the
certificate holder and CI logs of a public repository are public.

## In CI

`.github/workflows/macos-release.yml` has two jobs:

- **`bundle`** runs on every pull request. It builds the universal app, signs it ad-hoc, and
  uploads `famulus-adhoc-dmg`. It uses no secrets.
- **`sign`** runs only when started by hand (Actions ▸ macOS release ▸ Run workflow) or for a
  pushed `v*` tag. It takes the app `bundle` built, signs it with the Developer ID, notarizes and
  staples the app and the disk image, and uploads `famulus-notarized-dmg`.

### One-time setup

1. **Certificate.** On your Mac, in Keychain Access, find "Developer ID Application: …", expand it
   so the private key shows, select both, and export them as `famulus-signing.p12` with a strong
   password. Then:

   ```sh
   base64 -i famulus-signing.p12 | pbcopy
   ```

   Delete the `.p12` file once the secret is saved.
2. **Notary API key.** In App Store Connect ▸ Users and Access ▸ Integrations ▸ App Store Connect
   API, create a team key with the "Developer" role. Download `AuthKey_<KEY ID>.p8` (you can only
   do this once), and note the key ID and the issuer ID shown above the list. Then:

   ```sh
   base64 -i AuthKey_XXXXXXXXXX.p8 | pbcopy
   ```

3. **Environment.** In the repository's Settings ▸ Environments, create **`macos-signing`**:
   - under "Deployment branches and tags", allow only `main` and tags matching `v*`;
   - optionally add yourself as a required reviewer, so every signing run waits for your approval.
4. **Secrets** in that environment, not repository-wide:

   | Secret | Value |
   |---|---|
   | `MACOS_CERTIFICATE_P12_BASE64` | the base64 of the `.p12` from step 1 |
   | `MACOS_CERTIFICATE_PASSWORD` | its export password |
   | `APPLE_API_KEY_P8_BASE64` | the base64 of the `.p8` from step 2 |
   | `APPLE_API_KEY_ID` | the key ID |
   | `APPLE_API_ISSUER_ID` | the issuer ID |

### What the signing job does

1. It imports the certificate into a temporary keychain with a random password, and signs with
   the identity's SHA-1 hash, so your name doesn't appear in the workflow's code.
2. It signs inside out with the hardened runtime and a secure timestamp: `famulusd` and
   `famulusctl`, each with its own identifier (`io.github.craftycorvid.Famulus.famulusd` and
   `….famulusctl`), then the bundle. It never uses `--deep`.
3. It notarizes the zipped app and staples it, builds the disk image from the stapled app, signs
   the image, and notarizes and staples that too. Each stapled ticket lets Gatekeeper accept the
   file without contacting Apple.
4. It deletes the keychain and the key file, even if a step failed.

If Apple rejects a submission, the job prints Apple's log, which names the offending file and
the reason.

## Notes

- **No entitlements.** Famulus isn't sandboxed, and HID access needs no entitlement outside the
  sandbox. Input Monitoring is a permission the user grants (TCC), not an entitlement.
- **Minimum macOS** is 11.0 (`LSMinimumSystemVersion`, `MACOSX_DEPLOYMENT_TARGET`).
- **Changing the bundle ID** later would lose users' permission grants and preferences. Settle it
  before the first public release.
