# AGENTS.md

Guidance for AI coding agents (Codex, etc.) working in this repository.

**Single source of truth: [CLAUDE.md](CLAUDE.md).** Read it in full and follow it — project layout, feature flags, run/verify commands, conventions, and the index into `docs/` all live there. This file intentionally duplicates nothing so it cannot drift.

Non-negotiables before reading anything else:

- **Concurrent editing**: other agents/editors may be active on this working tree. Re-read a file immediately before every edit; stage named files only (never `git add -A`); leave unrelated dirty files untouched.
- **Path quoting**: the repo path has a trailing space after `"SSD"` (`"/Volumes/APPLE EXTERNAL SSD /Personal Projects/online-shopping-platform"`) — always double-quote it in shell commands.
- **Migrations are append-only** (`backend/migrations/`): never edit an applied one; check `ls backend/migrations/` and add the next `NNNN_<description>.sql`.
- **Verification gates**: backend `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`; frontend `bun run format:check`, `bun run lint`, `bun run typecheck`, `bun run test`, `bun run build`; UI changes must also be exercised in the browser.
