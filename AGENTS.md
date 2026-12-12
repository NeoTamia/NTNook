# Contributing to NTNook as an agent

## Project settings

Every setting a project can store in `nook.toml` or `nook.local.toml` must also be
writable by `nook init`:

- Add the matching flag to `InitArgs` in `src/cli.rs`, next to its `RunArgs` twin.
- Write it in both templates, `project_config_template` (single app) and
  `workspace_config_template` (`[[apps]]` entry), with the same validation as
  `nook run` (for example, a Cloudflare-only option requires `--tunnel cloudflare`).
- Cover it with an `nook init --print` test (`tests/cli_tunnel_config.rs`,
  `tests/cli_init.rs`) for both the single-app and the `--workspace` templates.
- Document the key in the relevant page under `docs/`.

A setting that only `nook run` accepts, without `nook init` writing it, is incomplete.
