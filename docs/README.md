# Nook documentation

New to Nook? Follow [installation](installation.md), then [Caddy setup](caddy-setup.md), then
[running applications](running-apps.md).

## Getting started

| Guide | Covers |
| --- | --- |
| [Installation](installation.md) | Installers, Cargo, updates, shell completion, file locations |
| [Caddy setup](caddy-setup.md) | Caddyfile, Windows and Linux Admin API, trusting and exporting the local CA |
| [Caddy in Docker](caddy-docker.md) | Running Caddy in a container, Docker Desktop, caddy-docker-proxy |
| [Autostart](autostart.md) | Restoring routes after a reboot or a Caddy restart |

## Using Nook

| Guide | Covers |
| --- | --- |
| [Running applications](running-apps.md) | `nook run`, options, environment, framework alignment, `nook-run`, managing runs |
| [Configuration](configuration.md) | `nook.toml`, `nook.local.toml`, global configuration, precedence |
| [Persistent aliases](aliases.md) | Routes to services Nook does not start |
| [Workspaces](workspaces.md) | Several apps in one repository, monorepo runners, Git worktrees |
| [Docker Compose](compose.md) | `nook compose` for labelled HTTP services |
| [Diagnostics](diagnostics.md) | Common errors, `nook doctor`, read-only inspection |

## Exposing applications

| Guide | Reach | Covers |
| --- | --- | --- |
| [LAN](exposure/lan.md) | Local network | `http://<name>.local` with mDNS |
| [Tailscale](exposure/tailscale.md) | Tailnet or internet | Serve (private) and Funnel (public) |
| [Cloudflare](exposure/cloudflare.md) | Internet | Quick Tunnel URLs, or stable URLs on your own zone |
| [ngrok](exposure/ngrok.md) | Internet | Stable domains, foreground alias tunnels |

## Agents and integrations

| Guide | Covers |
| --- | --- |
| [Coding agents](agents.md) | The portable Nook skill for Codex, Claude Code, OpenCode, ... |
| [MCP server](mcp.md) | `nook mcp`, profiles, tools and the JSON contract |
| [`@neotamia/nook-run`](../packages/nook-run/README.md) | npm wrapper for package scripts |

## Maintainers

| Guide | Covers |
| --- | --- |
| [Releasing](internals/releasing.md) | Release Please, artifacts, crates.io and npm setup |
| [Traceability](internals/traceability.md) | Requirements mapped to tickets and tests |
| [Contributing](../CONTRIBUTING.md) | Workflow, checks and commit conventions |
