# 143 Octagon Sync — developer preview

Optional, open-source local evidence uploader for Aimbeast and 143 Octagon. If a qualifying PB is detected by the website, you do not need this program.

**Not a release.** The real Aimbeast run schema and production endpoint have not been verified. This preview sends only explicitly selected JSON files for administrator review; it does not automatically identify or award valid game scores. There is no tray, continuous scanning, automatic startup, or updater yet. CI is provided for Windows and Linux. Commit the generated Cargo.lock after the first successful dependency resolution before distributing binaries, and switch release builds to `--locked`.

## Build from source

Install a stable Rust toolchain, then run:

```sh
cargo test
cargo build --release
```

The executable is `target/release/octagon-sync.exe` on Windows, `target/release/octagon-sync` on Linux. GitHub Actions builds preview artifacts (not signed releases). Do not distribute them as production-ready until audited.

## Usage (after the website feature is deployed)

1. On the website, open My Fight → Local results → 143 Octagon Sync. Generate a short-lived upload token and copy the match ID. The token only authorizes uploads for that match, expires within 24 hours, and can be revoked or replaced on the website.
2. Choose the dedicated folder containing actual run JSON, not your home directory, desktop, game configuration directory or any folder with unrelated files. List the direct JSON filenames if needed:

```sh
cargo run -- list "/path/to/run-results"
```

3. Explicitly select the run files to submit:

```sh
cargo run -- submit "/path/to/run-results" "MATCH_ID" "run1.json" "run2.json"
```

4. Review the exact filenames and byte counts, type SEND, then paste the token at the hidden input prompt. Do not pass tokens as command-line arguments or publish them. Verify the submission in My Fight. Uploads alone do not award points. Manual review must occur before cutoff.

## Security and privacy

- The only application HTTP destination is https://143aim.club/api/octagon/desktop. HTTPS certificate checks are enabled, redirects and HTTP proxy discovery disabled. No telemetry, remote configuration or self-update. Dependency downloading during a source build is separate from running the program.
- Explicit folder capability via cap-std; direct filenames only, no recursion, no absolute paths, parent traversal, symlinks or non-regular files accepted by initial checks. The program does not scan other folders or access game processes. Do not use an actively hostile or concurrently modified directory; the preview has not undergone a platform-specific filesystem race audit.
- List reads names and file types only. Submit reads explicitly named files; valid UTF-8 JSON objects/arrays, at most 128 KiB each, 10 per batch, 512 KiB total. No filesystem paths are transmitted.
- JSON contents are uploaded in full after explicit confirmation. Until real Aimbeast samples are validated, JSON format alone cannot distinguish run data from a config or private file. Inspect files yourself and never upload unrelated JSON. Administrators can inspect submitted contents. Raw evidence is scheduled for deletion after 14 days, with review metadata retained.
- The token is not written to disk, environment variables or command-line arguments by the application. It is held in process memory while uploading. Avoid clipboard exposure; revoke after use. No Steam password or Discord token required.
- No persistence or automatic installation. Close the application to stop it.
- Server-side authentication, rate limits, match membership, deduplication and evidence review remain authoritative. Editable local JSON is not proof of authenticity.

## Audit it yourself

Give your AI agent this repository and ask it to enumerate all filesystem reads/writes, outbound requests, secrets handling, dependencies, CI permissions, and any gaps between the privacy claims and implementation. Inspect dependencies too. Source visibility alone is not proof that any downloaded binary corresponds to it; build from source or verify a future reproducible release.

## Roadmap

- Obtain anonymized real Aimbeast run examples; implement strict parser, scenario identity, timestamp checks, and deduplication before automatic scanning.
- Add a tiny tray UI and explicit folder permission, dry-run preview, and start/stop control.
- Add safe incremental synchronization only for recognized runs relevant to current slots, scoped credentials, and a local transmission log.
- Verify Windows/Linux operation, lock dependencies, and produce versioned checksummed release artifacts.

MIT. No private website source is included.
