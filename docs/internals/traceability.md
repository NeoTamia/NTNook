# MVP traceability

This matrix links product requirements to implementation tickets and checks tracked in the repository. Pending post-MVP tickets are not part of the release gate.

| Verifiable requirement | Tickets | Test or verification |
| --- | --- | --- |
| A Linux/Windows Rust binary crate with internal modules and consistent public errors | NOOK-10, NOOK-32, NOOK-53 | Linux check plus `cargo check --target x86_64-pc-windows-msvc`; `src/main.rs` and platform guards |
| `run` CLI, short form, opaque arguments, and stable help | NOOK-11, NOOK-32 | `cli::tests::*` tests; `cli_alias::help_is_successful_*` |
| Versioned global/project configuration, management through `nook config`, and CLI → project → default precedence | NOOK-12 | `config::tests::*`, `cli::tests::parses_global_configuration_commands`, and `cli_config` tests |
| Grouped single-app run URLs, global output preferences, and additive configuration migration | post-MVP | `cli::tests::run_output_*`, `cli::tests::output_preferences_*`, `cli::tests::lan_address_output_*`, `config::tests::output_migration_*`, `cli_config`, `cli_alias::run_*`, and `tailscale_serve::funnel_remains_*` |
| Name normalized as a DNS label with project/Git/directory fallback | NOOK-17 | `config::tests::name_priority_*`, `normalizes_valid_names`, `rejects_invalid_dns_labels` |
| Versioned XDG/Windows registry without argv, written atomically and locked | NOOK-15, NOOK-16, NOOK-38, NOOK-53 | `state::tests::*`, including Windows paths, concurrency and temporary-file recovery |
| Admin API client without starting Caddy and with actionable errors | NOOK-18, NOOK-32 | `caddy::tests::admin_client_*`; `cli_alias::status_has_a_stable_failure_*` |
| Safe discovery of `:443`/`:80` servers, overrides, and ambiguities | NOOK-18 | `discovers_*`, `available_server_*`, `ambiguity_*`, `no_tls_*` tests |
| Nook containers placed before catch-all without altering foreign routes | NOOK-19, NOOK-20 | `containers_partition_*`, `container_is_repositioned_*`, `empty_container_*` tests |
| Atomic replacement through `PATCH`, ETag with bounded retries, and reread | NOOK-21, NOOK-41 | `managed_backend_*`, `retries_re_read_*`, `fourth_precondition_*` tests; real Admin API in `nook_caddy_e2e` |
| UUID ownership, conditional cleanup, and protection from a previous owner | NOOK-23, NOOK-26, NOOK-38 | `owner_marker_*`, `stale_owner_cleanup_*`, CLI concurrency tests |
| Combined hostname + loopback-source matcher | NOOK-20, NOOK-41 | `proxy_route_combines_host_and_loopback_*`; non-loopback `proxy_protocols` test |
| Upstream port or HTTP(S) URL, strict validation, and TLS never disabled | NOOK-28, NOOK-41 | Caddy validation tests; valid/expired/untrusted/wrong-hostname `alias_tls` cases |
| Persistent aliases, short forms, idempotent removal, and `--force` limited to Nook | NOOK-26, NOOK-28, NOOK-29, NOOK-30, NOOK-38 | reconciliation tests; `cli_alias::alias_shortcuts_*`, `force_refuses_a_foreign_*` |
| Port allocation, `{port}`, environment, and no relaunch after a race | NOOK-22, NOOK-38 | process tests for `reserve_port`, `substitution`, `child_environment`, `lost_port_race_*` |
| Grouped process trees, readiness, interruption, forced stop, identity, and preserved exit code | NOOK-24, NOOK-25, NOOK-27, NOOK-32, NOOK-38, NOOK-57 | POSIX group tests and Windows Job Object/creation-time tests in `process` |
| No orphaned child/lease/route after an impossible spawn or supervisor death | NOOK-25, NOOK-27, NOOK-38 | `failed_spawn_*`, `caddy_failure_before_run_*`, `prune_recovers_after_*` |
| Convergent transaction journals at every mutation boundary | NOOK-13, NOOK-16, NOOK-38 | `recovers_journals_left_at_every_external_mutation_boundary`; reconciliation tests |
| Every operational command reconciles first; selection and timestamps persist | NOOK-13, NOOK-33, NOOK-38 | `ordinary_list_reconciles_reload_and_records_synchronization`; real Caddy reload in `nook_caddy_e2e` |
| Safe `list`, `status`, `stop`, `stop --force`, and `prune` | NOOK-13, NOOK-25, NOOK-33, NOOK-36, NOOK-38 | CLI/process/reconciliation tests, real forced stop, and reload/restoration harness |
| Drift diagnostics and CA trust without running privileged commands | NOOK-36 | `status_drift_*`, `local_ca_diagnostic_*`; untrusted-CA integration |
| Routes actually produced by Nook: HTTPS and HTTP-only run/alias, reload, concurrency, and foreign-route protection | NOOK-38, NOOK-41 | `tests/nook_caddy_e2e.rs` against the real Caddy Admin API and ports `:80`/`:443` |
| Configurable host bind, loopback-upstream translation, and Docker client ranges | NOOK-45 | `docker_network_settings_*`, `docker_route_translates_*`, process tests, and `tests/docker_e2e.sh` |
| Public CA export and fingerprint without a Caddy binary | NOOK-46 | `ca export` CLI tests, E2E validation with `curl --cacert` |
| Secure official Compose setup and persistent volumes | NOOK-47 | `docker/compose.yaml`, `docker/Caddyfile`, `docker compose config`, restart/fingerprint E2E |
| caddy-docker-proxy coexistence and restoration after reload | NOOK-48 | `docker/compose.caddy-docker-proxy.yaml`, label/reconciliation scenario |
| Official/proxy Docker CI gate | NOOK-49 | `docker` job in `.github/workflows/ci.yml` |
| Native `caddy.exe`, TCP Admin API, Windows trust store, and HTTP alias E2E | NOOK-50, NOOK-55 | `tests/windows_caddy_e2e.rs`; Windows `caddy::tests`; `windows` CI job |
| Docker Desktop as a secondary Windows mode | NOOK-50, NOOK-56 | `docker/nook-config.windows.toml.example`, `docs/caddy-docker.md`, existing Docker gate |
| Windows ZIP, checksum, PowerShell installer/completion, and deferred self-update | NOOK-50, NOOK-54 | Windows build/publish jobs, installer parser validation, update tests |
| Docker documentation and cross-platform matrix | NOOK-51, NOOK-50, NOOK-56 | `docs/caddy-docker.md`, README, release notes, and YouTrack specification |
| Preserved Host, forwarded headers, WebSocket, SSE, streaming, HTTP/2, 502, and upstream TLS | NOOK-41 | `tests/proxy_protocols.rs`; `tests/alias_tls.rs` |
| Bash/Zsh completion plus native PowerShell completion | NOOK-52, NOOK-54 | `tests/cli_completions.rs`; Windows CI generates and parses the PowerShell script |
| `nook update` replaces a GitHub binary after SHA-256 verification; a cached check warns when a newer version exists | post-MVP | `update::tests::*`, `cli_update` tests |
| Package-manager-neutral JavaScript wrapper reports a missing Nook and preserves arguments, exit codes, and signals | post-MVP | `packages/nook-run/test`; Node 22/24 and npm/pnpm/Yarn/Bun CI jobs |
| Conservative Vite/Nuxt/Astro CLI alignment (argv on the framework binary only; base env for Bun, Elysia, and undetected commands) | NOOK-62, NOOK-72, NOOK-71, NOOK-67, NOOK-69, NOOK-73, NOOK-68 | `framework::tests::*`; `process::tests::undetected_command_keeps_argv_and_base_environment`; `config::tests::framework_*`; `tests/cli_framework.rs`; `tests/framework_dev_server.rs` |
| Opt-in private Tailscale Serve: prerequisites before spawn, 443-then-8443 concurrent-safe ports, `NOOK_TAILSCALE_URL`, run/alias lifecycle, crash and down/up recovery, no implicit Funnel, reset, ACL change, or foreign-registration change | NOOK-6, NOOK-37, NOOK-39, NOOK-40, NOOK-42, NOOK-63 | `tailscale::tests::*`, `state::tests::v1_registry_*`, `process::tests::*exposure*`, `cli::tests::*tailscale*`; `tests/tailscale_serve.rs` (fake CLI, Linux and Windows) |
| Version 2 multi-app manifests, member overrides and pre-spawn URL interpolation | NOOK-61, NOOK-70, NOOK-65 | `workspace_config::tests`, `workspace::tests`, `tests/workspace.rs` |
| Native workspace process groups, prefixed logs, individual leases and group cleanup | NOOK-61, NOOK-66, NOOK-64 | `tests/workspace.rs`; existing single-app process tests |
| Existing package wrappers join an inherited workspace session without duplicate routes or app launches | NOOK-78 | Session tests and `tests/workspace_runners.mjs` |
| Root Turbo and Lerna commands preserve task orchestration and apply per-app environment | NOOK-79, NOOK-80 | `tests/workspace_runners.mjs` (real pinned runners, strict Turbo env, non-HTTP tasks and cleanup); `docs/workspaces.md` |
| Additional runner compatibility: pnpm, Bun, Vite Task/Vite dev and direct Nx; bounded moon system-task and Yarn node-modules checks | NOOK-81, NOOK-82, NOOK-83, NOOK-84, NOOK-85, NOOK-86, NOOK-87 | `tests/workspace_runners.mjs` (real pinned tools, filters, native error policy and crash recovery); Bun wrapper argv/fallback tests; `docs/workspaces.md` |
| Documentation for requirements, safeguards, troubleshooting, and out-of-scope items | NOOK-31, NOOK-43 | `README.md`, `docs/` |
| Linux and Windows gates compile, format, lint, run native Caddy integrations, and produce verifiable binaries | NOOK-34, NOOK-35, NOOK-38, NOOK-41, NOOK-43, NOOK-58 | `.github/workflows/ci-crate.yml`; both archives, SHA-256 files, installers and attestations through `.github/workflows/publish.yml` |

