#!/usr/bin/env bash
# Read-only export of Orbiters' production issue reports. usage: export.sh <output folder>
# Writes raw.jsonl (every unresolved report, one JSON object per line), trend.txt (last 7 days by tool/version/state),
# export-time.txt (UTC time of the export: use it as the upper bound in any later UPDATE).
set -u
OUT=${1:?output folder}
mkdir -p "$OUT"
q() { timeout 300 ssh -o BatchMode=yes orbiters 'docker exec -i postgres-prod sh -c "psql -U \$POSTGRES_USER -d \$POSTGRES_DB -At"'; }
echo "select to_char(now() at time zone 'utc','YYYY-MM-DD HH24:MI:SS');" | q > "$OUT/export-time.txt" || { echo "EXPORT FAILED: cannot reach production (ssh orbiters)"; exit 1; }
cat <<'SQL' | q > "$OUT/raw.jsonl" || { echo "EXPORT FAILED"; exit 1; }
select json_build_object('id',id,'tool',tool,'sev',severity,'kind',kind,'etype',coalesce("errorType",''),
 'message',message,'stack',"stackTrace",'url',url,'uid',"userId",'bi',"browserInfo",'session',session,
 'notes',notes,'pinned',pinned,'at',to_char("createdAt" at time zone 'utc','YYYY-MM-DD"T"HH24:MI:SS'))
from "Issues" where not resolved order by "createdAt";
SQL
cat <<'SQL' | q > "$OUT/trend.txt"
select tool||' | '||coalesce("browserInfo"->>'toolVersion','?')||' | '||case when resolved then 'resolved' else 'open' end||' | '||count(*)
from "Issues" where "createdAt" > now() - interval '7 days' group by 1 order by 1;
SQL
echo "EXPORTED $(grep -c '^{' "$OUT/raw.jsonl") unresolved reports at $(cat "$OUT/export-time.txt") UTC -> $OUT"
