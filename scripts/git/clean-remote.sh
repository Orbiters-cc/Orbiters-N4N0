#!/bin/sh
# The remote's branches that hold nothing `main` does not have. Without a word it lists them; `--delete` deletes them.
# A branch pushed to since it was read stays, and so does one an open pull request is about. What has work of its own is
# never deleted here: those older than two weeks are listed, for whoever made them to merge or to delete by name.
set -e
git fetch -q --prune origin
here=$(mktemp -d)
trap 'rm -rf "$here"' EXIT
gh pr list --state open --limit 200 --json headRefName,baseRefName -q '.[]|.headRefName,.baseRefName' >"$here/asked"
echo main >>"$here/asked"
echo HEAD >>"$here/asked"
list() { git for-each-ref refs/remotes/origin "$@" --format='%(refname:lstrip=3) %(objectname) %(committerdate:short)'; }
free() { awk 'NR==FNR{kept[$1]=1;next} !($1 in kept)' "$here/asked" -; }
list --merged=origin/main | free >"$here/merged"
: >"$here/own"
list --no-merged=origin/main | free | while read -r name sha day; do
    if git cherry origin/main "$sha" | grep -q '^+'; then
        echo "$name $sha $day" >>"$here/own"
    else
        echo "$name $sha $day" >>"$here/merged"
    fi
done
echo "Nothing main does not have: $(grep -c . "$here/merged" || true)"
if [ "$1" = --delete ]; then
    # (A few at a time: a command line has an end.)
    awk '{print "--force-with-lease=refs/heads/" $1 ":" $2; print ":refs/heads/" $1}' "$here/merged" | xargs -r -n 200 git push origin
else
    awk '{print "  " $1 "  " $3}' "$here/merged"
fi
old=$(date -d '14 days ago' +%F 2>/dev/null || date -v-14d +%F)
echo "Work of its own, untouched since before $old:"
awk -v old="$old" '$3 < old {print "  " $1 "  " $3}' "$here/own"
