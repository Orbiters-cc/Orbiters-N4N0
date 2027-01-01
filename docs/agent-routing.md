# Which model does what

Every brief begins with the goal (AGENTS.md, section 0): N4N0 is there to remove friction around playing VRChat. No verification and no extra
question, and none proposed.

This table is Enzo's. Agents do not change it; when he changes the routing in a message, the orchestrator updates the
table in the same turn. Last set 2026-12-20, in his words: "it depends on which provider is available, and I would
primarily use opus 5.5 for implementation since I have a lot of credits for it and it's really good for UI. Astra 6.3 is
very smart and good at implementation for non UI stuff but I don't have as much credits." On 2026-12-21 he replaced Opus 5.5: "Switch all opus 5.5 agents to
opus 5.6 now and in the future, don't use opus 5.5 anymore as it's outdated now". Opus 5.5 is no longer used, also for
continuing a thread that was started on it: start a new Opus 5.6 delegate with the old one's notes instead. A batch's
own `REQUEST.md` wins over this table when he names models for that batch.

| Work | Model |
|---|---|
| Orchestration, briefs, picture review, merge and release | Claude Fable 5.2 |
| Implementation, by default and always for anything a person sees (UI, UX, layout, wording) | Claude Opus 5.6 (`claude-opus-5-6`) |
| Implementation that is not UI, where a second strong builder helps (engines, kernels, timing, protocols) | Astra 6.3 (`gpt-6.3-astra`, `reasoningEffort: high`), sparingly: fewer credits. An Opus 5.6 or Fable review before merge (it takes literal shortcuts; never UI or UX work or judgement) |
| Ideation, explorations and studies (performance, memory, build time) | Gemini 4 Neon (Antigravity, `gemini-4-neon`, highest thinking level) and Claude Fable 5.2, each writing its own document |
| Live tests and other subagent work that would otherwise run on Fable (a fork runs on its parent's model: check it first) | Claude Opus 5.6: "equivalent to superior capabilities for much cheaper" (2026-12-21) |
| Reading and summarising large material (transcripts, logs), issue triage | Claude Sonnet 5.5 (Antigravity, `claude-sonnet-5-5`) |

The disk keeper is a scheduled script (`dk-clean`), not an agent.

When a provider is out of usage:

- Never switch a piece of work to another provider or model without his word. Say which model is out and until when, and
  use the freed slot for work that is routed to an available model.
- Gemini: wait up to 3 minutes and restart on Gemini. When its quota is out for longer, its work goes to Opus 5.6
  (owner, 2026-12-21, with Gemini out until about 12-23 13:25: "use opus 5.6 to replace neon 4"; read by the
  orchestrator as covering Gemini 4 Neon's work while it is out).
- Astra out: its non-UI work goes to Opus 5.6 (the default builder), and the report says so.
- Fable's weekly limit is tight: wind Fable agents down to a tested head rather than starting new ones.

Say in the report which model did the work when it was not the one in the table. A model he names that this computer
does not offer is not replaced silently: say so and ask.

Delegates run with `runtimeMode: full-access` so they do not stall on approvals. At most two agents build at once
(2026-12-16). The orchestrator's reading, told to him and not yet confirmed by him: ideation and research agents are
not counted, and neither is an agent while it holds the VR sandbox.
