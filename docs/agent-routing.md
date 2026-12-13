# Which model does what

This table is Enzo's. Agents do not change it; when he changes the routing in a message, the orchestrator updates the
table in the same turn. Last set 2026-12-12 (Astra 6.3 for adversarial review of backend and logic).

| Work | Model |
|---|---|
| Orchestration, design, briefs, picture review, merge and release | Claude Fable 5.2 |
| Implementation, verification, live tests, deep investigations | Claude Opus 5.5 |
| Explorations and studies he asks Gemini for (performance, memory, build time) | Gemini 4 Neon, highest thinking level |
| Adversarial thinking: attacking and challenging backend and logic before merge (never UI or UX work or judgement) | Astra 6.3 (Codex, `gpt-6.3-astra`) |
| Reading and summarising large material (transcripts, logs), issue triage | Claude Sonnet 5.5 |

Fallback when a provider is out of usage, without a message to him:

- Gemini: wait up to 3 minutes and restart on Gemini; do not switch provider.
- Opus 5.5: wait for the reset if it is under an hour away; otherwise Gemini 4 Neon for implementation, with an Opus or
  Fable review before merge.
- Fable's weekly limit is tight: wind Fable agents down to a tested head rather than starting new ones.

Say in the report which model did the work when it was not the one in the table. A model he names that this computer
does not offer (for example "Gemini 6 Neon") is replaced by the nearest one offered, and the report says so.

Delegates run with `runtimeMode: full-access` so they do not stall on approvals.
