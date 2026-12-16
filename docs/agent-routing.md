# Which model does what

This table is Enzo's. Agents do not change it; when he changes the routing in a message, the orchestrator updates the
table in the same turn. Last set 2026-12-16 (switch subagents from Astra 6.3 to Gemini 4 Neon; disk keeper on Sonnet 5.5
in Antigravity).

| Work | Model |
|---|---|
| Orchestration, design, briefs, picture review, merge and release | Claude Fable 5.2 (Gemini 4 Neon when Claude limit is hit) |
| Implementation, verification, live tests, deep investigations, batch subagents | Gemini 4 Neon (Antigravity, `gemini-4-neon`, `thought_level: high`) — replaced Astra 6.3 on 2026-12-16 |
| Explorations and studies he asks Gemini for (performance, memory, build time) | Gemini 4 Neon, highest thinking level |
| Adversarial thinking: attacking and challenging backend and logic before merge (never UI or UX work or judgement) | Gemini 4 Neon (Antigravity, `gemini-4-neon`, `thought_level: high`) — replaced Astra 6.3 on 2026-12-16 |
| Reading and summarising large material (transcripts, logs), issue triage, disk keeper | Claude Sonnet 5.5 (Antigravity, `claude-sonnet-5-5`) |

Fallback when a provider is out of usage, without a message to him:

- Gemini: wait up to 3 minutes and restart on Gemini; do not switch provider.
- Opus 5.5: wait for the reset if it is under an hour away; otherwise Gemini 4 Neon for implementation, with an Opus or
  Fable review before merge.
- Fable's weekly limit is tight: wind Fable agents down to a tested head rather than starting new ones.

Say in the report which model did the work when it was not the one in the table. A model he names that this computer
does not offer (for example "Gemini 6 Neon") is replaced by the nearest one offered, and the report says so.

Delegates run with `runtimeMode: full-access` so they do not stall on approvals.
