# Nuvio Web Next — 0.3

Nuvio's streaming UI and lightweight Rust/Axum/Tokio + SQLite backend, with separate administrator/viewer websites and native-first Libmedia AVPlayer compatibility decoding. One production application container, one persistent volume, one global Stremio/AIOStreams manifest. No Redis, PostgreSQL, search service, worker service or server-side transcoding.

**Existing NAS installation:** follow [NAS upgrade and rollback](docs/NAS-UPGRADE.md). Keep your existing `.env`, master encryption key and Docker volume. Do not copy `.env.example` over a working deployment.

## Websites

| Website | Purpose |
|---|---|
| `https://admin-test.raystro.win` | Administrator login; overview, global manifest, users, invitations, profiles, devices, playback, monitoring, backups, settings and logs |
| `https://test.raystro.win` | Viewer login, profile selection, discovery, Movies, TV Series, Collections, search, library, continue watching, personal settings and playback |

Both names route through the existing tunnel to `http://nuvio:3000`. Configure `ADMIN_ORIGIN` and `PUBLIC_ORIGIN` with different authorities. Preserve the incoming Host header. Unrecognized hosts are rejected. Administration endpoints and administrator assets return 404 on the viewer hostname. Host-only cookies and database session scopes prevent an administrator cookie being replayed on the viewer host. An administrator can also sign in separately as a viewer.

## Features

- Compact dedicated admin sidebar, tables, confirmation dialogs, status badges and inline feedback.
- Create/edit users; reset passwords; promote/demote administrators; suspend/reactivate/delete accounts; revoke devices; view recent activity.
- Expiring one-use viewer invitations, copyable links, configurable 1–720-hour lifetime, revocation, and unused/redeemed/expired/revoked history. Promotion and suspension revoke outstanding invites.
- Create, rename and delete profiles in administration. At least one profile/account and one active administrator are protected transactionally.
- Profile picker and compact personal settings: profile selection, audio/subtitle language, speed, account identity and logout. History, preferences, progress and watchlists are isolated by profile.
- One encrypted, write-only global manifest; connection testing, capability discovery, bounded catalogue/metadata caching, request deduplication and immediate invalidation after changes.
- Standard and custom catalogue types, including collection-typed catalogues containing movies/series; dedicated collection catalogue navigation; metadata items/metas/videos collection children; episodes and episode-specific resume.
- Lazy catalogue rows and artwork, bounded row concurrency, progressive title batches, stable poster sizing, skeletons, useful error/empty states and artwork fallbacks.
- Safe relative artwork resolution, HTTPS upgrades for HTTP image declarations, public-address checks on redirects, raster signature validation, queued image fetching and an 8 MiB image cache.
- Existing Nuvio controls with native HTML5 first, then lazy AVPlayer WebCodecs/WASM fallback for the **same source**. Supported audio/subtitle selection, speed, seeking, resume, fullscreen and PiP capability handling. No automatic source switching or application-level quality downgrade.
- Encrypted portable backup/restore, WAL SQLite, additive migrations, structured credential-free audit events and bounded server resource use.

## Fresh installation only

```sh
cp .env.example .env
openssl rand -hex 32  # use as NUVIO_MASTER_KEY
openssl rand -hex 32  # use a DIFFERENT value as NUVIO_SETUP_TOKEN
chmod 600 .env
# Edit .env and set the exact two origins.
docker compose up -d --build
```

Use the administrator website for one-time setup with the server setup token. Create the administrator, configure the global manifest, then create viewer accounts/invites. Viewers never enter provider credentials or manifest URLs. For local development use `PUBLIC_ORIGIN=http://localhost:3000` and `ADMIN_ORIGIN=http://127.0.0.1:3000`.

Docker builds default to **one Rust build job**. The Node stage only fetches verified playback assets at build time; Node is not present in the runtime. The production container runs as UID 10001 with a read-only root, dropped capabilities, one persistent `/data` volume and a loopback host port.

## Playback dependencies and routing

Libmedia AVPlayer **1.4.0** is pinned by framework commit and individual asset SHA-256 hashes. Run `npm run vendor` for local development; Docker does this automatically. Native playback does not download AVPlayer or codec modules. Compatibility playback requests only the required self-hosted decoder modules. Prebuilt third-party binaries are generated/downloaded dependencies, excluded from this source repository and ZIP.

Private upstream URLs remain behind authenticated, session-bound relay handles. Verified browser-safe origins can be allowlisted for direct playback; streams requiring server-only headers still use relay. AVPlayer direct fetch requires upstream CORS and range support. It does not silently turn a direct stream into a relay when CORS fails. See [playback behavior and limits](docs/PLAYBACK.md), [security](docs/SECURITY.md), and [third-party provenance/licensing](third_party/libmedia/NOTICE.txt).

Native browser capabilities, hardware decoder availability, HDR output, audio channel layout and PiP differ by device. The short generated fixtures in the automated tests do not certify every advertised codec or physical mobile device. Upstream decoder build scripts include GPL flags; do not describe the entire dependency set as LGPL-only. Source/fetch tooling and notices are included; public redistribution of built codec binaries/images needs corresponding-source/provenance review.

## Development and verification

Requires Rust 1.100+, Node 22+ and Docker for container upgrade tests.

```sh
npm ci
npm run vendor
# Export DATA_DIR, NUVIO_MASTER_KEY, NUVIO_SETUP_TOKEN and both origins.
cargo run --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
npm test
npx playwright install chromium firefox webkit
npm run test:browser
```

Frontend modules are embedded in the executable; rebuild after editing them. Playback assets are streamed from `VENDOR_DIR` (default `vendor/libmedia`), independently replaceable without rebundling the application. `cargo run` does not read `.env` automatically.

See [test results](docs/TEST-RESULTS.md), [architecture](docs/ARCHITECTURE.md), [artwork/NAS investigation](docs/ARTWORK-AUDIT.md), and [source audit](docs/AUDIT.md). Keep encrypted backups and their passphrases separately. The portable backup format excludes sessions/invites and revokes them on restore; use the offline full-volume snapshot for exact deployment rollback.
