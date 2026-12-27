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
   After a successful connection, Sync saves the token to the OS credential
   vault by default. Uncheck that option for a session-only token. If the vault
   is unavailable, Sync still works for this session and never saves the token
   to a plain-text settings file.
2. The app looks for Aimbeast in standard Steam locations and registered Steam
   libraries. If nothing is found, choose **Choose Steam or Aimbeast folder…**
   and select your Steam install, Steam library, Aimbeast install or the
   **Trainer/Statistics/Normal** directory. If there are multiple installations,
   pick the one you actually use. The resolved Normal folder is displayed.
3. Approve automatic history sync for the selected folder once. With the same
   saved token, folder and connection settings, it resumes on future launches.
   To keep manual control, disable automatic sync in Settings; experimental
   Play Offline still requires manual activation. The first successful snapshot establishes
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
the window exits. Startup is optional on Windows. No background service is installed.
Normal/Ranked folder authorization is remembered only when automatic sync is
enabled for that credential, folder and route. Disconnect/forget clears it and
removes the saved credential; revoke the token on the site to invalidate it
everywhere. Linux GUI
folder picking needs a working desktop file-picker portal; the CLI does not.

## Optional desktop settings in 0.2.0

- **Start minimized with Windows** is off by default, and only applies to your
  Windows account. Once enabled, Sync starts quietly at sign-in. If you have
  approved automatic sync and your saved token and folder still match, no button
  is needed. Open from the tray or taskbar to inspect or stop it; starting
  another copy for the same local desktop profile does not launch a second
  watcher or overwrite the stored settings. Disable startup
  before moving or deleting a portable copy. Setup uninstall removes the Sync Run
  value. If migrating from Lite, disable its startup checkbox before deleting it.
- **Use protected RU fallback if the main server fails** is a GUI opt-in.
  The first connection is to `143aim.club`; on network failure it may use
  an encrypted message via `ru.143aim.club`. The mirror cannot read the token
  or the scores. It periodically retries the primary, and never changes route
  on 401, 429 or a valid application refusal. Old alternate-host grants require
  approving the folder again; CLI still uses the primary. Keep the PC clock
  synchronized. [Operator and release guide](ops/ohttp-relay/README.md).
- **UE4SS · Play Offline** (experimental, Windows only) replaces history watching
  for this session. Use a separate Play Offline copy outside steamapps with
  UE4SS 4.0 already installed. Close the game, choose the ue4ss folder containing
  Mods/mods.txt, click **Install offline mod**, allow sending results and start
  sync. Launch the offline copy after the fight loads. Do not run Lite alongside Sync.
  The bundled Lua script checks the local offline results HUD and Workshop ID,
  then records the final score, task name, mode, duration and timestamp in
  Mods/OctagonLite. The desktop client checks the active slot and revision and
  submits matched runs with a repeatable ID. The token stays in the desktop client.
  Review or scoring depends on the server. A lost connection can delay upload.
  Keep Sync running and check receipts before the deadline. The game stops
  recording if its heartbeat expires. To uninstall, close the game, stop sync,
  select the same folder and confirm **Remove mod**. Modified scripts and
  unprocessed journals prevent automatic removal. The Windows uninstaller
  leaves the separate game directory alone.

## Changes in 0.2.3

- A compact Russian/English dashboard separates account verification, game
  folder selection, active sync, pending histories and the last server receipt.
  Open secondary settings or diagnostics only when needed.
- A temporary network failure no longer replaces the first unacknowledged
  history with a newer snapshot. Sync retries the original history only while it
  still matches the current server-authorized target.
- A stale or unprocessable scenario no longer blocks healthy scenarios in the
  same manifest. See [CHANGELOG.md](CHANGELOG.md) for the full list.

## Changes in 0.2.2

- Display all accepted active Rapid, Blitz (3h/12h) and Championship fights alongside Regular, with opponents, scenarios, server-confirmed scores and deadlines.
- Keep finalizing fights visible until settlement, even when the upload window is closed. Refresh fights manually while connected but not syncing; active sync refreshes automatically.
- Older servers remain compatible; the additional cards require the updated 143 server manifest.

## Changes in 0.2.1

- Sync scans only current authorized history files every 500 ms instead of every 30 seconds; unchanged data is not uploaded. Fight manifests refresh every 15 seconds independently of local scans.
- Offline mod journal is drained every second; capture manifest refreshes every 15 seconds. Unchanged heartbeat files are not rewritten every tick.
- Uploads back off after failures (65 seconds on HTTP 429). The local polling interval is not an end-to-end guarantee: game writes, server processing and website refresh still determine visible latency.
- V2 multi-fight protocol remains backward compatible when the server has not enabled V2.

