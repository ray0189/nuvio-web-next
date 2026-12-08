# Verified 0.3 results — 8 December 2026

## Automated backend/frontend

- `cargo test --locked`: **22 passed, 0 failed**. Includes legacy migration preservation/idempotence, host/session/CSRF separation, account/profile isolation, invitation lifecycle and promotion revocation, reset/revocation, global manifest updates, caching/deduplication, raster artwork bursts, SSRF address/URL policy, encrypted backup/restore and concurrent administrator invariants.
- `cargo clippy --locked --all-targets -- -D warnings`: pass. Rust formatting applied.
- `npm test`: **4 passed, 0 failed** for retained mechanics and credential/storage regression checks.
- Rust advisory scan: **0 known vulnerabilities**, no suppressions. npm tooling audit: **0 vulnerabilities**. This does not audit every upstream prebuilt codec.

## Browser and actual decoding

**7/7 runs passed:** Chromium, Firefox, WebKit, mobile WebKit layout, plus real MPEG-2/AC3 Matroska compatibility decoding in Chromium/Firefox/WebKit. Browser suite uses real backend authentication/state/admin endpoints with deterministic discovery/media fixtures.

UI coverage: separate admin/viewer entry points and sign-in, profile picker, image fallback, title deep-link refresh, watchlist/native H.264-AAC playback/subtitles/seeking, server resume, collections/episodes, search refresh, personal preferences, compact admin tables and actual user creation/deletion including cancellation and confirmation.

Decoder checks use the actual pinned AVPlayer and WASM files, not a mock engine: rendered audio/video frames, external subtitles, pause/seek/speed, unchanged source URL and disposal of AVPlayer instances. The second stage also opens Nuvio's actual cinema UI with that Matroska source, checks audio/subtitle selectors and closes it cleanly. Sampled A/V clock differences in the short fixtures were **28–256 ms**; this is not a long-duration synchronization guarantee. Synthetic MP4/MKV clips are generated test patterns and tones.

Raw JSON and screenshots are in `test-results/`. Expected unsupported-WebCodecs warnings precede successful WASM fallback. Native source quality is not changed by a source-selection algorithm. Physical-device HDR/hardware acceleration/PiP/audio routing and every codec are not certified.

## Docker upgrade, persistence and rollback

Isolated Linux arm64 tests passed a **real 0.2 image -> 0.3 -> restored 0.2 snapshot** lifecycle on the same named test volume/master key. Legacy credentials, session, profiles, watchlist/progress/preferences, old invitation redemption, cross-host restrictions and restart persistence were verified. Tests ran with **2 vCPUs and 512 MiB** memory, non-root UID 10001 and a read-only root.

**240 authenticated requests at concurrency 16:** 0.135 s (~1778.6 requests/s) on the local Docker host. Old warm-idle memory: **27.12MiB / 512MiB**; new warm idle: **22.3MiB / 512MiB**; after the read workload: **23.75MiB / 512MiB**. These are short control-plane samples, not streaming capacity or peak memory measurements. Argon2 warm allocations and Docker accounting make them different from cold-idle NAS observations. Fresh 0.3 container startup/restart checks also passed.

Docker's cold dependency stage fetched and checksum-verified **145 pinned Libmedia files**. The source repository/ZIP excludes generated third-party binaries; builds fetch them reproducibly. No native server codec/transcoding service was added.

## Actual NAS deployment

The x86_64 NAS built the image with **one Rust build job** and deployed it using the existing application service, named volume and tunnel/network. A complete stopped database/environment/image snapshot was saved before replacement. Verification reported preserved master/setup keys, original password hashes, existing manifest ciphertext and profile data, with schema version 2. Both public websites returned their distinct entry points, health returned 200, viewer administration routes/assets returned 404, and the admin hostname refused the viewer entry asset. Self-hosted AVPlayer assets returned 200. Actual post-deployment resource sample: **2.066MiB / 1.5GiB; CPU 0.01%**.

The protected NAS verification receipt is summarized in `test-results/nas-deployment.json`. No plaintext keys/passwords/private manifest URLs are included. Live provider video streams and physical devices were not played as part of the automatic deployment check; representative live catalogue/poster requests were tested separately in ARTWORK-AUDIT.md. See KNOWN-LIMITATIONS.md.
