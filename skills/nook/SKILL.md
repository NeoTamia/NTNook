---
name: nook
description: Set up, run, test, and diagnose project applications with Nook, including native workspaces, existing task runners, and concurrent Git worktrees. Use for Nook local URLs, readiness, logs, and owned cleanup; not for contributing to Nook itself.
metadata:
  compatibility: Linux or Windows x86-64, system Nook and an existing Caddy 2.11.x.
  contract-baseline: 581400ba3af353344e882b44c0920a9ceb3b29ad
---

# Use Nook in a project

Nook attaches owned routes to an existing Caddy. Caddy and its local CA are
prepared once; ordinary development then uses `nook run`.

## Choose the launch

1. Read the project's `nook.toml`, applicable `nook.local.toml`, package scripts,
   and existing test command. Identify the current directory and Git worktree.
2. Check `nook --version` and `nook run --help`. Use the installed command's
   capabilities, not a newer documentation example or the npm wrapper version. If Nook is missing, report
   the prerequisite; a wrapper's direct fallback does not provide Nook URLs.
3. Choose one supervisor:
   - **One app:** use its existing Nook script or `nook run`. Read
     [configuration](references/configuration.md) when choosing argv, ports,
     configuration files, or platform-specific settings.
   - **Setting up a JavaScript project** (it has a `package.json`): add the
     `@neotamia/nook-run` dev dependency with the project's package manager,
     generate `nook.toml` with `nook init --name <app>` (no argv, so its other
     options stay listed and commented), and put the launch in a package script,
     `nook-run -- <raw command>`. Do not write `command` in `nook.toml` by
     default. Read the JavaScript
     section of [configuration](references/configuration.md).
   - **Native workspace:** use the version 2 manifest and `nook run`; Nook starts
     the declared commands. Read [workspaces](references/workspaces.md).
   - **Existing task runner:** keep its graph and scripts, and use
     `nook run --runner -- <root command>`. Read the runner section in
     [workspaces](references/workspaces.md) before changing package scripts.
   - **Docker Compose stack:** use `nook compose up`. Read
     [compose](references/compose.md).
   - **Concurrent worktrees:** enable `--worktree` or the existing manifest
     setting. Read the worktree section in [workspaces](references/workspaces.md).
4. Start that command once in a session you can track and stop. Record its
   session handle, working directory, actual hostname, and output.
5. Read the announced URL, then verify an application response before running
   tests. An announced URL is not readiness; Nook's `ready` state is TCP only.
   Read [verification](references/verification.md) for URL discovery, E2E and logs.
6. On failure, read [recovery](references/recovery.md). Diagnose the failing
   layer rather than changing the Caddy service or repeatedly relaunching apps.
7. If this was a temporary test session, stop it and verify cleanup. If the user
   asked to keep a server running, retain its session and report how to stop it.

## Ownership and completion

- Use Nook's lifecycle commands for its resources. Preserve foreign Caddy
  routes, unrelated processes, aliases, and other live worktrees.
- `list` and `status` can reconcile shared user state; they are not pure reads.
  `prune` is also user-wide, not scoped to the current directory.
- Use a full observed hostname for targeted stops. `run --force` transfers a
  Nook route without stopping its old process; it is not collision diagnosis.
- Keep Caddy service management, CA installation, DNS and firewall changes
  outside the ordinary launch. Nook never edits hosts files or elevates.
- Worktree isolation covers Nook names and process ownership, not application
  files, databases, or secrets. Do not claim those are isolated.
- Keep exposure local unless requested or already intentionally configured.
  LAN, Serve and Funnel have separate constraints in the recovery reference.

Finish with the actual URL, evidence of application readiness, the requested
test result, and whether your session remains running or was cleaned up.
Report pending cleanup explicitly; do not claim success from an exit code alone.

## Available interface

Commands are `run`, `compose`, `init`, `list`, `url`, `status`, `doctor`, `stop`,
`prune`, `alias`, `tunnel`, `tailscale`, `config`, `ca export`, `mcp`,
`autostart`, `completions`, `refresh` and `update`; follow their installed `--help`, since an
older binary may lack some. `update` replaces the binary, `refresh` rewrites
installed completions and `refresh --skill` rewrites this skill: run them only
when asked. `autostart enable` installs a login hook (systemd user units or the
Windows Run key): also only when asked. For `url`, `mcp` and
`list/status --read-only --json`, see
[verification](references/verification.md). There is no `nook logs` command.
