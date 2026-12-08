#!/bin/sh
set -eu
[ -f .env ] || { echo 'Existing .env is required; do not generate replacement keys.' >&2; exit 1; }
backup=$(sh ops/snapshot.sh)
printf 'Saved rollback snapshot: %s\n' "$backup"
python3 - <<'PY'
from pathlib import Path
p=Path('.env');s=p.read_text()
keys={line.split('=',1)[0].strip() for line in s.splitlines() if '=' in line and not line.lstrip().startswith('#')}
if not {'NUVIO_MASTER_KEY','NUVIO_SETUP_TOKEN','PUBLIC_ORIGIN'}<=keys:raise SystemExit('Existing required environment keys missing; refusing to regenerate them.')
if 'ADMIN_ORIGIN' not in keys:
 p.write_text(s.rstrip()+'\nADMIN_ORIGIN=https://admin-test.raystro.win\n')
p.chmod(0o600)
PY
docker compose build --build-arg BUILD_JOBS=1 nuvio
# Legacy/root images can leave a root-owned data directory. The new runtime is UID 10001.
volume=${NUVIO_VOLUME:-nuvio-web_nuvio_data}
[ "$volume" = nuvio-web_nuvio_data ] || { echo 'Unexpected data volume'; exit 1; }
mount=$(docker volume inspect --format '{{.Mountpoint}}' "$volume")
[ -d "$mount" ] && [ "$mount" != / ] || exit 1
docker stop "${NUVIO_CONTAINER:-nuvio-web-nuvio-1}" >/dev/null
chown -R 10001:10001 "$mount"
docker compose up -d --no-deps nuvio
docker compose ps
printf 'Verify both hostnames. If verification fails: sudo sh ops/rollback.sh %s\n' "$backup"
