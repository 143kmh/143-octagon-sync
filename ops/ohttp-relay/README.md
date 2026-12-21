# Protected RU fallback

Direct main access stays the first option and remains the only CLI route.
Opt-in GUI fallback uses a standard [RFC 9458](https://www.rfc-editor.org/rfc/rfc9458.html)
message tunneled by ordinary HTTPS through the existing RU site. No Russian
proxy/DNS changes. Do not send credentials outside the encrypted message.

1. Build the owner-side gateway from the reviewed commit with
   `cargo build --locked --release --features relay-server --bin octagon-sync-relay-gateway`.
2. On the owner machine only, run
   `octagon-sync-relay-gateway init-key /owner/relay/current.key 1`.
   It creates a private 0600 file and prints **only its public configuration**.
   Restrict the parent directory. Make the file readable only by the gateway UID
   (65534 in the Docker example). Mount it read-only; never give the file or seed
   to GitHub, the mirror operator, or agents through chat.
3. Merge the Compose overlay after checking real network names/permissions.
   Only the sidecar joins egress; no published port. Use its private alias to bind.
   Import `handleOctagonRelay` from `./edge-branch.mjs` in the owner RU gateway;
   call it after existing trusted ingress/Host validation and before generic
   POST/body rejection. Keep all unrelated routes and auth policy unchanged.
4. Before public release, run real closed smoke on the gateway and public RU smoke
   from a Russian provider using a synthetic unauthorized manifest request.
   Use a separate test account to verify Connect while the main route is disabled
   only on the test machine. Do not send actual score evidence during verification.
5. Set GitHub Actions repository variable `OCTAGON_RELAY_PUBLIC_CONFIG_HEX` to the
   verified public hex from step 2. Use the exact SHA Windows/Linux release
   draft and check assets/installer before publishing. CI builds without this
   key do not offer RU fallback. Stable workflow fails without a valid key.

Rotation: create a new seed file with a new ID using the gateway command and
allow the previous one through `OCTAGON_RELAY_PREVIOUS_KEY_FILE` during the
upgrade window. Clients receive the new public key in a reviewed release,
not from the untrusted relay. Remove the old file only after planned retirement.

Size/concurrency and replay are bounded. An identical envelope cannot be
forwarded twice in one gateway process. Freshness is ±120 seconds and
application evidence deduplication still applies to new envelopes on retry.
The relay observes timing, sizes and network addresses, not the credentials
or request/response contents. Primary endpoint rate limits remain in place;
many relayed users may share one upstream IP quota, so start with a pilot.

Rollback: remove only the owner gateway branch and stop this sidecar. Primary
Sync and the RU website do not depend on it. Store private keys safely if
temporary rollback is planned.
