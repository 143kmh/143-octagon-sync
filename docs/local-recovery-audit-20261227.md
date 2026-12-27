# Sync client: local-data and recovery audit (2026-12-27 UTC)

Scope: Linux execution of the exact CLI/GUI watcher or journal functions against
synthetic files and local transports. No real user account, game run, production
write, tag or release. Base: `c50b2c4324e27e80d4400cdb0f179e3bd1776630`;
tag v0.2.4 resolves to `dabf91bdf580ec97f10887f300100b1b8d32e5f6`.
The two client source trees are identical (only the manual tag workflow differs).
This is not evidence of who installed the release.

## Reproduced on the baseline

|Case|Prior result|Candidate|
|---|---|---|
|Unacknowledged target dropped from the next authenticated manifest|Watcher deleted the only queued snapshot (main.rs:540–551, outbox.rs:65–71)|Retire locally, never upload into a different or closed match|
|One invalid recovery checkpoint|A single parse error at main.rs:547 stopped all healthy targets|Pause only the affected target, preserve its bytes, log the reason, show unknown pending count|
|Unknown well-formed 2xx state|main.rs:592–598 removed the snapshot as if confirmed|Retain and retry; do not infer eligibility|
|An AMBIGUOUS receipt|Local evidence discarded even though not confirmed for scoring|Keep a bounded review copy; preserve mixed results, do not undo confirmed rows|
|HTTP 409|main.rs:604–608 removed first sample, then sampled the latest after the cooldown|Keep the first sample and retry; do not let an obsolete file be automatically attributed; 422 remains locally reviewable|

An additional Windows code defect: querying `RegGetValueW(HKEY_CURRENT_USER,
"HKCU\\Software...")` does not read the same key written by `reg.exe add HKCU\\Software...`.
The candidate separates root and subkey and adds a Windows-only disposable-key test.
Native HKCU/install/uninstall and real Aimbeast gameplay require Windows; a Linux
test pass is **not** verification of that OS.

## Evidence path and limits

* Both direct `Trainer/Statistics/Normal` and its literal `Ranked` sibling
  are supported. Files are chosen strictly from an authorized server manifest;
  there is no unrestricted library scan. V2 observations echo the manifest’s authorized window key; this is a scope constraint, not an identity or time claim. No active manifest, no reads of new
  gameplay. No file watcher is relied on for correctness: periodic polling
  rechecks unchanged size/mtime after 10 s. A file that exists only between
  polls cannot be guaranteed detectable.
* UTF-8/BOM and BOM-tagged UTF-16 LE/BE, bounded 128 KiB files, the known
  consecutive Date and nine numeric arrays. Labels have day, not time or player
  ID. No stable physical attempt ID exists in these snapshots. Unsupported
  shapes/oversize or damaged rows defer an entire snapshot rather than send
  unknown private fields or renumber positions. Exact time, owner, and two
  identical rows across copies cannot be proved by editable local history.
* Earliest unacknowledged history is synced to a temp file then atomically
  renamed into one scope per token/installation/selected match and one slot
  per target/revision/board/window. A real subprocess termination before
  receipt releases the OS lock without dropping the pending bytes. POSIX
  directory entries are now flushed; Windows power-loss semantics, actual
  hardware failure, and an OS crash during disk firmware write are untested.
* This is **not** a per-run append journal for normal Steam mode. Only the
  oldest unacknowledged snapshot per target is eligible for automatic upload.
  During a still-authorized poll a changed validated intermediate version is
  preserved for local review without changing that first payload. Without an
  authenticated manifest (or between polls) newer changes survive only if
  retained by Aimbeast. Rewritten/truncated
  unseen rows, missing pre-install history, absent manifests, token rotation
  and overlapping PCs remain limits. No replay or repair of expired real fights
  is performed by the client. Never synthesize an empty initial baseline,
  guess UTC from a date, or credit history from another token.
* `OBSERVED` means received, not necessarily accepted for competitive score.
  `AMBIGUOUS`, a scoped weekly ambiguity and partial review rows are not
  equivalent to a failed entire batch. Unknown nested states also preserve a local review copy without inventing additional score. The log distinguishes these cases.
* Optional offline Lua journals are distinct from Steam histories. A successful
  source-specific terminal receipt advances the byte cursor; a transient
  transport failure leaves it intact. The mod heartbeat expires after 90s
  without a renewal. The journal does not independently discover matches;
  no pre-authorization capture. At the baseline truncated journals smaller
  than the saved offset rewind, but equal-sized replacement at the saved boundary was
  reproducibly reported as drained. The candidate binds the last processed row,
  halts for local review on mismatch, and refuses to automatically uninstall
  the questionable journal. Decimal-only cursors from older versions remain
  unverified until a subsequent receipt. Earlier changed bytes with an identical
  boundary are not detected by this bounded check. Keep original journals;
  changes to old or rejected eligible scores require human adjudication.
* Per-user autostart is opt-in, fixed quoted executable and `--background`;
  Windows credential persistence uses the configured OS store. None of these
  is a guarantee that the person playing in a shared Steam install is the
  person signed in to Sync. A warning is shown on the normal-history consent
  screen; stop Sync before switching game accounts.
* No live proxy, real users, game engine or installer were invoked in these
  checks. TLS, rollout, per-match idempotency, post-deadline acceptance and
  leaderboard behavior have separate server/infrastructure evidence.

## Validation and release gates

Reproduced before fixes: all 24 existing CLI Rust tests passed, four added
watcher tests failed on the actual outbox/watcher. A separate negative control
  on the prior candidate also confirmed equal-size journal replacement was
  silently treated as drained by send_next (0 pass, 1 expected failure). Candidate: 32 CLI tests
passed + one fixture marked ignored but run by the subprocess crash test;
55 Linux GUI tests passed + the same fixture; 5 standalone CLI black-box
contracts passed. The GUI suite overlaps the CLI suite; do not add those
totals as independent tests. Rust 1.100.1, Cargo.lock unchanged. All new data
generated by fixtures, no personal file or token included.

Do not merge/release on the basis of these tests alone. Native Windows
installer/autostart, Credential Manager, UI, protected relay configuration,
latest server receipt compatibility and competition finalization need
independent sign-off. Existing CI builds artifacts on branch/PR; releases and
tagging are manual workflows. No release, installer publication or tag is
necessary to review this patch. A binary rollback does not score review files.
Keep review contents private; deleting this scope also deletes local recovery.

Windows runner note: an intermediate PR revision reproduced Win32
ERROR_PATH_NOT_FOUND while archiving long recovery paths (five native failures).
The candidate uses a single short digest of scope + content and canonical
verbatim Windows paths for native tempfile persistence. A Windows-only
redirected-profile fixture exercises a full path longer than 260 characters.

Independent repeated parallel Linux suites exposed false writer-busy on quick restart.
The regression deterministically duplicates the real flock file description,
proves that another active writer is still excluded, and checks prompt reacquisition
after the former writer ends even if an inherited descriptor has not yet closed.
A second regression verifies [1] → [1,2] → [1]: the middle is recoverable for
manual review only during a still-authorized poll, never auto-uploaded, and
never read during a manifest outage.