## Release gate

Local and CI validation run, in this order:

```sh
cargo fmt --check
cargo check --locked
cargo test --locked -- --test-threads=1
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo build --locked --release
```

Integration tests are isolated in temporary directories, use Caddy `2.11.x`, install no CA, and clean up their processes. The MVP release requires every linked MVP ticket to be resolved. Post-MVP Tailscale, workspace runner, and worktree requirements listed above are delivered and covered by their linked checks.

## Git worktrees (NOOK-74)

- NOOK-75: bool/string `worktree` configuration and CLI overrides, DNS identity,
  detached HEAD/subdirectories, workspace-wide naming and `nook init` generation:
  `worktree::tests::*`, `tests/cli_init.rs::*worktree*`.
- NOOK-76: persisted worktree ownership, cross-worktree force rejection, shared
  runner context, LAN routes/advertisements and `${id.lan_url}`:
  `process::tests::worktree_collision_*`, `workspace::tests::two_worktrees_*`.
- NOOK-77: `tests/workspace.rs::linked_worktrees_keep_native_and_runner_apps_isolated_through_caddy_and_lan`
  uses real Git linked worktrees and Caddy, concurrent native/runner launches,
  four ports, sibling URLs, local/LAN routing, collisions and crash + prune.
  The shared config/identity tests run on Windows too; this process/network scenario
  is Unix-only. External tunnel provisioning is outside Nook; Funnel is excluded
  from worktree mode. See `docs/workspaces.md` for the network contract.

