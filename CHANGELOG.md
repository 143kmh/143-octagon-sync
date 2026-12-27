# Changelog

## 0.2.5

- Retain the first unacknowledged history after inconclusive replies. Keep
  normalized local evidence for manual review after a window changes or the
  server reports ambiguity. Keep a bounded review copy of intermediate changes
  observed while another snapshot is pending and the manifest remains
  authorized. Review snapshots **are not automatically uploaded or scored**.
- A damaged checkpoint no longer blocks healthy match targets. Keep 409
  retryable and preserve ambiguous or mixed receipts.
- Bind V2 history evidence to the authorized server window without inferring
  an identity or an exact run timestamp from local history.
- Detect a replaced optional offline journal at its consumed boundary. Retain
  the original journal, numeric cursor and anchor together; do not remove the
  anchor to force a replay. A downgrade followed by re-upgrade can require
  local review.
- Fix Windows autostart readback and persistence under long redirected
  application-data paths. Release an ended Unix writer's lock correctly.
- No game file is changed by the normal watcher. After the update, review any
  reported recovery state rather than assuming an upload awarded Elo.

Both Normal and Ranked remain supported. Lost file revisions between polls,
missing authorized manifests and unproven account identity remain limits.
Windows and Linux x64 builds use the existing installer/update paths; the
Windows installer is unsigned. See the release checklist and the local
recovery audit for exact scope, tests, retention and rollback precautions.

## 0.2.4

- Added an opt-in encrypted RU fallback without changing the primary route.
- Retired the old alternate hostname.

## 0.2.3 (unreleased)

### Desktop experience

- Reworked the window in the 143 Aim Club Digital Decadence style: graphite
  surfaces, muted lilac, and one compact status view.
- Distinguish account verification, local Aimbeast folder, sync state,
  pending histories and the last server-confirmed upload. Upload confirmation
  does not mean the server awarded a score.
- Retain explicit upload consent, OS credential storage, both existing
  server addresses, and the existing tournament/history protocols.
- Keep the activity log, active fights, relay and optional offline mode out of
  the way until needed. Russian and English status/help text are supported.
- Default to saving an accepted token in the system vault. Never fall back to a
  token file. Persist automatic Normal/Ranked sync only after explicit approval
  for the same credential, canonical folder and route.
- Add opt-in minimized Windows sign-in startup that contains no token or path to
  the user's game. Existing startup entries for the same executable migrate.
  The history watcher sleeps longer when there are no authorized targets.

### Synchronization

- Preserve the first unacknowledged normalized history across retries and
  process restarts, scoped to the same token, installation and selected match.
  Retry against the current verified server target; never replay stale revisions.
- Keep healthy targets moving after a scenario-specific 409 or 422.
- Cache unchanged normalized histories and recheck periodically; avoid
  repeatedly parsing the same file during every short polling interval.
- Make offline journal processing recover after oversized records and preserve
  unprocessed journals during removal. The mode remains experimental.

### Security and packaging

- Updated the locked serde_json patch release without introducing a new crate.
- On Linux, in-app replacement preserves the existing executable's user/group/other
  permissions. Download errors no longer expose transient release asset URLs.
- Public release automation no longer runs from pushes. Creating a draft is
  manual; publication remains a separate owner decision.

See `docs/release-checklist.md` for platform and live integration checks before
publishing a stable build. Existing release and installation paths remain supported.
