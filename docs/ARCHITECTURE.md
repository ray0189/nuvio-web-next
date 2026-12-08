# Architecture — 0.3

The original Rust/Axum/Tokio process serves two host-specific frontend entry points and one SQLite database. The viewer keeps the supplied Nuvio design/player controls; the administrator uses independent compact HTML/CSS/JS with sidebar sections and tables. There is one runtime container, one `/data` volume and no Redis, PostgreSQL, search daemon or worker service.

```mermaid
flowchart LR
  A[Admin hostname] --> H[Host routing + scoped sessions]
  V[Viewer hostname] --> H
  H --> R[Rust / Axum / Tokio]
  R --> D[(SQLite WAL)]
  R --> M[Encrypted global manifest]
  M --> U[Advertised addon resources]
  R --> C[Bounded JSON + image caches]
  V --> P[Native-first Nuvio player adapter]
  P --> L[Lazy AVPlayer / WebCodecs / WASM]
  P --> S[Safe direct URL or restricted relay]
```

## Backend

`main.rs` validates origins, routes embedded admin/viewer assets, rejects unknown Host authorities, sets CSP/security headers and streams independently fetched codec assets from disk. Forwarded host/IP headers are not trusted. `security.rs` handles Argon2id, authenticated encryption, origin/CSRF checks, rate limits, host-only cookies and persisted session scopes. Administrator cookies cannot authorize viewer-host requests. Administration routes/assets are unavailable on the viewer hostname. Administrator sessions can use authenticated personal/resource APIs on their own host; this does not expose administrator APIs to viewers.

`api.rs` retains account state, manifest/resource, relay, monitoring and backup behavior. `admin.rs` extends account editing/reset, invitation lifecycle, profile management and system information. Password resets, promotion and suspension invalidate appropriate sessions/invites. Mutations maintain an active administrator and at least one profile per account. Profile state merges serialize with SQLite's writer lock.

`migrations.rs` applies the additive version-2 migration under a writer transaction. Existing sessions default to viewer scope; existing account/profile/settings records are untouched. The encrypted manifest uses the original master key and is loaded unchanged. Migration is idempotent; schemas newer than 2 are refused. Exact rollback restores a stopped full database snapshot and its corresponding image/environment.

## Resource flow

The administrator-managed manifest URL is encrypted and write-only. Viewers receive a sanitized capability document and resource replies. Catalogue construction honors declared type/id/resource constraints and supported search/genre/skip extras. Custom types are preserved; collection-typed catalogues can contain movie/series entries. Collection metadata can expose typed `items`, `metas` or `videos`. Movie/TV navigation includes matching entries from custom collection catalogues rather than discarding them by outer type.

Upstream JSON requests have public-address/HTTPS/443 policy, DNS answer validation and pinning, redirect validation, no environment proxy, connection/read/body limits and bounded concurrency. Cache keys include configuration revision. Saving configuration invalidates JSON, image and media-handle caches for all users immediately. Concurrent identical requests share a cache fill.

Artwork uses resource-relative URL resolution. HTTP image declarations are upgraded to HTTPS; insecure HTTP fetching remains unsupported. Valid raster magic is required even if the Content-Type is generic. Non-raster/SVG/HTML bodies are rejected. Cache fills queue behind the bounded upstream pool instead of failing every image after the first eight. Browser lazy loading, image dimensions, batch rendering and fallback artwork reduce request bursts and layout shifts.

## Bounds

- 64 concurrent request handlers; 8 upstream operations/active relay bodies; 2 password/KDF operations; 4 SQLite connections, WAL and foreign keys.
- JSON cache 16 MiB weighted, 5-minute TTL, single-flight fill. Raster cache 8 MiB weighted, 10-minute TTL, single-flight fill.
- JSON 2 MiB and 30-second request window; images 4 MiB with queue/fetch deadlines; HLS 1 MiB; subtitles 2 MiB. Media file bodies stream without whole-file buffering.
- 20,000 bounded media handles with expiry and session/revision checks. Relayed bodies periodically recheck revocation.
- 4,096 expiring rate-limit buckets; bounded authentication/account/global limits. 8 profiles/account; 10 active sessions/account; 30-day absolute/7-day idle session expiry.
- Profile data 1 MiB, up to 2,000 library/progress entries; structured audit retention approximately 10,000 events; invitation history shown up to 500 records and aged out after 180 days.
- Viewer: 4 concurrent lazy catalogue rows, initially 24 rendered titles per row and explicit batches/pagination. Posters use browser lazy loading.
- AVPlayer: one active player, 5-second preload preference, decoding modules downloaded on demand. Browser/codec allocation is not a strict client heap cap.

## Playback

`engine.js` presents an HTML media-like control surface to the existing `player.js`. Native HTML5 is attempted first. Unsupported/decode errors lazily load the pinned AVPlayer UMD modules, prefer hardware WebCodecs, and allow upstream's browser-software/WASM fallback. The same source, timeline, speed, volume and controls are retained. External subtitles load independently, so one malformed subtitle does not prevent video startup. Track selection bridges native and AVPlayer stream APIs. The adapter cleans up player instances, PiP capture tracks and DOM renderers on close/source change.

There is no server transcoder or AVTranscoder/encoder asset set. Safe direct URLs remain direct for AVPlayer, which requires CORS/range support; the application does not automatically relay them after a CORS error. Private URLs/headers stay in authenticated relay tickets. Source quality and source identity are not automatically changed. Native HLS variant behavior and actual HDR/display/audio output remain browser/device concerns.
