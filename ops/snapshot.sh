#!/bin/sh
# Run on the NAS in /root/nuvio-web before replacing the running image.
set -eu
umask 077
container=${NUVIO_CONTAINER:-nuvio-web-nuvio-1}
volume=${NUVIO_VOLUME:-nuvio-web_nuvio_data}
case "$container:$volume" in *[!a-zA-Z0-9_.:-]*) echo 'Invalid container/volume name' >&2; exit 1;; esac
[ -f .env ] || { echo 'Run this script from the deployment directory containing .env' >&2; exit 1; }
actual=$(docker inspect --format '{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}' "$container")
[ "$actual" = "$volume" ] || { echo 'Persistent volume does not match expected deployment; aborting.' >&2; exit 1; }
stamp=$(date -u +%Y%m%dT%H%M%SZ)
backup="${NUVIO_BACKUP_DIR:-/root/nuvio-web-backups}/$stamp"
mkdir -p "$backup/volume"
cp -p .env "$backup/.env"
docker inspect "$container" > "$backup/container.json"
image=$(docker inspect --format '{{.Image}}' "$container")
rollback="nuvio-web:rollback-$stamp"
docker tag "$image" "$rollback"
printf '%s\n' "$rollback" > "$backup/image-tag"
printf '%s\n' "$volume" > "$backup/volume-name"
docker image save -o "$backup/image.tar" "$rollback"
gzip "$backup/image.tar"
docker stop "$container" >/dev/null
trap 'docker start "$container" >/dev/null' EXIT HUP INT TERM
docker cp -a "$container:/data/." "$backup/volume/"
# A stopped complete SQLite directory copy includes any WAL, not just the .db file.
printf '%s\n' 'complete' > "$backup/COMPLETE"
printf '%s\n' "$backup"
