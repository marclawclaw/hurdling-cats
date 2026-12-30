# Hurdling Cats

- In a Claude cloud session, before any Nix command, run `ca-session-start` in this repository if it is installed (`command -v ca-session-start`), with a 10-minute timeout. Do it once per session: a project's threads do not run the hook in `.claude/settings.json`.
- Before calling a change done, use it in the running app: follow the `verify-hurdling-cats` skill.
