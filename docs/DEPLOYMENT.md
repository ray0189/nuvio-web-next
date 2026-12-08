# Deployment receipt — 8 December 2026

Nuvio Web Next 0.3 is deployed on the existing NAS using the original persistent volume and Docker network/tunnel. Existing encryption/setup keys, account password hashes, profile data and encrypted manifest were verified unchanged after the additive migration. The admin and viewer websites serve distinct entry points.

- Administration: https://admin-test.raystro.win
- Streaming: https://test.raystro.win
- Existing administrator credentials are unchanged; sign in on the administrator hostname to obtain its separate scoped cookie. Refresh existing browser pages to load the new frontend.
- A stopped full data/environment/image rollback snapshot and the protected build/verification logs remain on the NAS. `/root/nuvio-next-rollback-path` records the exact rollback directory. Follow NAS-UPGRADE.md for rollback; never run the old binary on the migrated database alone.

See `test-results/nas-deployment.json` and TEST-RESULTS.md for verification scope and resource samples. Live provider video and physical-device HDR/hardware/audio behavior are not certified by the deployment health check.
