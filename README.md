# 143 Octagon Sync — developer preview

Optional, open-source local evidence uploader for Aimbeast and 143 Octagon. If a qualifying PB is detected by the website, you do not need this program.

**Not a release.** The observed Aimbeast files are UTF-16 LE JSON objects containing parallel arrays of attempts, with date-only labels and no Steam or task ID. The preview supports manual uploads, a foreground watch mode and an optional native graphical window; real before/after append behavior has been confirmed for one Normal scenario; the production endpoint still requires verification. Optional Windows and Linux tray controls are implemented; no automatic startup or updater. Automatic score acceptance is disabled by default on the server. CI is provided for Windows and Linux. Before distributing production binaries, commit Cargo.lock and use `--locked` in release builds.

## Build from source

Install a stable Rust toolchain, then run:

```sh
cargo test
cargo build --release
cargo build --release --features gui
```

The executable is `target/release/octagon-sync.exe` on Windows, `target/release/octagon-sync` on Linux. GitHub Actions builds preview artifacts (not signed releases) with SHA256SUMS, BUILD.txt (source commit, platform, Rust compiler), and the exact Cargo.lock used for that build. CI uses --locked once the lock has been generated. Until Cargo.lock is committed, separate runners can resolve different dependencies. Do not distribute them as production-ready until audited.

## Graphical preview

Run `cargo run --features gui` with no arguments, or start the GUI build executable without arguments. Create your personal token in My Fight → Octagon Sync, paste it once, and press CONNECT. Optionally remember it in the native credential vault. The app displays your nickname, avatar (supported Steam JPEGs), belt, Elo and current fight. Select the dedicated Trainer/Statistics/Normal directory, read the upload disclosure and explicitly enable consent, then press START SYNC. The active session discovers the next fight and updated scenarios automatically. STOP prevents subsequent uploads after the current request finishes. On Windows and Linux desktops with StatusNotifierItem support the tray has Open, Stop synchronization and Quit. The window can be minimized; it remains recoverable from the taskbar. No background persistence after closing. If tray creation fails, normal window mode is retained. The on-screen session log retains the last 200 messages in memory, not on disk. The folder and upload consent are not persisted. With Remember enabled the personal token is stored in Windows Credential Manager or Linux Secret Service, never a plaintext config. On restart the client attempts to reconnect using that credential; uploading still requires explicit folder selection and consent. Disconnect / forget removes the local credential; revoke the token on the website to invalidate it everywhere. Closing the window exits the process.

The UI is optional; the CLI build does not compile eframe or rfd. Linux GUI uses native windowing and the desktop file-picker portal, which may require the corresponding desktop service. GUI builds have more dependencies and a larger binary than CLI builds. Neither variant has completed an independent security audit.

## Usage (after the website feature is deployed)

1. On the website, open My Fight → Local results → 143 Octagon Sync. Generate a personal sync token. It is valid until revoked or replaced, and is bound to your Octagon account. It can read your profile/current fight and upload only for your own open match. The website shows the secret only once at creation. Manual CLI submit still takes an explicit match ID; the GUI and automatic watch do not.
2. Choose the dedicated folder containing actual run JSON, not your home directory, desktop, game configuration directory or any folder with unrelated files. List the direct JSON filenames if needed:

```sh
cargo run -- list "/path/to/run-results"
```

3. Explicitly select the run files to submit:

```sh
cargo run -- submit "/path/to/run-results" "MATCH_ID" "run1.json" "run2.json"
```

4. Review the exact filenames and byte counts, type SEND, then paste the token at the hidden input prompt. Do not pass tokens as command-line arguments or publish them. Verify the submission in My Fight. Uploads alone do not award points. Manual review must occur before cutoff.

## Foreground watch mode

Aimbeast stores statistics beneath its Steam installation:
`Aimbeast/Aimbeast/Trainer/Statistics/Normal` and `Ranked`. Select the Normal directory (relative path is the same on Windows/Linux). Ranked is deliberately not read: the current league uses normal boards, and its ranked file identity is not yet verified.

