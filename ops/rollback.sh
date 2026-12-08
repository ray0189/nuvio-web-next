#!/bin/sh
# Restores the stopped pre-upgrade database AND its matching image and environment.
set -eu
[ "$(id -u)" = 0 ] || { echo 'Run rollback with sudo/root for the Docker volume copy.' >&2; exit 1; }
backup=${1:?Usage: sudo sh ops/rollback.sh /root/nuvio-web-backups/TIMESTAMP}
[ -f "$backup/COMPLETE" ] && [ -f "$backup/volume/nuvio.db" ] && [ -f "$backup/.env" ] || { echo 'Incomplete snapshot; refusing rollback.' >&2; exit 1; }
volume=$(cat "$backup/volume-name")
[ "$volume" = "${NUVIO_VOLUME:-nuvio-web_nuvio_data}" ] || { echo 'Snapshot volume mismatch' >&2; exit 1; }
container=${NUVIO_CONTAINER:-nuvio-web-nuvio-1}
mount=$(docker volume inspect --format '{{.Mountpoint}}' "$volume")
[ -d "$mount" ] && [ "$mount" != / ] || { echo 'Invalid Docker volume mountpoint' >&2; exit 1; }
actual=$(docker inspect --format '{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}' "$container")
[ "$actual" = "$volume" ] || { echo 'Container volume mismatch' >&2; exit 1; }
docker stop "$container" >/dev/null
# Delete only the three SQLite files being restored. Never remove the volume.
rm -f -- "$mount/nuvio.db" "$mount/nuvio.db-wal" "$mount/nuvio.db-shm"
cp -a "$backup/volume/." "$mount/"
cp -p "$backup/.env" .env
chmod 600 .env
gzip -dc "$backup/image.tar.gz" | docker image load >/dev/null
image=$(cat "$backup/image-tag")
case "$image" in nuvio-web:rollback-*) ;; *) echo 'Invalid snapshot image tag'; exit 1;; esac
printf 'services:\n  nuvio:\n    image: %s\n' "$image" > "$backup/rollback-compose.yaml"
docker compose -f compose.yaml -f "$backup/rollback-compose.yaml" up -d --no-build --no-deps nuvio
printf 'Restored snapshot %s without replacing keys or deleting the volume.\n' "$backup"
