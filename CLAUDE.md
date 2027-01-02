**The sole and main goal of N4N0 is to remove friction around playing VRChat** (owner, 2027-01-01; AGENTS.md, section 0): no verification,
no proof, no extra question, and none proposed again.

**LINKING A VRCHAT ACCOUNT TO AN ORBITERS ACCOUNT IS AUTOMATIC: ZERO USER INTERACTION, NO "YES" BUTTON, NO QUESTION, EVER, UNLESS THE OWNER
EXPLICITLY ASKS FOR ONE** (owner, 2027-01-02; AGENTS.md, section 0).

Read AGENTS.md in the root of this repository before working here; where this file and AGENTS.md differ, AGENTS.md
is right. Above all: every change to Orbiters - N4N0 that Enzo is to try ends as a release he can install, a nightly
through the gated script (AGENTS.md, section 3), posted at https://github.com/Orbiters-cc/Orbiters-N4N0/releases.
`cargo xtask release --dev` only puts a build on this computer's development feed.

- Project duplication must produce a usable independent copy, including installed dependencies and their exact
  versions, without asking whether dependencies should be included. Preserve working packages even when their
  repositories are unavailable; do not unnecessarily re-resolve or upgrade them. Audit local package references
  and links so the copy does not silently lose required files. Library is a regenerable cache, not a dependency.
- A retained project must be visible and actionable in the project gallery, including after restoration errors.
  Register completed copies before fallible restoration, refresh the gallery on failure, and report the exact
  destination and remaining problem. Never claim a copy is ready unless its required dependencies are present.
- Validate the complete user workflow, including failure/recovery and gallery visibility, rather than treating
  a successful filesystem operation as a completed feature. Add regression coverage for these outcomes.
- Follow AGENTS.md's disk-space preflight and gallery-stability requirements: disable duplication until its
  complete size is checked, and keep local scan updates independent from remote API requests and viewport position.
