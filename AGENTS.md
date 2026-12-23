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

## Agent skill

A feature that changes what a user can run or configure also updates `skills/nook`
in the same change. A new file under `skills/nook/references` is also listed in
`src/refresh.rs`, so `nook refresh --skill` installs it.