```sh
cargo run -- watch "/path/to/Aimbeast/Aimbeast/Trainer/Statistics/Normal"
```

After WATCH confirmation and a hidden token prompt, the client polls the site's manifest every 30 seconds, reads only listed direct filenames, and sends only changed histories. No entire-folder recursive upload, no startup persistence; Ctrl+C stops it. Baseline is the first successful snapshot after selection; old rows are excluded, and new slot revisions establish new baselines. An edited/truncated/reordered history is rejected. A file that does not yet exist is not treated as proof of an empty baseline. The API may already count a qualifying new PB without the utility. The utility cannot independently authenticate the game-produced data.

## Security and privacy

- The only application HTTP destination is https://143aim.club/api/octagon/desktop (including the avatar fetched via a fixed-host, bounded server proxy; the client does not contact Steam directly). HTTPS certificate checks are enabled, redirects and HTTP proxy discovery disabled. No telemetry, remote configuration or self-update. Dependency downloading during a source build is separate from running the program.
- Explicit folder capability via cap-std; direct filenames only, no recursion, no absolute paths, parent traversal, symlinks or non-regular files accepted by initial checks. The program does not scan other folders or access game processes. Do not use an actively hostile or concurrently modified directory; the preview has not undergone a platform-specific filesystem race audit.
- List reads names and file types only. Submit reads explicitly named files; UTF-8 or BOM-marked UTF-16 JSON objects/arrays, at most 128 KiB each, 10 per batch, 512 KiB total. No filesystem paths are transmitted.
- Manual JSON contents are uploaded in full after explicit confirmation. Watch mode uploads entire changed matching histories after explicit WATCH consent, including earlier scores; the server retains row hashes and newly observed best scores, not raw history text for watch mode. Manual JSON format alone cannot distinguish run data from a config or private file. Watch mode is limited to the server-listed names in the selected Statistics/Normal directory; name matching is not proof of scenario identity. Inspect files yourself and never upload unrelated JSON. Administrators can inspect submitted contents. Raw evidence is scheduled for deletion after 14 days, with review metadata retained.
- The token is never written to plaintext application files, environment variables or command-line arguments. GUI may store it in the native OS credential vault with consent; CLI keeps it in memory. Avoid clipboard exposure; revoke a compromised token on the website. No Steam password or Discord token required.
- No automatic startup or installation. Only the opt-in native vault credential persists. Close the application to stop it.
- Server-side authentication, rate limits, match membership, deduplication and evidence review remain authoritative. Editable local JSON is not proof of authenticity.

## Audit it yourself

Give your AI agent this repository and ask it to enumerate all filesystem reads/writes, outbound requests, secrets handling, dependencies, CI permissions, and any gaps between the privacy claims and implementation. Inspect dependencies too. Source visibility alone is not proof that any downloaded binary corresponds to it; build from source or verify a future reproducible release.

## Verify a preview artifact

Use only the artifact from the matching GitHub Actions run and source commit. Unpack it and verify `sha256sum -c SHA256SUMS` on Linux or compare `Get-FileHash -Algorithm SHA256 .\\octagon-sync-gui.exe` with SHA256SUMS on Windows. A checksum detects corruption or a mismatch with the artifact's manifest; it is not a signature, independent proof of trust, or proof of reproducibility. Build from source with the included Cargo.lock and compiler information for further review. No public production release has been made.

## Roadmap

- Extend the successful Normal before/after append experiment to more game versions and scenarios; verify Ranked schema and filename identity; strengthen integrity checks before enabling automatic scoring.
- Verify Windows/Linux tray behavior on real desktops, add dry-run preview. Graphical folder selection, consent, start/stop and tray menu are implemented.
- Evaluate optional local log export, stronger file identity and explicit approval for any Ranked support. Current log is in memory only.
- Commit generated Cargo.lock, verify Windows/Linux operation and publish versioned releases only after audit. Checksummed preview artifacts are implemented.

MIT. No private website source is included.
