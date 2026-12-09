# Octagon Sync release checklist

No workflow publishes a stable release automatically. Preview CI runs on branches
and PRs. Stable distribution must come from a reviewed main commit, via a
semver tag whose version matches the package and committed lockfile.

The public repository can serve anonymous direct links **only once the release
is published**. Drafts and Actions artifacts are not public stable downloads.
Never make a private repository public to distribute a binary.

## Before creating a stable tag

- Confirm both Windows x64 and Linux x64 branch CI jobs pass (locked Rust tests,
  GUI build, CLI discovery/consent smoke test, archive round-trip; Windows
  per-user installation, shortcut, executable SHA-256 and uninstall).
- Run the app on an actual Windows and Linux desktop: Steam default discovery,
  secondary library, manual fallback, ambiguous selection, token connect /
  vault opt-in / forget, Start / Stop, tray and window close. On Linux include
  a typical non-CI distribution and check the folder-picker portal.
- On an authorized test match with the production protocol, confirm one real
  Normal scenario starts with an old baseline, a later actual run syncs without
  manual upload, and the server receives only eligible Normal evidence. Verify
  that Ranked is never read or counted from Normal data, a revoked token stops
  upload, and no upload happens after Stop apart from a request already in flight.
  Use an explicitly authorized test account/match, not an unrelated player's
  match. The distributed executable has a fixed production endpoint; isolated
  database/worker tests do not imply it connected to a staging origin.
- Review dependencies and privacy/security changes. The current build does not
  add Authenticode or claim an independent audit. Clearly disclose this status
  and platform requirements in the release notes before publishing.

## Build and publish intentionally

1. Merge the reviewed change, create an exact stable tag for that commit, and
   invoke **Build stable Octagon Sync release draft** with that tag. Keeping
   `create_draft` off validates/builds without changing the release list. Turn
   it on only when authorized to create a draft. It still never publishes.
2. Download all draft assets, verify `SHA256SUMS`, and smoke-test the actual
   extracted binaries on their target operating systems. Set the appropriate
   release notes, including supported OS, commit, limits and whether the
   binaries are signed. Only then publish with explicit owner authorization.
3. Verify the published asset URLs work from a logged-out client before using
   them on the website:
   - `https://github.com/143kmh/143-octagon-sync/releases/latest/download/octagon-sync-windows-x64-setup.exe`
   - `https://github.com/143kmh/143-octagon-sync/releases/latest/download/octagon-sync-windows-x64.zip`
   - `https://github.com/143kmh/143-octagon-sync/releases/latest/download/octagon-sync-linux-x64.tar.gz`
   - `https://github.com/143kmh/143-octagon-sync/releases/latest/download/SHA256SUMS`

Do not replace assets or move an already-published tag to repair a bad build.
Publish a new patch version instead and update the release notes.