## Consumer agent skill

- `skills/nook`: portable consumer workflows, distinct from contribution instructions.
- `tests/agent_skill_contract.mjs`: copied reference integrity, real CLI/config contracts,
  and opt-in Linux/Windows Caddy smoke for standalone, native and runner launches.
- `tests/agent_skills/scenarios.md`: behavioral evaluation rubric; deterministic checks
  do not imply that live harness evaluations have been performed.

## MCP observation and scoped alias API

- `tests/mcp_protocol.rs`: independent stdio client, protocol versions, closed inputs,
  output schema validation, read-only registry behavior, worktree identity scopes,
  stale cursors, bounded lock/cancellation behavior, CLI JSON and real Caddy alias
  lifecycle preserving foreign routes and owner UUIDs.
- Existing Caddy/reconciliation tests continue to cover ETag retries, owner markers,
  atomic registry writes and crash recovery.

## Cloudflare Quick Tunnels

- Configuration/preflight: `tests/cli_tunnel_config.rs`, `tunnel::tests`.
- Verified Caddy TLS, public Host forwarding, rollback, cancellation, supervisor
  crash, forced transfer, workspace interpolation and runner ownership:
  `tests/cloudflare_tunnel.rs` (isolated Linux namespaces, no public traffic).
- Native connector spawn, paths containing spaces and Job cleanup:
  `tests/windows_caddy_e2e.rs`, `tests/support/cloudflared_mock.rs`.
- Opt-in Cloudflare HTTP and Vite WebSocket/HMR proof: `tests/cloudflare_live.py`.
- User contract and exclusions: `docs/exposure/cloudflare.md`.

## ngrok

- Shared foreground tunnel lifecycle, state format 6, structured endpoint discovery:
  `ngrok::tests`, `tests/ngrok_tunnel.rs`, existing Cloudflare lifecycle tests.
- CLI/templates and native Windows process ownership: `tests/cli_tunnel_config.rs`,
  `tests/windows_caddy_e2e.rs` with `tests/support/ngrok_mock.rs`.
- Public HTTP, signed webhook, HMR, TLS alias verification and cleanup:
  opt-in `tests/ngrok_live.py`.
