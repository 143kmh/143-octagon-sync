# 143 Octagon Sync

A Windows and Linux client for sending **Normal** and **Ranked** Aimbeast history for your own
143 Octagon match. You can use the website without installing this app if the
Aimbeast API already confirms your result.

## Install on Windows

For Windows 10/11 x64, download `octagon-sync-windows-x64-setup.exe` and
`SHA256SUMS` from the same [published GitHub release](https://github.com/143kmh/143-octagon-sync/releases).
In the download folder, run:

```powershell
Get-FileHash -Algorithm SHA256 .\octagon-sync-windows-x64-setup.exe
```

Compare the whole hash to the installer line in `SHA256SUMS` before
opening Setup. These builds are not Authenticode-signed, so Windows may flag
the publisher as unknown. Do not disable or bypass Windows security controls.
If software policy blocks the installer, use an approved distribution path or
build from source. The same release also offers a portable Windows ZIP.

Setup installs for your current account, without administrator rights, into
`%LOCALAPPDATA%\Programs\143 Octagon Sync`. Open **143 Octagon Sync** from
Start. Setup adds no auto-start or background service.
Uninstall via **Settings → Apps**. Before uninstalling, use **Disconnect /
Forget** if you saved your token in Credential Manager, or revoke it in
**My Fight**. Uninstall does not delete Steam or Aimbeast files.

## Play and sync

1. In 143 Octagon, open **My Fight → Local results → 143 Octagon Sync** and
   generate a personal token. In the app, paste it and choose **Connect**.
   Remembering it in the OS credential vault is optional.
2. The app looks for Aimbeast in standard Steam locations and registered Steam
   libraries. If nothing is found, choose **Choose Steam or Aimbeast folder…**
   and select your Steam install, Steam library, Aimbeast install or the
   **Trainer/Statistics/Normal** directory. If there are multiple installations,
   pick the one you actually use. The resolved Normal folder is displayed.
3. Read the consent text, allow synchronization and choose **Start Sync**.
   Leave it running while you play. The first successful snapshot establishes
   a baseline; start before playing the attempts that you want to count. When
   you stop, no new upload begins; a request already in flight may finish.
4. Check the result on **My Fight**. Uploading does not guarantee acceptance.
   Automatic scoring depends on league policy. A new draft revision needs its
   own baseline. An old or tied PB is not proof of a new attempt.

You do not select individual files. The server supplies the expected filename
and source for your current match; the client sends only changed, validated
histories for those names. It reads Ranked only from the optional sibling
`Trainer/Statistics/Ranked` of your selected Normal folder. A missing Ranked
folder does not interrupt Normal sync. The site decides whether it can verify
a run; a local log alone does not prove the Ranked board or variant.

The tray has Open, Stop and Quit on supported Windows/Linux desktops. Closing
the window exits; no auto-start or background service is installed.
Folder and upload consent are not retained. Disconnect/forget removes the saved
local credential; revoke it on the site to invalidate it everywhere. Linux GUI
folder picking needs a working desktop file-picker portal; the CLI does not.

## Updates

The GUI checks the latest published stable GitHub release on startup and every
six hours while open. Select **Install update** when sync is stopped. Downloads
are bounded and verified against the SHA-256 asset digest from GitHub's release
API; missing digests fail closed. No Octagon token is sent to GitHub.
Windows opens the verified per-user Setup (including for portable users);
finish Setup normally. Linux replaces the current writable executable atomically
and closes the app; open it again. If the executable is not writable, update
manually from Releases. The OS credential vault is not modified. Folder consent
and session-only tokens still need to be entered again on restart. The first
update from v0.1.0 must be installed manually. Release assets are not
independently signed; SHA-256 verification is not a code signature.

## Command line

```sh
octagon-sync locate
octagon-sync locate "/path/to/Steam"
octagon-sync watch
octagon-sync watch "/path/to/SteamLibrary"
```

`locate` prints paths without reading run contents, asking for credentials or
uploading. If automatic watch finds multiple installations, pass the exact
Normal path from `locate`. Watch displays the selected path and requires
typing `WATCH` before it asks for a token. Ctrl+C stops foreground watch.

Advanced manual diagnostics remain available: `list <folder>` and
`submit <folder> <match-id> <file.json> [...] `. Manual submission requires
explicit filename selection/confirmation and uploads full selected JSON.
There is no need to use it in the normal automatic flow.

## Build / verify

Install Rust 1.100.1 and the usual desktop GUI build dependencies. The project
uses the committed dependency lockfile:

```sh
cargo +1.100.1 test --locked
cargo +1.100.1 build --release --locked --features gui
python scripts/test_discovery.py
```

The executable is `target/release/octagon-sync.exe` on Windows or
`target/release/octagon-sync` on Linux. Omitting `--features gui` builds a
smaller command-line-only binary. Build from source if you don't want to trust
a downloadable executable.

[GitHub Releases](https://github.com/143kmh/143-octagon-sync/releases) is the
destination for versioned public downloads **after a reviewed release is
published**. Actions artifacts are preview/test downloads, not stable releases.
For a published release, use its Windows Setup/ZIP or Linux x64 tar.gz; compare the
archive against the release's `SHA256SUMS` (Linux: `sha256sum -c SHA256SUMS`;
Windows: `Get-FileHash -Algorithm SHA256 .\\octagon-sync-windows-x64.zip`).
Each archive also has checksums for its own contents. These hashes do not
constitute a code signature or an independent security audit.

## Privacy boundaries

- Discovery uses the known Steam locations, direct candidate paths and at most
  512 KiB of the selected Steam directory's `libraryfolders.vdf`, with up to
  64 listed library roots per config. It does not scan trees, Steam accounts,
  game processes, or arbitrary JSON.
- Uploads use the consented Normal and optional Ranked subdirectories, direct manifest names,
  bounded JSON, automatic history field validation, no redirects or proxy
  discovery, and fixed HTTPS endpoint `https://143aim.club/api/octagon/desktop`.
  Game file metadata are editable, not proof of identity. Do not use a folder
  under concurrent hostile control. A platform-specific race audit is pending.
- Automatic history snapshots contain only the allowed score/date/stat fields
  for the expected files, not filesystem paths or unrelated columns; there is
  no telemetry. Raw manual evidence can be read by league reviewers; do not
  upload private or unrelated JSON. The token is not written to application
  files, process arguments or the terminal. Optional persistence uses Windows
  Credential Manager or Linux Secret Service.
- Server-side authentication, match eligibility, deadlines, scoring, review
  and deduplication remain authoritative.

See [the release checklist](docs/release-checklist.md) for what must be verified
before distributing a stable build. MIT.