## Updates

The GUI checks the latest published stable GitHub release on startup and every
six hours while open. Select **Install update** when sync is stopped. Downloads
are bounded and verified against the SHA-256 asset digest from GitHub's release
API; missing digests fail closed. No Octagon token is sent to GitHub.
Windows opens the verified per-user Setup (including for portable users);
finish Setup normally. Linux replaces the current writable executable atomically
and closes the app; open it again. If the executable is not writable, update
manually from Releases. The OS credential vault is not modified. Session-only
tokens still need to be entered again on restart. The first update from v0.1.0
must be installed manually. Release assets are not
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
  discovery, and fixed HTTPS endpoint `https://143aim.club/api/octagon/desktop`
  with optional protected GUI relay `https://ru.143aim.club/api/octagon/desktop-relay`.
  Game file metadata are editable, not proof of identity. Do not use a folder
  under concurrent hostile control. A platform-specific race audit is pending.
- Automatic history snapshots contain only the allowed score/date/stat fields
  for the expected files, not filesystem paths or unrelated columns; there is
  no telemetry. Raw manual evidence can be read by league reviewers; do not
  upload private or unrelated JSON. The token is not written to application
  files, process arguments or the terminal. Optional persistence uses Windows
  Credential Manager or Linux Secret Service.
- Until the server acknowledges or rejects a history, the worker can keep one
  normalized, pending snapshot per current target in the user's state directory.
  No token, Steam ID or absolute game path is written into pending files or
  their names. Reopening Sync with the same token and installation still
  requires upload consent; a replaced token never loads the previous scope.
  Old scopes can survive token rotation or uninstall. With every Sync process
  stopped, you can delete the automatic history queue at
  `%LOCALAPPDATA%\143-octagon-sync\history-queue` on Windows or
  `$XDG_STATE_HOME/143-octagon-sync/history-queue` (default
  `~/.local/state/143-octagon-sync/history-queue`) on Linux. This discards
  pending retries and local review copies, not Steam/Aimbeast game files. A missing server
  receipt does not establish when a run was eligible.
- If a match disappears before its receipt, its normalized pending snapshot is
  moved into a local `review/` subfolder, not silently deleted or sent to a new
  match. Ambiguous timing and HTTP 409/422 refusals also preserve a review
  copy. If the previously queued snapshot still lacks a receipt while the
  authenticated manifest authorizes another poll, Sync may store a changed,
  validated intermediate snapshot for local review only. It never replaces the
  first automatic request or queues a later copy as a new scored run. When the
  manifest is unavailable, it does not read this source. The diagnostics log distinguishes these copies from scored attempts.
  Review files are deduplicated per target/reason/content, capped at 128
  (at most 16 MiB of validated histories per scope), and expire after 7 days
  on the next sweep when this exact scope is used. Inactive scopes (including after token rotation) are not swept in the background; remove those manually if no longer needed. There is **no**
  automatic upload or automatic credit from review files. A malformed live
  checkpoint stays untouched and pauses only its target; restore from a
  known-good backup and restart. Do not delete a queue to fix another target.
- Shared PC: stop Sync **before** changing the Steam account used to play.
  History JSON does not identify the player. The saved Sync grant binds the
  upload credential and chosen game folder, not the Steam session.
- Optional Play Offline journals keep the existing numeric `.pos` cursor plus a
  small `.anchor` that binds its boundary to the bytes of the last processed
  row. If that boundary no longer matches, Sync stops this journal for review;
  it does not submit the replacement or remove it on uninstall. Save the
  matching `.runs`, `.pos` and `.anchor` together. Old numeric-only cursors
  remain readable; only subsequent receipts can be bound. Unchanged last
  rows cannot prove that all earlier bytes are unchanged. A downgraded client
  may advance the numeric cursor without updating the witness; on re-upgrade
  that mismatch stops for manual review. Keep the file trio together; do not
  silently discard the witness to force a replay.
- A newly installed or offline client cannot prove when an existing date-only
  first snapshot was played. No live manifest means no new history reads.
  An unobserved file that the game overwrites or deletes is not recoverable
  from Sync; preserve game histories and consult league review when needed.
- Server-side authentication, match eligibility, deadlines, scoring, review
  and deduplication remain authoritative.

See [the release checklist](docs/release-checklist.md) for what must be verified
before distributing a stable build. MIT.
