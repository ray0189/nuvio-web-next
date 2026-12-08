# Artwork and live NAS investigation — 8 December 2026

Read-only SSH inspection confirmed the deployed Nuvio container, image, named volume, working directory and network. Existing keys/configuration were not changed. The database uses WAL and the original unversioned schema. Recent application logs contained startup lines and no diagnostic error lines; the old application did not log individual failed image requests.

The configured manifest advertises movie, series, anime, tv, events and collections types; resources are stream, catalog and meta, with 14 catalogues. Three representative collection catalogue requests returned 56, 67 and 0 metadata entries. The populated collection catalogues contain entries whose actual media type is **movie**. Six sampled poster URLs were absolute HTTPS URLs and returned HTTP 200, JPEG Content-Type, valid JPEG signatures and approximately 47–124 KiB bodies. No private manifest URL, account token, raw catalogue ID, title list or encryption key was recorded in this report.

## Confirmed defects in the deployed source

The image relay shares an eight-slot upstream semaphore with browsing/media and calls `try_acquire_owned`. A burst beyond available slots immediately returns 429; posters have no retry/fallback. This is a concrete request-handling defect and a likely contributor to the reported pattern of some posters loading while most fail. The healthy upstream samples rule out blanket failure of the tested poster origins. Authenticated live browser request traces were not obtained, so this report does not claim that every broken deployed poster was definitively a 429.

Additional confirmed code limitations were strict absolute-HTTPS-only media URL parsing, reliance on a short Content-Type allowlist without raster signature handling, no bounded image cache/deduplication, and no error artwork. The sampled live posters did not exhibit relative/HTTP/generic MIME failures; those cases are covered as compatibility regressions rather than claimed as the live root cause.

Catalogue outer type and item type are distinct. Filtering Movies solely by catalogue type would incorrectly omit movies from the observed `collections` catalogues. Collection entries and standalone collection metadata also need separate navigation handling.

## Implemented handling

Image requests now queue for bounded slots, deduplicate concurrent fills and use an 8 MiB weighted cache with a 10-minute TTL. Response bodies are capped at 4 MiB and validated as JPEG/PNG/WebP/GIF/AVIF by raster signature. Relative URLs resolve against the resource URL. HTTP image declarations are upgraded to HTTPS; the server does not fetch insecure HTTP or private/link-local addresses to make a picture work. All DNS answers and redirect destinations retain public-address policy checks. SVG/HTML/non-raster responses remain blocked.

The viewer reserves poster dimensions, lazy loads images and substitutes styled fallback artwork on error. Rows load lazily with bounded concurrency and title batches. Movies/TV browsing includes matching entries inside collection-typed catalogues. The Collections page lists available collection catalogues, with refresh/back-compatible catalogue URLs; collection metadata can expose typed child items.

Automated coverage includes relative/encoded paths, HTTPS policy/private address rejection, generic-MIME raster bodies, a 32-request image burst with caching, custom collection navigation and browser artwork fallbacks. The final image was deployed and host/data preservation checks passed. Authenticated post-upgrade visual inspection and physical-device/live-video checks remain operator validation items.
