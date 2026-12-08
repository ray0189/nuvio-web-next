# Native-first Libmedia playback

The existing Nuvio interface still owns controls, source selection, timeline, settings, resume/progress and playback heartbeats. A media adapter integrates Libmedia AVPlayer 1.4.0 without replacing the backend or introducing server decoding.

## Selection and behavior

1. Try native HTML5 playback. Native-compatible media does not download AVPlayer or WASM.
2. On unsupported source/codec or native decode failure, retain the same URL and position and lazy-load the self-hosted AVPlayer library. Network failures are reported; they do not trigger source switching.
3. AVPlayer is configured with WebCodecs and hardware preference enabled. Upstream AVPlayer may try its browser software WebCodecs decoder before requesting a codec-specific WASM module. Hardware execution is a browser decision, not guaranteed by an option.
4. Required WASM codecs/resampling/stretch assets load on demand. One active player and a five-second preload preference limit avoidable work. There is no server FFmpeg, transcoder, automatic source/quality change or automatic direct-to-relay conversion.

The adapter maps native/AVPlayer time units, play/pause, seek, speed, volume, ended/error states, audio streams and subtitle streams. Existing progress thresholds are preserved. External subtitles are loaded independently; failures are reported in adapter diagnostics and do not abort the video. Relayed UTF-8 SRT/VTT is normalized with a complete final cue delimiter. Profile preferences select supported audio/subtitle language equivalents. Source changes are always explicit user actions.

Fullscreen uses the existing overlay/browser API. Native PiP is used for HTML video; supported canvas renderers can supply a capture stream for PiP while audio continues through the player. Unsupported PiP/fullscreen cases display feedback. These system window features still need physical-device testing.

## Direct playback and privacy

Only administrator-verified safe origins return direct video URLs. Streams requiring server-only addon headers use relay regardless of allowlist. Direct AVPlayer fetching requires provider CORS and byte ranges. The app does not expose long-lived keys to bypass CORS, disable SSRF, proxy arbitrary client URLs, or downgrade to a lower-quality source. An origin allowlist is an operator assertion about emitted URLs and their redirects; it cannot identify every arbitrary provider credential. Leave it empty when URLs contain private account information.

CSP permits self-hosted scripts, locally generated blob workers/worklets and WebAssembly compilation (`wasm-unsafe-eval`). General JavaScript `unsafe-eval` and inline scripts remain disabled. Cross-origin isolation/COEP is not forced because it would restrict native direct media from non-CORP providers. Shared-memory threading is disabled when the page is not cross-origin isolated; non-shared worker/decoder paths remain available.

## Runtime dependencies

`third_party/libmedia/manifest.json` pins 145 individual assets and source commit `b0f4c88bc48070e92c322704dd02a3436541dca8` (upstream tag v1.4.0). `npm run vendor` fetches the npm AVPlayer UMD package and decoder assets from the pinned upstream source, checks every file SHA-256, and writes generated `vendor/libmedia/`. Docker performs the same step in a build-only Node stage. The application runtime contains Rust, CA certificates and independently replaceable static playback files, not Node/npm or a compiler.

Prebuilt third-party runtime files are excluded from the public source repository/ZIP. License texts and notices are included. Libmedia framework is LGPL-3.0-or-later; upstream FFmpeg decoder scripts also use GPL/version-3 flags. The exact C/compiler provenance of upstream prebuilt modules is not independently certified here. Review corresponding-source obligations before redistributing built codec modules/images; no blanket LGPL-only or legal-compliance certification is claimed. `ops/fetch-libmedia-source.sh` obtains the pinned framework source and its recorded submodules for inspection/rebuilding.

## Verified vs unverified

Automated tests exercise original H.264/AAC MP4 native playback and real MPEG-2/AC3 Matroska fallback, rendered audio/video frames, external subtitles, timeline progression, pause/seek/speed, short-fixture A/V clock alignment and cleanup across Chromium, Firefox and WebKit. Browser-context emulation also covers the viewer/admin mobile layout.

Physical iPhone/iPad/Android, branded Safari/Brave, every codec/container combination, HDR metadata/output, Dolby Vision, passthrough/surround routing, multi-hour playback, hardware acceleration and thermal/battery behavior are not certified. Native audio-track APIs vary by browser. Very high-resolution software decoding can consume substantial client CPU/RAM without any source quality downgrade. Provider CORS, ranges, IP affinity, cookies, DRM and account limits can make otherwise supported media unavailable. DRM/proprietary provider login and torrent-only streams are not implemented.
