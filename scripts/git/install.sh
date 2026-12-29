#!/bin/sh
# Puts this folder's hooks into the repository, for all of its worktrees.
set -e
to=$(git rev-parse --git-common-dir)/hooks
mkdir -p "$to"
if [ -e "$to/pre-push" ] && ! cmp -s "$(dirname "$0")/pre-push" "$to/pre-push" && ! grep -q "Private code never goes" "$to/pre-push"; then
    echo "$to/pre-push is another hook: join them by hand." >&2
    exit 1
fi
cp "$(dirname "$0")/pre-push" "$to/pre-push"
chmod +x "$to/pre-push"
echo "installed: $to/pre-push"
