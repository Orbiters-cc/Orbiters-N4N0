# The development backend

A `--dev` build of Orbiters - N4N0 talks to the development backend on this computer (`http://127.0.0.1:4100`), which
runs in Docker from Enzo's server checkout (`H:\metaverse\ORBITERS\server`, branch `dev`, remote `github`). It also
serves the development update feed and the add-on files from `docker-data/downloads/desktop/`.

Keeping it up is the orchestrator's chore, not his (Enzo, 2026-12-03: "Do this yourself please. Only ask me to make
actions when you really can't do it yourself or delegate it to an agent").

- **Check**: `curl http://127.0.0.1:4100/readyz`. Docker Desktop does not start with Windows: after a reboot start it,
  then the container.
- **Start or recreate**: in the server checkout,
  `docker compose -f docker-compose.yml -f docker-compose.dev.yml up -d --force-recreate backend-dev`, then check
  `/readyz` and the routes the change needs.
- **Update**: only when the checkout is clean and the pull is a fast-forward (`git pull --ff-only github dev`). A new
  gate line goes in `.env.dev`; keep a `.env.dev.bak.<date>` copy first.
- **Who**: the orchestrator. Other agents never edit that checkout or touch the container; they work in their own
  worktree of the server repository and say in their final message what must be deployed.
- **Production** (`npm run release` in the server checkout) is a deliberate step, never a side effect of the above.
- For him only: anything that needs his identity or a password (certificates, sudo on the production server, his
  VRChat or Unity sign-ins).
