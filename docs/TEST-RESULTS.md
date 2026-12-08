# 0.3 verification — 8 December 2026

- Rust integration/security/migration suite: **22 passed, 0 failed**.
- Frontend mechanics suite: **4 passed, 0 failed**.
- Browser UI: Chromium, Firefox, WebKit and mobile WebKit layout passed. Coverage includes separate websites/login, profiles, artwork fallbacks, title refresh, watchlists, native playback/subtitles/seeking, resume, collections/episodes, search refresh, preferences, administrator tables and user create/delete confirmation/cancel.
- Real Libmedia MPEG-2/AC3 Matroska fallback passed in Chromium/Firefox/WebKit, including actual decoded/rendered audio/video frames, external subtitles, A/V clock progression, seek/speed, unchanged source identity and cleanup. Expanded Nuvio-overlay controls are included in the final browser suite. See raw results for the exact final run.
- Isolated Docker 0.2 -> 0.3 -> full snapshot rollback passed using the same persistent volume/master key. Legacy accounts, viewer session, progress/watchlists/preferences and old invitation redemption were preserved. A 2-vCPU/512-MiB container handled 240 authenticated reads at concurrency 16; raw measurements are included.
- Rust advisory scan and npm tooling audit reported no known vulnerabilities. Vendored upstream codec provenance is not a separate security/licensing audit.

Final production image rebuild and NAS deployment checks are being recorded separately. Live NAS read-only investigation and limitations are documented in ARTWORK-AUDIT.md and KNOWN-LIMITATIONS.md. No physical-device HDR/hardware-decoder certification is claimed.
