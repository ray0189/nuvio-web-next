# Security — 0.3

Implemented controls are covered by the tests in TEST-RESULTS.md. This is not an independent penetration test or a certification of every third-party decoder.

## Websites and sessions

The incoming Host authority selects the admin or viewer site; unknown hosts are rejected. `PUBLIC_ORIGIN` and `ADMIN_ORIGIN` must differ, use HTTPS except localhost development, and contain no path/userinfo/query/fragment. Forwarded host/IP headers do not override routing or rate limits. Cloudflare Tunnel must preserve the original Host. No cross-domain cookie Domain attribute is set.

Admin sessions use `nuvio_admin`; viewer sessions use `nuvio_session`. SQLite stores a session scope and authorization queries require the matching host scope. An admin cookie sent to the viewer host cannot authorize requests. Administration routes and admin assets are unavailable on the viewer hostname. Roles/suspension/expiry are checked against the database. Existing sessions migrate as viewer sessions; administrators sign in separately on their hostname. Viewer creation/deletion of profiles is blocked; profile ownership is enforced on selection/state access.

Passwords use Argon2id with random salts. Opaque session/invite tokens have 256 bits of randomness and are indexed by SHA-256 hash. Cookies use HttpOnly, SameSite=Strict and Secure on configured HTTPS origins. Sessions have 30-day absolute and 7-day idle expiry. Write requests require the exact selected origin, JSON content type and session CSRF token. Authentication uses peer, normalized-account and process-wide rate limits. Hashing/KDF concurrency, request count, body size/read time and upstream operations are bounded.

One-time setup requires a separate environment token and a serialized database first-writer check. Account promotion/demotion, password reset, suspension/deletion and explicit device revocation invalidate appropriate sessions. Outstanding invitations are revoked on promotion/suspension/password reset; invitation redemption cannot reset an administrator account. Account/profile mutations preserve at least one active administrator and one profile per account. Destructive UI dialogs reset their default to Cancel on each use.

## Invitations and configuration

Invites expire after a configurable 1–720 hours, redeem once under a writer transaction, and point to the viewer domain using a fragment. The viewer removes the fragment before submitting it in JSON. Unused copyable invitation tokens are encrypted server-side and cleared on redemption/revocation. Lifecycle history is retained with bounded display/age retention. Old hashed-only invitations remain redeemable, but their original plaintext URL cannot be redisplayed. Invite redemption sets the viewer password and revokes existing devices.

The global manifest/configuration uses AES-256-GCM with the existing external 32-byte master key and fresh nonces. Its raw URL is write-only, never sent in the viewer capability document, and never placed in frontend bundles/logs. Account/password/profile state remains in the protected volume. The migration does not rotate keys or alter existing encrypted settings. Protect `.env`, full snapshots and host/Docker access; a Docker operator or root has privileged access by design.

## Upstreams, relay and artwork

Public HTTPS/443 without userinfo/fragments is required. Private, loopback, link-local, CGNAT, multicast, documentation and transition addresses are rejected. All DNS answers must pass, connections pin validated addresses, redirects are individually revalidated, system proxies are disabled and TLS certificates remain verified. Arbitrary client-provided relay URLs are not accepted. Server-only addon request headers are allowlisted and stripped across origin-changing redirects/HLS children.

Media tickets are bounded/expiring, bound to the owning live session and global configuration revision, and invalidated on changes. Relayed bodies periodically recheck revocation. Single byte ranges, size-bounded rewritten HLS playlists and UTF-8 SRT/VTT are supported. Media files stream without full-file buffering. Images have bounded queue/read/body/cache limits and raster signature validation; SVG/HTML is rejected. HTTP image declarations only receive an HTTPS upgrade, never an insecure-fetch exception. Relative artwork resolves against its resource URL.

Direct playback is restricted to administrator-verified browser-safe origins. The browser necessarily sees a direct playback URL. A generic origin allowlist cannot classify arbitrary account tokens or unsafe redirect targets. Required private headers force relay. Direct AVPlayer playback additionally requires upstream CORS/range support; a CORS failure does not reveal private credentials or automatically introduce a relay. Existing direct streams cannot be revoked by the Nuvio server after delivery.

Only allowlisted response fields are reflected. URL/high-entropy-text redaction reduces accidental metadata leaks, but no generic sanitizer recognizes every secret hidden in arbitrary provider prose. Use a trusted global manifest. Stream URLs, provider exception strings, request bodies and credentials are excluded from structured audit events. Configure external proxy logging accordingly.

## Client decoding and dependency supply chain

AVPlayer/decoder modules are pinned by source version and per-file SHA-256. The source repository distributes fetch tooling/notices rather than prebuilt third-party binary assets. Runtime modules are self-hosted; no CDN codec fetch is required from a viewer's browser. Native playback does not load them. CSP permits self scripts, required generated blob workers/worklets, and WebAssembly compilation; it does not permit arbitrary JavaScript unsafe-eval or inline scripts. COEP is not forced; shared-memory threading is disabled when isolation is unavailable.

Browser media parsing/decoding increases the client attack surface and is sandboxed by the browser. Keep browsers/dependencies updated. Review upstream framework/codec licensing and corresponding-source provenance before redistributing built images/assets. The compiler/C-source provenance of upstream prebuilt WASM is not independently certified by this project. Physical-device HDR/audio/hardware performance and full codec coverage remain operator validation items.

## Backup and rollback

Portable backups require administrator reauthentication plus a separate passphrase-derived authenticated encryption key. Restoration validates/decrypts before a transactional replacement, reencrypts configuration under the destination master key and revokes sessions/invites. Portable exports omit ephemeral credentials/history as documented; full offline snapshots preserve the exact deployment database including invitation records. Keep passphrases separate.

Deployment snapshots copy the complete stopped SQLite directory with ownership preservation, plus environment and the matching image. Rollback restores that pair and never deletes the Docker volume. Do not start the old binary on the migrated schema without restoring its database snapshot. The scripts are syntax checked and their data/image lifecycle is exercised by isolated Docker upgrade/rollback tests; they were not executed against the live NAS.
