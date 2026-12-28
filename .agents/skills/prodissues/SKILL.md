---
name: prodissues
description: >-
  Review every unresolved issue report collected in Orbiters' production (admin > Issues),
  triage them, resolve confirmed non-bugs/expected/fixed reports with exact IDs, and work on
  fixes until every fixable issue is resolved. Activate when the user invokes /prodissues or
  asks for a production issues triage and fix cycle.
---

# /prodissues: full production issues triage & fix cycle

Goal: issues never accumulate in production (`orbiters.cc/admin?tab=issues`). A cycle ends with every unresolved report either **resolved with a stated reason** or **fixed, released, and marked resolved**, and with earlier cycle fixes checked against new arrivals.

Optional arguments after `/prodissues` narrow the cycle (e.g. a tool name, `triage only`, `no fixes`); without arguments, run the full cycle to completion without pausing for intermediate confirmations.

Helper scripts live beside this file (`export.sh`, `group.py`, `apply.sh`).
Work folder for each cycle: `C:\Users\Enzo\.orbiters-build\prodissues\<yyyy-mm-dd-hhmm>\`, on the Mac `~/.orbiters-build/prodissues/<yyyy-mm-dd-hhmm>` (create it; check the previous cycle's `findings*.md` and `watch.md` first).

## 1. Export (read only)
Run from Git Bash:
```bash
bash <skill-dir>/export.sh <work-folder>
python -I <skill-dir>/group.py <work-folder>
```
Reads `"Issues"` over `ssh orbiters` (`postgres-prod`, SELECT only). If SSH fails, report the error and stop; never guess from stale exports.
Outputs: `raw.jsonl`, `export-time.txt`, `trend.txt` (7-day breakdown), `groups.json`, `rows.json`.

## 2. Triage (one verdict per group)
Check the previous cycle's `findings*.md` and `watch.md` first so known groups get consistent verdicts and previously shipped fixes are verified against new arrivals.
With > 30 groups, delegate read-only triage to subagents (follow `docs/agent-routing.md`, e.g. Gemini 4 Neon); with <= 30 groups, triage directly.

Verdicts:
- **`resolve`** with category:
  - `not-ours` (Unity, VRChat SDK, third-party packages)
  - `expected` (outcome event, offline, user-cancelled, handled)
  - `fixed` (name the shipped version; ONLY when no report comes from that version or later)
  - `stale` (retired tool/version, quiet 60+ days)
- **`investigate`**: ours AND (still arriving from a current version, OR multiple users, OR FATAL/crash/data loss/install/update/upload failure, OR a clear bug even if rare). When in doubt, `investigate`.
- If a group whose fix shipped in `watch.md` still arrives from the fix version or later, the fix failed — mark `investigate` and call it out.

Codebases:
- Desktop (`N4N0`): `H:\metaverse\ORBITERS\Orbiters-N4N0`
- Unity packages (`MCB`/`UltiPaw`, `My Avatar`, `ReFit`, `Toolkit`): GitHub org `Orbiters-cc`
- Server: `H:\metaverse\ORBITERS\server`

## 3. Resolve confirmed `resolve` groups in production
Write `<work-folder>/apply-ok.sql`:
```sql
begin;
update "Issues"
set resolved = true,
    "resolvedAt" = now(),
    "updatedAt" = now(),
    notes = concat_ws(E'\n', nullif(notes, ''), 'Triage <yyyy-mm-dd> <category>: <plain reason>')
where not resolved and id in (<exact integer ids from groups.json>);
-- ...one statement per cause...
select count(*) from "Issues" where not resolved;
commit;
```
Rules:
- Exact integer IDs only (never a message `LIKE`/regex pattern so new arrivals are never swept).
- Verify statement counts match `groups.json`, then apply via:
  `bash <skill-dir>/apply.sh <work-folder>/apply-ok.sql`
- Never put user paths, device names, or user/account IDs in `notes`, commits, or reports.

## 4. Fix every `investigate` cause until resolved
Turn each actionable cause into a fix task following the repo's `AGENTS.md` (isolated worktree, focused + i18n + cross-platform tests, screenshots/Unity EditMode tests, release):
- Desktop (`N4N0`): ship via nightly release gate (`release-gated-fast2.sh`)
- Unity packages (`MyAvatar`, `MyCustomBase`, `Toolkit`, `ReFit`): test in Unity `2022.3.22f1` EditMode (scratch on `C:`, delete `Library/` after), push to `master` + tag/release via GitHub Actions
- Server: test + `npm run release`
- A report saying only "an error" with no cause is itself a bug: fix the tool to send the real cause.
- Items needing owner decision (e.g. Windows code signing `os 4551`, product tradeoffs): leave open and list in the final questions.

Once each fix is released:
1. Write `<work-folder>/apply-fixed-<stream>.sql` using exact IDs and note `fixed in <tool> <version>`, apply via `apply.sh`.
2. Record the group key + fix version in `<work-folder>/watch.md`.

## 5. Report
Start with 3 lines: how many were unresolved, how many are resolved now, and how many remain open (and why).
Then include:
- A table of `investigate` causes (tool, plain-word summary, report & user counts, state: `fixed in <version>` / `in progress` / `needs decision`).
- Highlights from the 7-day trend (`trend.txt`).
- Exact unresolved count read back from production at the end.
- Any yes/no questions with recommendations at the bottom.
