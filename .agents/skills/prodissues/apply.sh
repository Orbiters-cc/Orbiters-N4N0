#!/usr/bin/env bash
# Apply a reviewed SQL file against Orbiters' production Postgres container (exact-ID triage updates only).
# Usage: apply.sh <sql-file>
set -euo pipefail
SQL_FILE=${1:?sql file path}
[[ -f "$SQL_FILE" ]] || { echo "SQL file not found: $SQL_FILE" >&2; exit 1; }
# A Mac has no `timeout`: Homebrew's `gtimeout`, else perl's alarm, which outlives the exec.
within() {
  if command -v timeout >/dev/null; then timeout "$@"
  elif command -v gtimeout >/dev/null; then gtimeout "$@"
  else perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; fi
}
within 300 ssh -o BatchMode=yes orbiters 'docker exec -i postgres-prod sh -c "psql -v ON_ERROR_STOP=1 -U \$POSTGRES_USER -d \$POSTGRES_DB"' < "$SQL_FILE"
