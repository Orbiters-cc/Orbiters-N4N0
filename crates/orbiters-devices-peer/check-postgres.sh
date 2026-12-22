#!/bin/sh
# Usage as for check.py. Only the container created here is stopped.
set -eu
export POSTGRES_PASSWORD="$(openssl rand -hex 32)"
container=$(docker run --rm --detach --publish 127.0.0.1::5432 --env POSTGRES_PASSWORD \
    --env POSTGRES_DB=n4n0_device_check --tmpfs /var/lib/postgresql/data postgres:17)
trap 'docker stop --time 2 "$container" >/dev/null' EXIT
for i in $(seq 1 60); do
    if docker exec "$container" pg_isready -h 127.0.0.1 -U postgres -d n4n0_device_check >/dev/null; then break; fi
    sleep 1
done
export N4N0_TEST_POSTGRES_PORT="$(docker port "$container" 5432/tcp | cut -d: -f2)"
test -n "$N4N0_TEST_POSTGRES_PORT"
export N4N0_TEST_POSTGRES_PASSWORD="$POSTGRES_PASSWORD"
unset POSTGRES_PASSWORD
python3 "$(dirname "$0")/check.py" "$@"
