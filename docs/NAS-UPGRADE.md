# Existing homeio NAS: upgrade and rollback

Target verified read-only on 8 December 2026: Ubuntu `homeio`, x86_64, project `/root/nuvio-web`, container `nuvio-web-nuvio-1`, image `nuvio-web-nuvio`, network `nuvio-web_default`, persistent volume `nuvio-web_nuvio_data`. Both hostnames already use the existing tunnel to `http://nuvio:3000`. No additional runtime service or tunnel is needed.

The inspected database is the original unversioned/WAL schema. It contains one account and two profiles. `PUBLIC_ORIGIN` is already `https://test.raystro.win`; `ADMIN_ORIGIN` was not set. The final 0.3 image was subsequently deployed after a complete rollback snapshot and passed public-host/data preservation checks. Keys and tunnel configuration were preserved.

## Preserve the deployment

Do **not** regenerate the master key or setup token, run `docker compose down -v`, remove the volume, start with a new data volume, or overwrite `.env` with the example. Existing account password hashes, profile JSON, watchlists, progress and encrypted global manifest stay in place. Save a full database snapshot before starting the new image.

Obtain the new source separately, for example:

```sh
sudo -i
git clone https://github.com/ray0189/nuvio-web-next.git /root/nuvio-web-next-source
cd /root/nuvio-web
# Run the new snapshot helper against the OLD running deployment before replacing its source.
sh /root/nuvio-web-next-source/ops/snapshot.sh
```

The helper validates the attached volume, saves `.env`, image tag/image archive and container metadata, stops Nuvio briefly, copies the entire SQLite directory with archive ownership preservation, and restarts the old container. It prints a protected snapshot directory under `/root/nuvio-web-backups/`. The root requirement preserves UID 10001 file ownership. Keep enough disk space for the database and compressed image snapshot.

Overlay only tracked source from the separate checkout; it contains no `.env` or live data:

```sh
git -C /root/nuvio-web-next-source archive HEAD | tar -x -C /root/nuvio-web
cd /root/nuvio-web
sh ops/upgrade.sh
```

`upgrade.sh` takes another safety snapshot, appends `ADMIN_ORIGIN=https://admin-test.raystro.win` only if absent, preserves all other environment entries, builds with `BUILD_JOBS=1`, and recreates only the Nuvio service. The old Git checkout/remotes are not force-switched; use the separate public source checkout for future tracked source updates. This avoids overwriting uncommitted live checkout changes or `.env`.

The source archive also works: extract the new source into a separate directory first, run its snapshot helper from the old deployment directory, then overlay its source (excluding any local generated `.env`, data, Git, target or node_modules directories). Keep deployment secrets out of source archives.

## Migration and first sign-in

At startup, after validating the two origins and existing master key, a SQLite writer transaction runs `migrations/002_admin_sites.sql` once. It adds session scope (existing sessions become viewer scope), invitation lifecycle/encrypted-token columns, indexes, and `user_version=2`. It does not drop account/profile/configuration tables or reencrypt existing settings. A second startup is idempotent. A newer unsupported schema is refused.

Existing viewer sessions keep working. Administrators must sign in on the admin hostname to receive a separate admin-scoped cookie; the password is unchanged. All existing users inherit the same global manifest. Old unused invite URLs still redeem once; their plaintext tokens were never recoverable from the old hashed storage, so they cannot be redisplayed until an administrator issues a replacement.

## Verify before opening to viewers

```sh
cd /root/nuvio-web
docker compose ps
docker compose logs --tail=30 nuvio
curl -fsS -H 'Host: test.raystro.win' http://127.0.0.1:3000/api/health
curl -fsS -H 'Host: admin-test.raystro.win' http://127.0.0.1:3000/api/health
# Must be 404, even if an admin cookie is supplied:
curl -o /dev/null -sS -w '%{http_code}\n' -H 'Host: test.raystro.win' http://127.0.0.1:3000/api/admin/users
```

Sign in at both public hostnames. Check existing profiles, watchlist/progress, a catalogue and its posters, collection browsing, a viewer invitation, personal settings and a known authorized source. Change/test the manifest only when intended. Confirm the tunnel preserves the original Host header. Do not configure it to replace both hostnames with `Host: nuvio`; unknown authorities are intentionally rejected.

The image fetches checksum-pinned decoder assets during build, so build-time HTTPS access to npm and raw.githubusercontent.com is required. Codec assets reside on disk and download to clients only when needed. NAS build memory is controlled with one Rust job; if the NAS lacks free build memory, build for `linux/amd64` elsewhere and transfer the image. The final x86 NAS image was also built/executed and passed deployment health/host/data checks; the full automated browser/rollback suites ran locally.

## Roll back as a matching image/database pair

```sh
cd /root/nuvio-web
sudo sh ops/rollback.sh /root/nuvio-web-backups/TIMESTAMP
```

The script validates the snapshot/volume/container, stops Nuvio, removes only the SQLite files being replaced, restores the complete stopped snapshot with its ownership, restores the original `.env`, loads the saved image and starts it using a Compose image override. The named volume itself is never deleted. There is no destructive in-place down migration. The old 0.2 binary uses positional session inserts and must **not** be run against the migrated database without restoring the matching snapshot.

After rollback verify old account/profile state. Changes made after the snapshot are lost, as with any full snapshot restoration. Keep the snapshot intact until the new deployment and representative physical-device playback have been verified.
