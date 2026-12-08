# Source and reference audit

## Inputs and scope

The supplied `nuvio-source.zip` contains twelve files (53,553 uncompressed bytes): Cargo manifest/lock, MECHANICS.md, a Node copy build/server, and HTML/CSS/main/player/mechanics/Rust files. The audit inventoried the entire archive and inspected the frontend/player/mechanics, server/build/config and source notes before choosing the new architecture. There is no existing authenticated backend, database, admin panel or test suite in that archive.

The source's MECHANICS.md explicitly states the supplied web app is a reconstruction and that original macOS function recovery/parity was unverified. This project preserves the supplied web implementation; it makes no claim to recover or validate the original proprietary native app.

Marquee Max was cloned into a separate read-only reference directory at commit `cb88da8ba7fe6e8b95c1cacd3e0631ba9511528f` from https://github.com/ray0189/marquee-max. Its source/document/test inventory included 188 textual files (~1.28 MB). The audit used full-tree inventory/static inspection and focused review of backend setup/security/admin/devices/models/settings/backup/monitor/watch/relay/dependency handling, frontend admin/account flows, deployment and security/backup documentation, and corresponding tests. It did not run the old project's test suite or modify the existing repository. This was a functional/architectural audit, not an independent exhaustive line-by-line security assessment of Marquee Max.

## Findings and reuse decisions

| Input | Finding | New implementation |
|---|---|---|
| Nuvio main.js | Hardcoded private manifest and direct cross-origin addon requests | Remove credential; use authenticated same-origin manifest/resource API |
| Nuvio localStorage | Addons, library and per-title progress stored per browser | One global server configuration; profile-scoped SQLite data and device synchronization |
| Nuvio player.js | Native video playback, timeline/seek, audioTracks where exposed, captions, PiP/fullscreen, manual source drawer | Preserve architecture and visual controls; replace persistence and allow opaque relay URLs |
| Nuvio mechanics.js | Stremio encoding helpers and explicit progress thresholds | Retain pure mechanics and tests; server constructs private upstream paths |
| Nuvio discovery | Sequential catalogue requests and static-addon ownership | Shared manifest, four-row concurrent/lazy loading, server dedup/cache, advertised search/skip support |
| Nuvio navigation | Text spans visually hidden, leaving icon buttons without accessible names | Add aria-labels without changing visual layout |
| Nuvio Rust/Node servers | Static serving only, no access control | Replace with Axum/Tokio embedded asset server and isolated API |
| Marquee setup/security | One-time initialization, secure cookie identity, device revocation, secret encryption | Reimplement in Rust with setup token, Argon2id, SQLite transactions and AES-GCM |
| Marquee admin | Invite links, device lists, account revocation and operational screens | Retain functional workflows; one-use expiring invites and password accounts rather than permanent bearer links |
| Marquee backup | Password-protected portable export, transactional data restoration, reencrypt secrets | Rust portable encrypted snapshot, password reauthentication, atomic restore and session invalidation |
| Marquee monitoring/audit | Active playback/device health and safe structured events | Heartbeats, resource metrics, bounded audit records without credential-bearing text |
| Marquee providers/search/playback | Provider APIs, Redis/PostgreSQL/search services, workers, expanded playback/transcoding stack | Not imported; one generic Stremio manifest and unchanged native browser engine |

No Marquee frontend component, playback engine or provider adapter was copied into Nuvio. The reused elements are workflows and security/data-lifecycle concepts, implemented against the requested smaller stack. Reference-specific admin panels for provider API keys, indexers, quality-ranking, migration and Cloudflare account control are intentionally replaced by the single global manifest and ordinary tunnel deployment instructions.

## Regression and validation approach

The browser tests exercise the integrated supplied frontend against real Rust authentication/state/admin APIs, with deterministic catalogue/media fixtures. Backend integration tests exercise the complete mocked addon-to-resource-to-relay path, configuration persistence/hot swap and security boundaries. Native audio/container/device support and live provider policies cannot be inferred from the source and are explicitly separated in TEST-RESULTS.md.

## 0.3 upgrade audit (8 December 2026)

The existing codebase was extended in place. Marquee Max's actual `AdminApp.tsx`, setup/security/admin routes, device flows and operations/backup screens were rechecked as the organizational reference: sidebar sections, compact tables, invitations, devices and feedback. Its backend/services/player were not imported. The separate local reference checkout remained unmodified.

The NAS was inspected through authenticated read-only SSH: actual container/image/network/volume and x86_64 architecture, original WAL schema, manifest capabilities and representative artwork. The live configuration/key/account state was not replaced. Six sampled upstream JPEG requests succeeded; the fail-fast eight-slot relay and missing image cache/fallback were identified in the deployed source. See ARTWORK-AUDIT.md for the evidence limits.

The user's later instruction added Libmedia to the upgrade. Upstream AVPlayer 1.4.0 APIs, stream/track/time behavior, preload options, dynamic modules, WASM builds and license/build scripts were inspected. The integration uses a native-first adapter and replaceable self-hosted modules rather than AVTranscoder or a backend codec stack. Per-file hashes and source notices are recorded; generated binaries are excluded from the new public source repository. Real software-decoding fixtures are part of the new browser suite.
