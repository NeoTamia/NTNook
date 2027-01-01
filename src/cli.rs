//! Command-line parsing, terminal output, and exit-code policy.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{Generator, Shell};
use sha2::{Digest, Sha256};

use crate::reconcile::RouteBackend;

#[derive(Debug, Parser)]
#[command(
    name = "nook",
    version,
    about = "Expose local services through stable *.localhost domains",
    arg_required_else_help = true
)]
pub(crate) struct Cli {
    /// Use a Caddy Admin API Unix socket instead of the configured address.
    #[arg(long, value_name = "PATH")]
    pub(crate) caddy_socket: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Create a project configuration in the current directory.
    Init(InitArgs),
    /// Serve local MCP tools over stdio without implicit reconciliation.
    Mcp(crate::api::McpArgs),
    /// Look up a registered or configured local URL.
    Url(UrlArgs),
    /// Run a command behind a temporary Nook route.
    Run(RunArgs),
    /// Run explicitly selected HTTP endpoints from a Docker Compose application.
    Compose(crate::compose::Args),
    /// Manage persistent aliases.
    Alias(AliasArgs),
    /// List managed runs and aliases.
    List(ReadArgs),
    /// Reconcile resources, then report state; --read-only skips reconciliation.
    Status(ReadArgs),
    /// Inspect without reconciliation; --deep explicitly sends probe traffic.
    Doctor(crate::doctor::Args),
    /// Stop a managed run.
    Stop(StopArgs),
    /// Diagnose Tailscale Serve and Funnel exposure.
    Tailscale(TailscaleArgs),
    /// Manage foreground public tunnel sessions.
    Tunnel(TunnelArgs),
    /// Remove stale leases and reconcile routes.
    Prune,
    /// Restore routes automatically after a reboot or a Caddy restart.
    Autostart(crate::autostart::Args),
    /// Manage Caddy's local certificate authority.
    Ca(CaArgs),
    /// Create and inspect Nook's global configuration.
    Config(ConfigArgs),
    /// Generate shell completion scripts.
    Completions(CompletionsArgs),
    /// Update shell completions and report outdated agent skills.
    Refresh(RefreshArgs),
    /// Update the nook binary from GitHub Releases.
    Update(UpdateArgs),
}

#[derive(Debug, Args, Default)]
pub(crate) struct ReadArgs {
    #[arg(long)]
    pub(crate) read_only: bool,
    #[arg(long, requires = "read_only")]
    pub(crate) json: bool,
}

#[derive(Debug, Args)]
pub(crate) struct UrlArgs {
    #[command(flatten)]
    pub(crate) context: crate::api::ContextArgs,
    #[arg(long, conflicts_with = "app")]
    pub(crate) hostname: Option<String>,
    #[arg(long)]
    pub(crate) app: Option<String>,
    #[arg(long, value_enum, default_value = "registered")]
    pub(crate) mode: crate::api::UrlMode,
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum CompletionKind {
    Runs,
    Aliases,
}

#[derive(Debug, Args)]
pub(crate) struct InitArgs {
    /// Publish a public URL through Cloudflare or ngrok (provider limits apply).
    #[arg(long, value_parser = ["cloudflare", "ngrok"], conflicts_with = "no_tunnel")]
    pub(crate) tunnel: Option<String>,
    /// Reserved ngrok HTTPS URL; omitted uses the account dev domain.
    #[arg(long)]
    pub(crate) ngrok_url: Option<String>,
    /// Cloudflare zone for a stable `<name>.<domain>` URL (overrides [cloudflare].domain).
    #[arg(long)]
    pub(crate) cloudflare_domain: Option<String>,
    /// Replace an existing DNS record for the stable Cloudflare hostname.
    #[arg(long)]
    pub(crate) overwrite_dns: bool,
    /// Disable the tunnel configured by the project.
    #[arg(long)]
    pub(crate) no_tunnel: bool,
    /// Isolate this Git worktree; optionally choose its DNS label.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "", value_name = "ID", conflicts_with = "no_worktree")]
    pub(crate) worktree: Option<String>,
    /// Disable worktree isolation even when enabled in configuration.
    #[arg(long)]
    pub(crate) no_worktree: bool,

    /// Create a multi-app workspace configuration.
    #[arg(long)]
    pub(crate) workspace: bool,
    /// Create nook.local.toml instead of nook.toml.
    #[arg(long)]
    pub(crate) local: bool,
    /// Print the configuration without creating a file.
    #[arg(long, conflicts_with = "force")]
    pub(crate) print: bool,
    /// Replace an existing regular configuration file.
    #[arg(long)]
    pub(crate) force: bool,
    /// Route name; .localhost is appended automatically.
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// Expose the route over HTTP instead of HTTPS.
    #[arg(long)]
    pub(crate) no_tls: bool,
    /// Enable LAN access and automatic .local name discovery.
    #[arg(long, conflicts_with = "no_lan")]
    pub(crate) lan: bool,
    /// Disable LAN mode in this configuration.
    #[arg(long)]
    pub(crate) no_lan: bool,
    /// Application bind IP address, also injected as HOST.
    #[arg(long, value_name = "IP")]
    pub(crate) run_bind_address: Option<IpAddr>,
    /// Preferred application port.
    #[arg(long, value_name = "PORT")]
    pub(crate) app_port: Option<u16>,
    /// Fail rather than falling back when the preferred port is occupied.
    #[arg(long, requires = "app_port")]
    pub(crate) strict_port: bool,
    /// Seconds before warning that the application is not ready.
    #[arg(long, value_name = "SECONDS")]
    pub(crate) readiness_warn_after: Option<u64>,
    /// Align Vite, Nuxt, or Astro when the child argv is that CLI.
    #[arg(long, value_name = "NAME", value_parser = ["vite", "nuxt", "astro", "none"])]
    pub(crate) framework: Option<String>,
    /// Child argv to store in the project configuration.
    #[arg(last = true, value_name = "COMMAND")]
    pub(crate) command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArgs {
    /// Report whether an update is available without installing it.
    #[arg(long)]
    pub(crate) check: bool,
    /// Reinstall the latest release even if this version is already current.
    #[arg(long)]
    pub(crate) force: bool,
}

#[derive(Debug, Args)]
pub(crate) struct RefreshArgs {
    /// Also rewrite outdated personal copies of the agent skill.
    #[arg(long)]
    pub(crate) skill: bool,
}

#[derive(Debug, Args)]
pub(crate) struct CompletionsArgs {
    /// Shell whose completion script should be generated.
    pub(crate) shell: CompletionShell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum CompletionShell {
    Bash,
    Zsh,
    PowerShell,
}

#[derive(Debug, Args)]
pub(crate) struct ConfigArgs {
    #[command(subcommand)]
    pub(crate) command: ConfigCommand,
}

#[derive(Debug, Subcommand)]
pub(crate) enum ConfigCommand {
    /// Create the global configuration with safe defaults.
    Init(ConfigInitArgs),
    /// Print the effective global configuration with defaults applied.
    Show,
    /// Print the path to the global configuration file.
    Path,
    /// Add newly introduced global settings without changing existing values.
    Migrate,
    /// Set one global configuration value.
    Set(ConfigSetArgs),
}

#[derive(Debug, Args)]
pub(crate) struct ConfigInitArgs {
    /// Configure Caddy's Admin API Unix socket.
    #[arg(long, value_name = "PATH")]
    pub(crate) caddy_socket: Option<String>,
    /// Replace an existing regular configuration file.
    #[arg(long)]
    pub(crate) force: bool,
}

#[derive(Debug, Args)]
pub(crate) struct ConfigSetArgs {
    pub(crate) key: ConfigKey,
    /// New value. Use `auto` to clear a server override; separate IP ranges with commas.
    pub(crate) value: String,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ConfigKey {
    CaddyAdmin,
    HttpsServer,
    HttpServer,
    RunBindAddress,
    CaddyLoopbackHost,
    CaddyClientIpRanges,
    OutputShow,
    OutputLanIps,
    OutputColor,
}

#[derive(Debug, Args)]
pub(crate) struct CaArgs {
    #[command(subcommand)]
    pub(crate) command: CaCommand,
}

#[derive(Debug, Subcommand)]
pub(crate) enum CaCommand {
    /// Export Caddy's public local CA certificate without installing it.
    Export(CaExportArgs),
}

#[derive(Debug, Args)]
pub(crate) struct CaExportArgs {
    /// Destination PEM file; its parent directory must already exist.
    pub(crate) path: PathBuf,
    /// Replace an existing regular file.
    #[arg(long)]
    pub(crate) force: bool,
}

#[derive(Debug, Clone, Args)]
pub(crate) struct RunArgs {
    /// Resolve routing without requiring a child command (internal observation API).
    #[arg(skip)]
    pub(crate) observation: bool,

    /// Publish a public URL through Cloudflare or ngrok (provider limits apply).
    #[arg(long, value_parser = ["cloudflare", "ngrok"], conflicts_with = "no_tunnel")]
    pub(crate) tunnel: Option<String>,
    /// Reserved ngrok HTTPS URL; omitted uses the account dev domain.
    #[arg(long)]
    pub(crate) ngrok_url: Option<String>,
    /// Cloudflare zone for a stable `<name>.<domain>` URL (overrides [cloudflare].domain).
    #[arg(long)]
    pub(crate) cloudflare_domain: Option<String>,
    /// Replace an existing DNS record for the stable Cloudflare hostname.
    #[arg(long)]
    pub(crate) overwrite_dns: bool,
    /// Disable the tunnel configured by the project.
    #[arg(long)]
    pub(crate) no_tunnel: bool,
    /// Isolate this Git worktree; optionally choose its DNS label.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "", value_name = "ID", conflicts_with = "no_worktree")]
    pub(crate) worktree: Option<String>,
    /// Disable worktree isolation even when enabled in configuration.
    #[arg(long)]
    pub(crate) no_worktree: bool,

    /// Run an external workspace task runner; pass its command after --.
    #[arg(long, conflicts_with = "only")]
    pub(crate) runner: bool,
    /// Run only this application from a workspace configuration.
    #[arg(long, value_name = "ID")]
    pub(crate) only: Option<String>,
    /// Route name; ignored in runner members, whose working directory selects the app.
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// Expose the route over HTTP instead of HTTPS.
    #[arg(long)]
    pub(crate) no_tls: bool,
    /// Also expose the run privately to the tailnet with Tailscale Serve.
    #[arg(long)]
    pub(crate) tailscale: bool,
    /// Also expose publicly on the internet with Tailscale Funnel.
    #[arg(long, conflicts_with = "tailscale")]
    pub(crate) funnel: bool,
    /// Disable Tailscale Serve and Funnel even when enabled in the project configuration.
    #[arg(long, conflicts_with_all = ["tailscale", "funnel"])]
    pub(crate) no_tailscale: bool,
    /// Expose http://<name>.local on the LAN through Caddy.
    #[arg(long, conflicts_with = "no_lan")]
    pub(crate) lan: bool,
    /// Disable LAN mode even when enabled in the project configuration.
    #[arg(long)]
    pub(crate) no_lan: bool,
    /// Application bind IP address, also injected as HOST.
    #[arg(long, value_name = "IP")]
    pub(crate) run_bind_address: Option<IpAddr>,
    /// Preferred application port.
    #[arg(long, value_name = "PORT")]
    pub(crate) app_port: Option<u16>,
    /// Fail rather than falling back when the preferred port is occupied.
    #[arg(long, requires = "app_port")]
    pub(crate) strict_port: bool,
    /// Replace an existing Nook-owned route.
    #[arg(long)]
    pub(crate) force: bool,
    /// For single-app runs, show every URL category and LAN interface address.
    #[arg(long)]
    pub(crate) verbose: bool,
    /// Explicit project configuration file.
    #[arg(long, value_name = "PATH")]
    pub(crate) config: Option<PathBuf>,
    /// Apply nook.local.toml next to the explicit project configuration.
    #[arg(long, requires = "config")]
    pub(crate) local: bool,
    /// Seconds before warning that the application is not ready.
    #[arg(long, value_name = "SECONDS")]
    pub(crate) readiness_warn_after: Option<u64>,
    /// Align Vite, Nuxt, or Astro when the child argv is that CLI.
    #[arg(long, value_name = "NAME", value_parser = ["vite", "nuxt", "astro", "none"])]
    pub(crate) framework: Option<String>,
    /// Do not detect or inject framework host and port flags.
    #[arg(long, conflicts_with = "framework")]
    pub(crate) no_framework: bool,
    /// Child argv, preserved exactly and never passed through a shell.
    #[arg(last = true, value_name = "COMMAND")]
    pub(crate) command: Vec<OsString>,
}

#[derive(Debug, Args)]
pub(crate) struct AliasArgs {
    #[command(subcommand)]
    pub(crate) command: AliasCommand,
}

#[derive(Debug, Subcommand)]
pub(crate) enum AliasCommand {
    /// Create or replace a persistent alias.
    Set(AliasSetArgs),
    /// Remove a persistent alias.
    Remove(AliasRemoveArgs),
    /// List persistent aliases.
    List(ReadArgs),
}

#[derive(Debug, Args)]
pub(crate) struct AliasSetArgs {
    /// Stable route name; `.localhost` is appended automatically.
    pub(crate) name: String,
    /// Upstream port, absolute HTTP(S) URL, or the name of a running Nook route.
    pub(crate) target: String,
    /// Expose the alias over HTTP instead of HTTPS.
    #[arg(long)]
    pub(crate) no_tls: bool,
    /// Also expose the alias privately to the tailnet with Tailscale Serve.
    #[arg(long)]
    pub(crate) tailscale: bool,
    /// Also expose publicly on the internet with Tailscale Funnel.
    #[arg(long, conflicts_with = "tailscale")]
    pub(crate) funnel: bool,
    /// Pass the requested `.localhost` Host header to the upstream.
    #[arg(long)]
    pub(crate) preserve_host: bool,
    /// Keep following the named run's port when it restarts.
    #[arg(long)]
    pub(crate) follow: bool,
    /// Replace an existing Nook-owned route.
    #[arg(long)]
    pub(crate) force: bool,
}

#[derive(Debug, Args)]
pub(crate) struct AliasRemoveArgs {
    /// Alias name to remove.
    pub(crate) name: String,
}

#[derive(Debug, Args)]
pub(crate) struct TailscaleArgs {
    #[command(subcommand)]
    pub(crate) command: TailscaleCommand,
}

#[derive(Debug, Subcommand)]
pub(crate) enum TailscaleCommand {
    /// Check client, tailscaled, login, HTTPS, and Nook Serve registrations.
    Status,
}

#[derive(Debug, Args)]
pub(crate) struct TunnelArgs {
    #[command(subcommand)]
    command: TunnelCommand,
}
#[derive(Debug, Subcommand)]
enum TunnelCommand {
    /// Temporarily publish an existing alias; keep this command running.
    Alias {
        name: String,
        #[arg(long, value_parser = ["ngrok"], default_value = "ngrok")]
        provider: String,
        #[arg(long)]
        ngrok_url: Option<String>,
        #[arg(long)]
        upstream_ca: Option<PathBuf>,
    },
    List,
    /// Stop an alias tunnel by its UUID (runs use nook stop).
    Stop {
        id: uuid::Uuid,
    },
}

#[derive(Debug, Args)]
pub(crate) struct StopArgs {
    /// Managed run name to stop.
    pub(crate) name: String,
    /// Send SIGKILL if the same process remains alive after two seconds.
    #[arg(long)]
    pub(crate) force: bool,
}

pub(crate) fn run() -> crate::Result<i32> {
    let arguments: Vec<_> = std::env::args_os().collect();
    if arguments.get(1).is_some_and(|arg| arg == "__doctor_probe") {
        return crate::doctor_io::worker().map(|()| 0).map_err(Into::into);
    }
    if arguments
        .get(1)
        .is_some_and(|argument| argument == "__complete")
    {
        return completion_query(&arguments);
    }
    let cli = match parse_from(arguments.clone()) {
        Ok(cli) => cli,
        Err(error)
            if (arguments.get(1).is_some_and(|a| a == "doctor")
                || (arguments.get(1).is_some_and(|a| a == "--caddy-socket")
                    && arguments.get(3).is_some_and(|a| a == "doctor"))
                || (arguments
                    .get(1)
                    .is_some_and(|a| a.as_encoded_bytes().starts_with(b"--caddy-socket="))
                    && arguments.get(2).is_some_and(|a| a == "doctor")))
                && arguments
                    .iter()
                    .take_while(|a| *a != "--")
                    .any(|a| a == "--json")
                && error.exit_code() != 0 =>
        {
            crate::doctor::usage_error(&mut io::stdout())?;
            return Ok(2);
        }
        Err(error) => return Err(error.into()),
    };
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();
    let terminal_color = stderr.is_terminal();
    execute(cli, &mut stdout, &mut stderr, terminal_color)
}

fn completion_query(arguments: &[OsString]) -> crate::Result<i32> {
    let kind = match arguments.get(2).and_then(|argument| argument.to_str()) {
        Some("runs") => CompletionKind::Runs,
        Some("aliases") => CompletionKind::Aliases,
        _ => return Ok(0),
    };
    let stdout = io::stdout();
    completion_query_command(kind, &mut stdout.lock())?;
    Ok(0)
}

fn execute(
    cli: Cli,
    output: &mut impl Write,
    errors: &mut impl Write,
    terminal_color: bool,
) -> crate::Result<i32> {
    let Cli {
        caddy_socket,
        command,
    } = cli;
    // Observations must precede update notifications and reconciliation.
    let command = match command {
        Command::Mcp(args) => return crate::mcp::run(args, caddy_socket),
        Command::Url(args) => return observation_url(args, caddy_socket, output),
        Command::List(args) if args.read_only => {
            return observation_read("nook_list", args, caddy_socket, output);
        }
        Command::Status(args) if args.read_only => {
            return observation_read("nook_status", args, caddy_socket, output);
        }
        Command::Alias(AliasArgs {
            command: AliasCommand::List(args),
        }) if args.read_only => return observation_read("aliases", args, caddy_socket, output),
        Command::Doctor(arguments) => {
            return crate::doctor::execute(arguments, caddy_socket, output);
        }
        command => command,
    };
    // Turbo's strict environment may omit XDG configuration variables. Members
    // use the root's explicit store path and never contact Caddy themselves.
    let command = match command {
        Command::Run(arguments)
            if std::env::var_os(crate::workspace_session::SESSION_VARIABLE).is_some() =>
        {
            return crate::workspace::run_member(arguments);
        }
        command => command,
    };
    if !matches!(
        command,
        Command::Completions(_) | Command::Update(_) | Command::Refresh(_) | Command::Autostart(_)
    ) {
        crate::update::warn_if_available(errors);
    }
    let command = match command {
        Command::Init(arguments) => {
            return init_command(arguments, output, errors).map(|()| 0);
        }
        Command::Update(arguments) => {
            return update_command(arguments, output, errors);
        }
        Command::Refresh(arguments) => {
            return Ok(crate::refresh::execute(arguments.skill, output, errors));
        }
        Command::Completions(arguments) => {
            completions_command(arguments, output)?;
            return Ok(0);
        }
        Command::Config(arguments) => {
            if caddy_socket.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "--caddy-socket must be placed after `config init` for configuration commands",
                )
                .into());
            }
            return config_command(arguments, output, errors).map(|()| 0);
        }
        command => command,
    };
    let mut global = crate::config::load_global()?;
    if let Some(socket) = &caddy_socket {
        global.caddy_admin = format!("unix/{socket}");
    }
    let color = color_enabled(
        global.output.color,
        terminal_color,
        std::env::var_os("NO_COLOR").is_some(),
    );
    if let Command::Compose(arguments) = command {
        return crate::compose::execute(arguments, &global, output, errors);
    }
    if let Command::Autostart(arguments) = command {
        return crate::autostart::execute(
            arguments,
            &global,
            caddy_socket.as_deref(),
            output,
            errors,
        );
    }
    if !matches!(
        &command,
        Command::Prune | Command::Ca(_) | Command::Tailscale(_) | Command::Run(_)
    ) {
        reconcile_before_command(&global, errors)?;
    }
    match command {
        Command::Alias(AliasArgs {
            command: AliasCommand::Set(arguments),
        }) => set_alias_command(arguments, &global, output, errors).map(|()| 0),
        Command::Alias(AliasArgs {
            command: AliasCommand::Remove(arguments),
        }) => remove_alias_command(arguments, &global, output, errors).map(|()| 0),
        Command::Alias(AliasArgs {
            command: AliasCommand::List(_),
        }) => list_alias_command(output).map(|()| 0),
        Command::List(_) => list_command(output).map(|()| 0),
        Command::Status(_) => status_command(&global, output, errors).map(|()| 0),
        Command::Prune => prune_command(&global, output, errors).map(|()| 0),
        Command::Run(arguments) => run_command(arguments, &global, errors, color),
        Command::Stop(arguments) => stop_command(arguments, output).map(|()| 0),
        Command::Tunnel(arguments) => tunnel_command(arguments, &global, output),
        Command::Tailscale(TailscaleArgs {
            command: TailscaleCommand::Status,
        }) => tailscale_status_command(output, errors).map(|()| 0),
        Command::Ca(CaArgs {
            command: CaCommand::Export(arguments),
        }) => ca_export_command(arguments, &global, output).map(|()| 0),
        Command::Mcp(_) | Command::Url(_) | Command::Doctor(_) => {
            unreachable!("observations handled before reconciliation")
        }
        Command::Compose(_) | Command::Autostart(_) => unreachable!("handled above"),
        Command::Config(_) => unreachable!("configuration commands return before loading Caddy"),
        Command::Init(_) | Command::Completions(_) | Command::Update(_) | Command::Refresh(_) => {
            unreachable!("commands handled before global configuration return above")
        }
    }
}

fn init_command(
    arguments: InitArgs,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> crate::Result<()> {
    let current_directory = std::env::current_dir()?;
    let contents = project_config_template(&arguments, &current_directory)?;
    if arguments.print {
        write!(output, "{contents}")?;
        return Ok(());
    }

    let filename = if arguments.local {
        "nook.local.toml"
    } else {
        "nook.toml"
    };
    let path = current_directory.join(filename);
    write_project_config(&path, contents.as_bytes(), arguments.force)?;
    writeln!(output, "created {}", path.display())?;
    if arguments.local && !local_config_is_ignored(&current_directory) {
        writeln!(
            errors,
            "warning: nook.local.toml may contain workstation-specific settings; add nook.local.toml to .gitignore"
        )?;
    }
    Ok(())
}

fn project_config_template(arguments: &InitArgs, directory: &Path) -> crate::Result<String> {
    let local_workspace = arguments.local
        && crate::config::read_optional(&directory.join("nook.toml"))?
            .map(|contents| {
                crate::config::parse::<toml::Value>(&directory.join("nook.toml"), &contents)
            })
            .transpose()?
            .is_some_and(|config| {
                config
                    .get("format_version")
                    .and_then(toml::Value::as_integer)
                    == Some(2)
            });
    if arguments.workspace || local_workspace {
        return workspace_config_template(arguments, directory);
    }
    let mut contents = String::from("format_version = 1\n\n");
    contents.push_str(&worktree_config_template(arguments)?);
    let name = match arguments.name.as_deref() {
        Some(name) => crate::config::project_name(name)?,
        None => crate::config::infer_project_name(directory)?,
    };
    if arguments.local && arguments.name.is_none() {
        contents.push_str("# Override the shared route name on this workstation.\n");
        contents.push_str(&format!("# name = {}\n\n", toml_string(&name)));
    } else {
        contents.push_str("# Domain exposed as <name>.localhost.\n");
        contents.push_str(&format!("name = {}\n\n", toml_string(&name)));
    }

    if arguments.command.is_empty() {
        contents.push_str(
            "# Command started by `nook run`.\n# command = [\"pnpm\", \"run\", \"dev\"]\n\n",
        );
    } else {
        let command = arguments
            .command
            .iter()
            .map(|value| {
                value
                    .to_str()
                    .map(|value| toml::Value::String(value.to_owned()))
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "project commands must contain valid UTF-8",
                        )
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        contents.push_str("# Command started by `nook run`.\n");
        contents.push_str(&format!("command = {}\n\n", toml::Value::Array(command)));
    }
    if arguments.no_tls {
        contents.push_str("# Expose the application over HTTPS.\ntls = false\n\n");
    } else {
        contents.push_str("# Expose the application over HTTPS.\n# tls = true\n\n");
    }
    contents.push_str(
        "# Also expose `nook run` privately to the tailnet with Tailscale Serve.\n# tailscale = false\n\n",
    );
    contents.push_str(
        "# Also expose `nook run` publicly on the internet with Tailscale Funnel.\n# funnel = false\n\n",
    );
    contents.push_str(
        "# Serve http://<name>.local through Caddy with automatic name discovery.\n\
         # Requires Caddy to listen on port 80 on the LAN.\n\
         # lan = true does NOT set run_bind_address to 0.0.0.0.\n\
         # With the default 127.0.0.1 bind, LAN access goes through Caddy only.\n",
    );
    if arguments.lan || arguments.no_lan {
        contents.push_str(&format!("lan = {}\n\n", arguments.lan));
    } else {
        contents.push_str("# lan = false\n\n");
    }
    match arguments.app_port {
        Some(port) => contents.push_str(&format!(
            "# Preferred application port.\napp_port = {port}\n\n"
        )),
        None => contents.push_str("# Preferred application port.\n# app_port = 5173\n\n"),
    }
    if arguments.strict_port {
        contents.push_str("# Fail when the preferred port is unavailable.\nstrict_port = true\n\n");
    } else {
        contents
            .push_str("# Fail when the preferred port is unavailable.\n# strict_port = false\n\n");
    }
    match arguments.readiness_warn_after {
        Some(seconds) => contents.push_str(&format!(
            "# Delay before the readiness warning.\nreadiness_warn_after_seconds = {seconds}\n"
        )),
        None => contents.push_str(
            "# Delay before the readiness warning.\n# readiness_warn_after_seconds = 30\n",
        ),
    }
    contents.push_str(
        "\n# Interface used to bind the application and injected as HOST.\n\
         # If omitted, uses the global run_bind_address (default: 127.0.0.1).\n\
         # --run-bind-address overrides this value.\n\
         # Set 0.0.0.0 explicitly to also allow direct LAN access via IP:port.\n",
    );
    match arguments.run_bind_address {
        Some(address) => contents.push_str(&format!(
            "run_bind_address = {}\n",
            toml_string(&address.to_string())
        )),
        None => contents.push_str("# run_bind_address = \"127.0.0.1\"\n"),
    }
    contents.push_str(
        "\n# Align Vite/Nuxt/Astro when the command is that CLI. Use \"none\" to disable.\n",
    );
    if let Some(url) = &arguments.ngrok_url {
        crate::ngrok::validate_url(url).map_err(io::Error::other)?;
        if arguments.tunnel.as_deref() != Some("ngrok") {
            return Err(io::Error::other("--ngrok-url requires --tunnel ngrok").into());
        }
        contents.push_str(&format!("ngrok_url = {}\n", toml_string(url)));
    }
    if let Some(domain) = &arguments.cloudflare_domain {
        crate::tunnel::validate_domain(domain).map_err(io::Error::other)?;
        if arguments.tunnel.as_deref() != Some("cloudflare") {
            return Err(
                io::Error::other("--cloudflare-domain requires --tunnel cloudflare").into(),
            );
        }
        contents.push_str(&format!("cloudflare_domain = {}\n", toml_string(domain)));
    }
    if arguments.overwrite_dns {
        if arguments.tunnel.as_deref() != Some("cloudflare") {
            return Err(io::Error::other("--overwrite-dns requires --tunnel cloudflare").into());
        }
        contents.push_str("overwrite_dns = true\n");
    }
    if arguments.tunnel.is_some() || arguments.no_tunnel {
        contents.push_str(&format!(
            "tunnel = {}\n",
            toml_string(if arguments.no_tunnel {
                "none"
            } else {
                arguments.tunnel.as_deref().unwrap_or("none")
            })
        ));
    }
    match arguments.framework.as_deref() {
        Some(framework) => contents.push_str(&format!("framework = {}\n", toml_string(framework))),
        None => contents.push_str("# framework = \"vite\"\n"),
    }
    Ok(contents)
}

fn workspace_config_template(arguments: &InitArgs, directory: &Path) -> crate::Result<String> {
    if arguments.local {
        if !arguments.command.is_empty()
            || arguments.no_tls
            || arguments.tunnel.is_some()
            || arguments.overwrite_dns
            || arguments.no_tunnel
            || arguments.lan
            || arguments.no_lan
            || arguments.app_port.is_some()
            || arguments.strict_port
            || arguments.readiness_warn_after.is_some()
            || arguments.run_bind_address.is_some()
            || arguments.framework.is_some()
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput,
                "workspace local app overrides must be written in [[apps]] entries; use init --local for root name/worktree options").into());
        }
        let mut contents = String::from("format_version = 2\n\n");
        if let Some(name) = &arguments.name {
            contents.push_str(&format!(
                "name = {}\n\n",
                toml_string(&crate::config::project_name(name)?)
            ));
        }
        contents.push_str(&worktree_config_template(arguments)?);
        return Ok(contents);
    }
    let name = match arguments.name.as_deref() {
        Some(name) => crate::config::project_name(name)?,
        None => crate::config::infer_project_name(directory)?,
    };
    let command = if arguments.command.is_empty() {
        vec![
            OsString::from("pnpm"),
            OsString::from("run"),
            OsString::from("dev"),
        ]
    } else {
        arguments.command.clone()
    };
    let command = command
        .iter()
        .map(|value| {
            value
                .to_str()
                .map(|value| toml::Value::String(value.to_owned()))
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "project commands must contain valid UTF-8",
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut contents = format!(
        "format_version = 2\nname = {}\n\n{}# Add one [[apps]] entry per application. Paths are relative to this file.\n[[apps]]\nid = \"web\"\ndir = \".\"\ncommand = {}\n",
        toml_string(&name),
        worktree_config_template(arguments)?,
        toml::Value::Array(command)
    );
    if let Some(url) = &arguments.ngrok_url {
        crate::ngrok::validate_url(url).map_err(io::Error::other)?;
        if arguments.tunnel.as_deref() != Some("ngrok") {
            return Err(io::Error::other("--ngrok-url requires --tunnel ngrok").into());
        }
        contents.push_str(&format!("ngrok_url = {}\n", toml_string(url)));
    }
    if let Some(domain) = &arguments.cloudflare_domain {
        crate::tunnel::validate_domain(domain).map_err(io::Error::other)?;
        if arguments.tunnel.as_deref() != Some("cloudflare") {
            return Err(
                io::Error::other("--cloudflare-domain requires --tunnel cloudflare").into(),
            );
        }
        contents.push_str(&format!("cloudflare_domain = {}\n", toml_string(domain)));
    }
    if arguments.overwrite_dns {
        if arguments.tunnel.as_deref() != Some("cloudflare") {
            return Err(io::Error::other("--overwrite-dns requires --tunnel cloudflare").into());
        }
        contents.push_str("overwrite_dns = true\n");
    }
    if arguments.tunnel.is_some() || arguments.no_tunnel {
        contents.push_str(&format!(
            "tunnel = {}\n",
            toml_string(if arguments.no_tunnel {
                "none"
            } else {
                arguments.tunnel.as_deref().unwrap_or("none")
            })
        ));
    }
    if arguments.no_tls {
        contents.push_str("tls = false\n");
    }
    if arguments.lan || arguments.no_lan {
        contents.push_str(&format!("lan = {}\n", arguments.lan));
    }
    if let Some(port) = arguments.app_port {
        contents.push_str(&format!("app_port = {port}\n"));
    }
    if arguments.strict_port {
        contents.push_str("strict_port = true\n");
    }
    if let Some(seconds) = arguments.readiness_warn_after {
        contents.push_str(&format!("readiness_warn_after_seconds = {seconds}\n"));
    }
    if let Some(address) = arguments.run_bind_address {
        contents.push_str(&format!(
            "run_bind_address = {}\n",
            toml_string(&address.to_string())
        ));
    }
    if let Some(framework) = &arguments.framework {
        contents.push_str(&format!("framework = {}\n", toml_string(framework)));
    }
    contents.push_str("\n# Example: env = { API_URL = \"${api.url}\" }\n");
    Ok(contents)
}

fn worktree_config_template(arguments: &InitArgs) -> crate::Result<String> {
    let setting = crate::worktree::setting(&arguments.worktree, arguments.no_worktree, None);
    let value = match setting {
        Some(crate::worktree::Setting::Enabled(value)) => format!("worktree = {value}"),
        Some(crate::worktree::Setting::Named(label)) => format!(
            "worktree = {}",
            toml_string(&crate::worktree::validate_label(&label)?)
        ),
        None => "# worktree = true".into(),
    };
    Ok(format!(
        "# Isolate Git worktrees: true = automatic, false = disabled, or a DNS label.\n# Use nook.local.toml for a worktree-specific override, e.g. worktree = \"agent-a\".\n{value}\n\n"
    ))
}

fn toml_string(value: &str) -> String {
    toml::Value::String(value.to_owned()).to_string()
}

fn write_project_config(path: &Path, contents: &[u8], force: bool) -> io::Result<()> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !force {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} already exists; use --force to replace it",
                    path.display()
                ),
            ));
        }
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not a regular file", path.display()),
            ));
        }
    }
    let temporary = path.with_file_name(format!(
        ".{}.{}.tmp",
        path.file_name()
            .unwrap_or_else(|| OsStr::new("nook.toml"))
            .to_string_lossy(),
        uuid::Uuid::new_v4()
    ));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o644);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        if force {
            crate::platform::replace_file(&temporary, path)?;
        } else {
            crate::platform::move_new_file(&temporary, path)?;
        }
        Ok(())
    })();
    if temporary.exists() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn local_config_is_ignored(directory: &Path) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(["check-ignore", "--quiet", "nook.local.toml"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn update_command(
    arguments: UpdateArgs,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> crate::Result<i32> {
    Ok(crate::update::perform(
        arguments.check,
        arguments.force,
        output,
        errors,
    )?)
}

pub(crate) fn completion_script(shell: CompletionShell) -> io::Result<Vec<u8>> {
    let mut script = Vec::new();
    completions_command(CompletionsArgs { shell }, &mut script)?;
    Ok(script)
}

fn completions_command(arguments: CompletionsArgs, output: &mut impl Write) -> io::Result<()> {
    let shell = match arguments.shell {
        CompletionShell::Bash => Shell::Bash,
        CompletionShell::Zsh => Shell::Zsh,
        CompletionShell::PowerShell => Shell::PowerShell,
    };
    let mut command = Cli::command();
    command.set_bin_name("nook");
    command.build();
    // Dynamic scripts must not treat real subcommands as `nook <name> run` shortcuts.
    let subcommands: Vec<_> = command
        .get_subcommands()
        .flat_map(|subcommand| {
            std::iter::once(subcommand.get_name()).chain(subcommand.get_all_aliases())
        })
        .collect();
    let shell_subcommands = subcommands.join("|");
    let powershell_subcommands = subcommands
        .iter()
        .map(|name| format!("'{name}'"))
        .collect::<Vec<_>>()
        .join(", ");
    if arguments.shell == CompletionShell::PowerShell {
        let mut generated = Vec::new();
        shell.try_generate(&command, &mut generated)?;
        let mut generated = String::from_utf8(generated)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let marker = "\n    $completions.Where{ $_.CompletionText -like \"$wordToComplete*\" }";
        let position = generated.find(marker).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "PowerShell completion template has an unsupported layout",
            )
        })?;
        generated.insert_str(
            position,
            &POWERSHELL_DYNAMIC_COMPLETION.replace("__NOOK_SUBCOMMANDS__", &powershell_subcommands),
        );
        return output.write_all(generated.as_bytes());
    }
    shell.try_generate(&command, output)?;
    match shell {
        Shell::Bash => output.write_all(
            BASH_DYNAMIC_COMPLETION
                .replace("__NOOK_SUBCOMMANDS__", &shell_subcommands)
                .as_bytes(),
        ),
        Shell::Zsh => output.write_all(
            ZSH_DYNAMIC_COMPLETION
                .replace("__NOOK_SUBCOMMANDS__", &shell_subcommands)
                .as_bytes(),
        ),
        _ => Ok(()),
    }
}

fn completion_query_command(kind: CompletionKind, output: &mut impl Write) -> io::Result<()> {
    let Ok(path) = crate::state::state_path() else {
        return Ok(());
    };
    let Some(registry) = crate::state::Store::new(path).load_for_completion() else {
        return Ok(());
    };

    let names = match kind {
        CompletionKind::Runs => registry
            .leases
            .values()
            .filter_map(|lease| completion_name(&lease.hostname))
            .collect::<BTreeSet<_>>(),
        CompletionKind::Aliases => registry
            .aliases
            .values()
            .filter_map(|alias| completion_name(&alias.hostname))
            .collect::<BTreeSet<_>>(),
    };
    for name in names {
        writeln!(output, "{name}")?;
    }
    Ok(())
}

fn completion_name(hostname: &str) -> Option<String> {
    let hostname = crate::config::normalize_hostname(hostname).ok()?;
    Some(
        hostname
            .strip_suffix(".localhost")
            .unwrap_or(&hostname)
            .to_owned(),
    )
}

const BASH_DYNAMIC_COMPLETION: &str = r#"

# Complete names from Nook's local registry without invoking reconciliation
# or Caddy. Errors deliberately produce no dynamic candidates.
_nook_dynamic_candidates() {
    local kind="$1"
    local nook_command="$2"
    local cur="$3"
    local candidate
    while IFS= read -r candidate; do
        if [[ "$candidate" == "$cur"* ]]; then
            COMPREPLY+=("$candidate")
        fi
    done < <(command "$nook_command" __complete "$kind" 2>/dev/null)
}

_nook_dynamic_word() {
    local word="$1"
    local cur="$2"
    if [[ "$word" == "$cur"* ]]; then
        COMPREPLY+=("$word")
    fi
}

_nook_dynamic_name_position() {
    local kind="$1"
    local name_index="$2"
    local word
    while (( name_index <= COMP_CWORD )); do
        if (( name_index == COMP_CWORD )); then
            word="${COMP_WORDS[name_index]}"
            case "$word" in
                --caddy-socket|--caddy-socket=*|--force|-h|--help|--|-*)
                    return 1
                    ;;
                *)
                    return 0
                    ;;
            esac
        fi

        word="${COMP_WORDS[name_index]}"
        case "$word" in
            --caddy-socket)
                (( name_index + 1 == COMP_CWORD )) && return 1
                (( name_index += 2 ))
                ;;
            --caddy-socket=*)
                (( name_index += 1 ))
                ;;
            --force)
                [[ "$kind" == "runs" ]] || return 1
                (( name_index += 1 ))
                ;;
            -h|--help)
                (( name_index += 1 ))
                ;;
            --)
                (( name_index += 1 ))
                ;;
            -*)
                return 1
                ;;
            *)
                return 1
                ;;
        esac
    done
    return 1
}

_nook_dynamic() {
    _nook "$@"

    local command_index=1
    local word
    while (( command_index < COMP_CWORD )); do
        word="${COMP_WORDS[command_index]}"
        case "$word" in
            --caddy-socket)
                (( command_index + 1 >= COMP_CWORD )) && return 0
                (( command_index += 2 ))
                ;;
            --caddy-socket=*)
                (( command_index += 1 ))
                ;;
            --)
                return 0
                ;;
            *)
                break
                ;;
        esac
    done

    (( command_index >= ${#COMP_WORDS[@]} )) && return 0

    local subcommand="${COMP_WORDS[command_index]}"
    local current="${COMP_WORDS[COMP_CWORD]}"
    local nook_command="${COMP_WORDS[0]}"

    if [[ "$subcommand" == "stop" ]] \
        && _nook_dynamic_name_position runs "$((command_index + 1))"; then
        COMPREPLY=()
        _nook_dynamic_candidates runs "$nook_command" "$current"
        return 0
    fi

    local alias_action_index=$((command_index + 1))
    if [[ "$subcommand" == "alias" ]]; then
        while (( alias_action_index < COMP_CWORD )); do
            word="${COMP_WORDS[alias_action_index]}"
            case "$word" in
                --caddy-socket)
                    (( alias_action_index + 1 >= COMP_CWORD )) && return 0
                    (( alias_action_index += 2 ))
                    ;;
                --caddy-socket=*)
                    (( alias_action_index += 1 ))
                    ;;
                *)
                    break
                    ;;
            esac
        done
    fi

    if [[ "$subcommand" == "alias" \
        && "${COMP_WORDS[alias_action_index]}" == "remove" ]] \
        && _nook_dynamic_name_position aliases "$((alias_action_index + 1))"; then
        COMPREPLY=()
        _nook_dynamic_candidates aliases "$nook_command" "$current"
        return 0
    fi

    # `nook <name> run` and `nook alias <name>` are supported shortcuts.
    if (( COMP_CWORD == command_index )); then
        case "$current" in
            -*) ;;
            *) _nook_dynamic_candidates runs "$nook_command" "$current" ;;
        esac
        return 0
    fi

    if [[ "$subcommand" == "alias" ]] \
        && _nook_dynamic_name_position aliases "$((command_index + 1))"; then
        case "$current" in
            set|remove|list|help|-*) ;;
            *) _nook_dynamic_candidates aliases "$nook_command" "$current" ;;
        esac
        return 0
    fi

    case "$subcommand" in
        __NOOK_SUBCOMMANDS__|-*) ;;
        *)
            if (( COMP_CWORD == command_index + 1 )); then
                _nook_dynamic_word run "$current"
            fi
            ;;
    esac
}

if [[ "${BASH_VERSINFO[0]}" -eq 4 && "${BASH_VERSINFO[1]}" -ge 4 || "${BASH_VERSINFO[0]}" -gt 4 ]]; then
    complete -F _nook_dynamic -o nosort -o bashdefault -o default nook
else
    complete -F _nook_dynamic -o bashdefault -o default nook
fi
"#;

const ZSH_DYNAMIC_COMPLETION: &str = r#"

# Complete names from Nook's local registry without invoking reconciliation
# or Caddy. Errors deliberately produce no dynamic candidates.
_nook_dynamic_candidates() {
    local kind="$1"
    local nook_command="${words[1]}"
    local current="$2"
    local -a candidates
    candidates=("${(@f)$(command "$nook_command" __complete "$kind" 2>/dev/null)}")
    local candidate
    for candidate in "${candidates[@]}"; do
        [[ -n "$candidate" && "$candidate" == "$current"* ]] && compadd -Q -- "$candidate"
    done
}

_nook_dynamic_word() {
    local word="$1"
    local current="$2"
    [[ "$word" == "$current"* ]] && compadd -Q -- "$word"
}

_nook_dynamic_name_position() {
    local kind="$1"
    local name_index="$2"
    local word
    while (( name_index <= CURRENT )); do
        if (( name_index == CURRENT )); then
            word="${words[name_index]}"
            case "$word" in
                --caddy-socket|--caddy-socket=*|--force|-h|--help|--|-*)
                    return 1
                    ;;
                *)
                    return 0
                    ;;
            esac
        fi

        word="${words[name_index]}"
        case "$word" in
            --caddy-socket)
                (( name_index + 1 == CURRENT )) && return 1
                (( name_index += 2 ))
                ;;
            --caddy-socket=*)
                (( name_index += 1 ))
                ;;
            --force)
                [[ "$kind" == "runs" ]] || return 1
                (( name_index += 1 ))
                ;;
            -h|--help)
                (( name_index += 1 ))
                ;;
            --)
                (( name_index += 1 ))
                ;;
            -*)
                return 1
                ;;
            *)
                return 1
                ;;
        esac
    done
    return 1
}

_nook_dynamic() {
    local command_index=2
    while (( command_index < CURRENT )); do
        case "${words[command_index]}" in
            --caddy-socket)
                (( command_index + 1 >= CURRENT )) && return 0
                (( command_index += 2 ))
                ;;
            --caddy-socket=*)
                (( command_index += 1 ))
                ;;
            --)
                return 0
                ;;
            *)
                break
                ;;
        esac
    done

    (( command_index >= CURRENT + 1 )) && return 0

    local subcommand="${words[command_index]}"
    local current="${words[CURRENT]}"

    if [[ "$subcommand" == "stop" ]] \
        && _nook_dynamic_name_position runs "$((command_index + 1))"; then
        _nook_dynamic_candidates runs "$current"
        return 0
    fi

    local alias_action_index=$((command_index + 1))
    if [[ "$subcommand" == "alias" ]]; then
        while (( alias_action_index < CURRENT )); do
            case "${words[alias_action_index]}" in
                --caddy-socket)
                    (( alias_action_index + 1 >= CURRENT )) && return 0
                    (( alias_action_index += 2 ))
                    ;;
                --caddy-socket=*)
                    (( alias_action_index += 1 ))
                    ;;
                *)
                    break
                    ;;
            esac
        done
    fi

    if [[ "$subcommand" == "alias" \
        && "${words[alias_action_index]}" == "remove" ]] \
        && _nook_dynamic_name_position aliases "$((alias_action_index + 1))"; then
        _nook_dynamic_candidates aliases "$current"
        return 0
    fi

    _nook "$@"

    # `nook <name> run` and `nook alias <name>` are supported shortcuts.
    if (( CURRENT == command_index )); then
        case "$current" in
            -*) ;;
            *) _nook_dynamic_candidates runs "$current" ;;
        esac
        return 0
    fi

    if [[ "$subcommand" == "alias" ]] \
        && _nook_dynamic_name_position aliases "$((command_index + 1))"; then
        case "$current" in
            set|remove|list|help|-*) ;;
            *) _nook_dynamic_candidates aliases "$current" ;;
        esac
        return 0
    fi

    case "$subcommand" in
        __NOOK_SUBCOMMANDS__|-*) ;;
        *)
            (( CURRENT == command_index + 1 )) && _nook_dynamic_word run "$current"
            ;;
    esac
}

compdef _nook_dynamic nook
"#;

const POWERSHELL_DYNAMIC_COMPLETION: &str = r#"

    # Complete names from Nook's local registry without invoking reconciliation
    # or Caddy. Errors deliberately produce no dynamic candidates.
    $nookWords = @(
        foreach ($element in $commandElements) {
            if ($element -is [StringConstantExpressionAst]) {
                $element.Value
            }
        }
    )
    $currentIndex = $nookWords.Count
    if ($currentIndex -gt 0 -and $nookWords[-1] -eq $wordToComplete) {
        $currentIndex -= 1
    }

    $namePosition = {
        param([string]$kind, [int]$index)
        while ($index -lt $currentIndex) {
            $value = $nookWords[$index]
            if ($value -eq '--caddy-socket') {
                if ($index + 1 -eq $currentIndex) { return $false }
                $index += 2
            } elseif ($value.StartsWith('--caddy-socket=')) {
                $index += 1
            } elseif ($value -eq '--force' -and $kind -eq 'runs') {
                $index += 1
            } elseif ($value -in @('-h', '--help', '--')) {
                $index += 1
            } else {
                return $false
            }
        }
        return -not $wordToComplete.StartsWith('-')
    }

    $commandIndex = 1
    while ($commandIndex -lt $currentIndex) {
        $value = $nookWords[$commandIndex]
        if ($value -eq '--caddy-socket') {
            if ($commandIndex + 1 -eq $currentIndex) { break }
            $commandIndex += 2
        } elseif ($value.StartsWith('--caddy-socket=')) {
            $commandIndex += 1
        } else {
            break
        }
    }

    $dynamicKind = $null
    if ($commandIndex -eq $currentIndex) {
        if (-not $wordToComplete.StartsWith('-')) { $dynamicKind = 'runs' }
    } elseif ($commandIndex -lt $nookWords.Count) {
        $subcommand = $nookWords[$commandIndex]
        if ($subcommand -eq 'stop' -and
            (& $namePosition 'runs' ($commandIndex + 1))) {
            $dynamicKind = 'runs'
        } elseif ($subcommand -eq 'alias') {
            $actionIndex = $commandIndex + 1
            while ($actionIndex -lt $currentIndex) {
                $value = $nookWords[$actionIndex]
                if ($value -eq '--caddy-socket') {
                    if ($actionIndex + 1 -eq $currentIndex) { break }
                    $actionIndex += 2
                } elseif ($value.StartsWith('--caddy-socket=')) {
                    $actionIndex += 1
                } else {
                    break
                }
            }
            if ($actionIndex -lt $nookWords.Count -and
                $nookWords[$actionIndex] -eq 'remove' -and
                (& $namePosition 'aliases' ($actionIndex + 1))) {
                $dynamicKind = 'aliases'
            } elseif ((& $namePosition 'aliases' ($commandIndex + 1)) -and
                $wordToComplete -notin @('set', 'remove', 'list', 'help')) {
                $dynamicKind = 'aliases'
            }
        } elseif ($subcommand -notin @(__NOOK_SUBCOMMANDS__) -and $currentIndex -eq $commandIndex + 1 -and
            'run'.StartsWith($wordToComplete)) {
            $completions += [CompletionResult]::new(
                'run', 'run', [CompletionResultType]::ParameterValue,
                'Run this named route'
            )
        }
    }

    if ($null -ne $dynamicKind -and $nookWords.Count -gt 0) {
        try {
            $nookExecutable = $nookWords[0]
            foreach ($candidate in @(& $nookExecutable __complete $dynamicKind 2>$null)) {
                if ($candidate -and $candidate.StartsWith(
                    $wordToComplete, [StringComparison]::OrdinalIgnoreCase
                )) {
                    $completions += [CompletionResult]::new(
                        $candidate, $candidate, [CompletionResultType]::ParameterValue,
                        'Managed Nook name'
                    )
                }
            }
        } catch {
            # Completion must remain available when the registry cannot be read.
        }
    }
"#;

fn config_command(
    arguments: ConfigArgs,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> crate::Result<()> {
    match arguments.command {
        ConfigCommand::Init(arguments) => {
            let mut config = crate::config::GlobalConfig::default();
            if let Some(socket) = arguments.caddy_socket {
                config.set_caddy_admin(format!("unix/{socket}"));
            }
            let path = crate::config::write_global(&config, arguments.force)?;
            writeln!(output, "created {}", path.display())?;
        }
        ConfigCommand::Show => {
            let config = crate::config::load_global()?;
            warn_output_migration(&config, errors)?;
            write!(output, "{}", crate::config::format_global(&config)?)?;
        }
        ConfigCommand::Path => {
            writeln!(output, "{}", crate::config::global_config_path()?.display())?;
        }
        ConfigCommand::Migrate => {
            let (path, changed) = crate::config::migrate_global()?;
            if changed {
                writeln!(output, "migrated {}", path.display())?;
            } else {
                writeln!(output, "already up to date {}", path.display())?;
            }
        }
        ConfigCommand::Set(arguments) => {
            let path = crate::config::update_global(|config| set_config_value(config, arguments))?;
            writeln!(output, "updated {}", path.display())?;
        }
    }
    Ok(())
}

fn warn_output_migration(
    config: &crate::config::GlobalConfig,
    errors: &mut impl Write,
) -> io::Result<()> {
    if config.output_needs_migration {
        writeln!(
            errors,
            "warning: global configuration is missing [output] settings; run `nook config migrate` to add them, or edit the file manually if it is a symlink"
        )?;
    }
    Ok(())
}

fn set_config_value(
    config: &mut crate::config::GlobalConfig,
    arguments: ConfigSetArgs,
) -> crate::Result<()> {
    let ConfigSetArgs { key, value } = arguments;
    match key {
        ConfigKey::CaddyAdmin => config.set_caddy_admin(value),
        ConfigKey::HttpsServer => config.set_https_server(server_override(value)),
        ConfigKey::HttpServer => config.set_http_server(server_override(value)),
        ConfigKey::RunBindAddress => config.set_run_bind_address(value.parse().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "run-bind-address must be an IP address",
            )
        })?),
        ConfigKey::CaddyLoopbackHost => config.set_caddy_loopback_host(value),
        ConfigKey::CaddyClientIpRanges => config.set_caddy_client_ip_ranges(
            value
                .split(',')
                .map(str::trim)
                .filter(|range| !range.is_empty())
                .map(str::to_owned)
                .collect(),
        ),
        ConfigKey::OutputShow => {
            config.output.show = value
                .split(',')
                .map(str::trim)
                .filter(|category| !category.is_empty())
                .map(|category| {
                    crate::config::OutputUrl::from_str(category, true)
                        .map_err(|reason| io::Error::new(io::ErrorKind::InvalidInput, reason))
                })
                .collect::<io::Result<BTreeSet<_>>>()?;
        }
        ConfigKey::OutputLanIps => {
            config.output.lan_ips = crate::config::LanIpMode::from_str(&value, true)
                .map_err(|reason| io::Error::new(io::ErrorKind::InvalidInput, reason))?;
        }
        ConfigKey::OutputColor => {
            config.output.color = crate::config::ColorMode::from_str(&value, true)
                .map_err(|reason| io::Error::new(io::ErrorKind::InvalidInput, reason))?;
        }
    }
    crate::config::format_global(config)?;
    Ok(())
}

fn server_override(value: String) -> Option<String> {
    (!matches!(value.as_str(), "auto" | "none")).then_some(value)
}

fn ca_export_command(
    arguments: CaExportArgs,
    global: &crate::config::GlobalConfig,
    output: &mut impl Write,
) -> crate::Result<()> {
    let client = crate::caddy::Client::new(&global.caddy_admin)?;
    let (pem, der) = crate::caddy::canonical_local_ca(&client.fetch_local_ca()?)?;
    write_certificate(&arguments.path, pem.as_bytes(), arguments.force)?;
    writeln!(
        output,
        "exported Caddy local CA to {}",
        arguments.path.display()
    )?;
    writeln!(output, "sha256={}", sha256_hex(&der))?;
    Ok(())
}

fn write_certificate(path: &Path, contents: &[u8], force: bool) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !parent.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "certificate parent directory {} does not exist",
                parent.display()
            ),
        ));
    }
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !force {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "{} already exists; use --force to replace it",
                    path.display()
                ),
            ));
        }
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not a regular file", path.display()),
            ));
        }
    }
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "certificate path has no filename",
        )
    })?;
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        name.to_string_lossy(),
        uuid::Uuid::new_v4()
    ));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o644);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        if force {
            crate::platform::replace_file(&temporary, path)?;
        } else {
            crate::platform::move_new_file(&temporary, path)?;
        }
        Ok(())
    })();
    if temporary.exists() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn shows_output(
    settings: &crate::config::OutputSettings,
    verbose: bool,
    category: crate::config::OutputUrl,
) -> bool {
    verbose || settings.show.contains(&category)
}

fn lan_ip_mode(
    settings: &crate::config::OutputSettings,
    verbose: bool,
) -> crate::config::LanIpMode {
    if verbose {
        crate::config::LanIpMode::All
    } else {
        settings.lan_ips
    }
}

fn color_enabled(mode: crate::config::ColorMode, terminal: bool, no_color: bool) -> bool {
    match mode {
        crate::config::ColorMode::Always => true,
        crate::config::ColorMode::Never => false,
        crate::config::ColorMode::Auto => terminal && !no_color,
    }
}

fn write_run_header(
    errors: &mut impl Write,
    hostname: &str,
    port: u16,
    color: bool,
) -> io::Result<()> {
    if color {
        writeln!(
            errors,
            "\x1b[1mnook:\x1b[0m \x1b[1m{hostname}\x1b[0m (port {port})"
        )
    } else {
        writeln!(errors, "nook: {hostname} (port {port})")
    }
}

fn write_output_url(
    errors: &mut impl Write,
    label: &str,
    url: &str,
    color: bool,
) -> io::Result<()> {
    if color {
        writeln!(errors, "  \x1b[36m{label:10}\x1b[0m {url}")
    } else {
        writeln!(errors, "  {label:10} {url}")
    }
}

fn write_lan_output(
    errors: &mut impl Write,
    hostname: &str,
    port: u16,
    bind_address: IpAddr,
    mode: crate::config::LanIpMode,
    color: bool,
) -> io::Result<()> {
    write_output_url(
        errors,
        "lan",
        &format!("http://{}", crate::lan::hostname(hostname)),
        color,
    )?;
    if let Some(alternate) = crate::lan::alternate_hostname(hostname) {
        write_output_url(errors, "lan alt", &format!("http://{alternate}"), color)?;
    }
    match crate::lan::interface_addresses() {
        Ok(addresses) if !addresses.is_empty() => {
            write_lan_addresses(errors, &addresses, bind_address, port, mode, color)
        }
        Ok(_) => writeln!(
            errors,
            "warning: no LAN IPv4 address found; connect to a network to use --lan"
        ),
        Err(error) => writeln!(errors, "warning: cannot list LAN addresses: {error}"),
    }
}

fn write_lan_addresses(
    errors: &mut impl Write,
    addresses: &[(String, std::net::Ipv4Addr)],
    bind_address: IpAddr,
    port: u16,
    mode: crate::config::LanIpMode,
    color: bool,
) -> io::Result<()> {
    if mode == crate::config::LanIpMode::Hidden {
        return Ok(());
    }
    let mut visible = Vec::new();
    let mut hidden = Vec::new();
    let filter_virtual = mode == crate::config::LanIpMode::Auto && bind_address.is_unspecified();
    for (name, address) in addresses {
        let address = *address;
        if bind_address != std::net::IpAddr::V4(address)
            && bind_address != std::net::Ipv4Addr::UNSPECIFIED
        {
            continue;
        }
        if mode == crate::config::LanIpMode::All
            || !filter_virtual
            || !crate::lan::is_virtual_interface(name, address)
        {
            visible.push(address);
        } else {
            hidden.push(address);
        }
    }
    visible.sort_unstable();
    visible.dedup();
    hidden.sort_unstable();
    hidden.dedup();
    hidden.retain(|address| visible.binary_search(address).is_err());
    let hidden = hidden.len();
    for (index, address) in visible.iter().enumerate() {
        write_output_url(
            errors,
            if index == 0 { "lan ips" } else { "" },
            &format!("http://{address}:{port}"),
            color,
        )?;
    }
    if hidden > 0 {
        let noun = if hidden == 1 {
            "interface"
        } else {
            "interfaces"
        };
        write_output_url(
            errors,
            if visible.is_empty() { "lan ips" } else { "" },
            &if visible.is_empty() {
                format!("{hidden} {noun} hidden (--verbose)")
            } else {
                format!("+{hidden} more {noun} (--verbose)")
            },
            color,
        )?;
    }
    Ok(())
}

fn run_command(
    mut arguments: RunArgs,
    global: &crate::config::GlobalConfig,
    errors: &mut impl Write,
    color: bool,
) -> crate::Result<i32> {
    let current_directory = std::env::current_dir()?;
    let runner_command = if arguments.runner {
        if arguments.command.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "--runner requires a root dev command after --",
            )
            .into());
        }
        // The CLI command belongs to the runner, never to individual apps.
        Some(std::mem::take(&mut arguments.command))
    } else {
        None
    };
    if let Some(workspace) =
        crate::workspace_config::load(&arguments, &current_directory, global.run_bind_address)?
    {
        reconcile_before_command(global, errors)?;
        return run_workspace_command(
            workspace,
            arguments.only.as_deref(),
            runner_command.as_deref(),
            global,
            errors,
        );
    }
    if arguments.runner {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--runner requires a format_version = 2 workspace configuration",
        )
        .into());
    }
    if arguments.only.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--only requires a format_version = 2 workspace configuration",
        )
        .into());
    }
    warn_output_migration(global, errors)?;
    let config =
        crate::config::resolve_run(&arguments, &current_directory, global.run_bind_address)?;
    if config.tunnel {
        if config.ngrok {
            crate::ngrok::preflight()?;
        } else {
            crate::tunnel::preflight()?;
        }
    }
    reconcile_before_command(global, errors)?;
    if let Some(path) = &config.ignored_local_config {
        writeln!(
            errors,
            "warning: ignoring local configuration {}; add --local to apply it",
            path.display()
        )?;
    }
    let store = state_store()?;
    let tailscale = config
        .tailscale
        .then(crate::tailscale::Client::from_environment)
        .map(|client| client.with_funnel(config.funnel));
    if let Some(client) = &tailscale {
        crate::tailscale::reachable_bind_address(config.bind_address)?;
        client.require_ready()?;
    }
    with_caddy_routes(
        global,
        config.tls || (config.tunnel && !config.ngrok),
        !config.tls || config.lan,
        |routes| {
            if config.lan {
                routes.require_lan_listener()?;
            }
            let mut exposure = tailscale.as_ref().map(crate::tailscale::ServeExposure::new);
            let mut running = match &mut exposure {
                Some(exposure) => {
                    crate::process::start_exposed_run(&config, &store, routes, exposure)?
                }
                None => crate::process::start_run(&config, &store, routes)?,
            };
            let registration = exposure.and_then(|exposure| exposure.registration);
            let scheme = if config.tls { "https" } else { "http" };
            write_run_header(errors, &running.hostname, running.port, color)?;
            if shows_output(
                &global.output,
                arguments.verbose,
                crate::config::OutputUrl::Local,
            ) {
                write_output_url(
                    errors,
                    "local",
                    &format!("{scheme}://{}", running.hostname),
                    color,
                )?;
            }
            if config.lan
                && shows_output(
                    &global.output,
                    arguments.verbose,
                    crate::config::OutputUrl::Lan,
                )
            {
                write_lan_output(
                    errors,
                    &running.hostname,
                    running.port,
                    config.bind_address,
                    lan_ip_mode(&global.output, arguments.verbose),
                    color,
                )?;
            }
            if let (Some(url), Some(flavor)) =
                (running.tunnel_url.as_deref(), running.tunnel_flavor)
            {
                if shows_output(
                    &global.output,
                    arguments.verbose,
                    crate::config::OutputUrl::Public,
                ) {
                    write_output_url(
                        errors,
                        "public",
                        &format!("{url}{}", flavor.suffix()),
                        color,
                    )?;
                } else {
                    write_output_url(
                        errors,
                        "public",
                        "internet tunnel active; URL hidden by output.show (--verbose to display)",
                        color,
                    )?;
                }
            }
            if let Some(registration) = registration.as_ref() {
                let show_tailnet = shows_output(
                    &global.output,
                    arguments.verbose,
                    crate::config::OutputUrl::Tailscale,
                );
                if config.funnel && !show_tailnet {
                    write_output_url(
                        errors,
                        "tailscale",
                        "public Funnel active; URL hidden by output.show (--verbose to display)",
                        color,
                    )?;
                } else if config.funnel || show_tailnet {
                    let exposure = if config.funnel {
                        " (public Funnel)"
                    } else {
                        " (tailnet only)"
                    };
                    write_output_url(
                        errors,
                        "tailscale",
                        &format!("{}{exposure}", registration.url),
                        color,
                    )?;
                }
            }
            if let Some(warning) = &running.warning {
                writeln!(errors, "warning: {warning}")?;
            }
            for warning in registration
                .iter()
                .flat_map(|registration| &registration.warnings)
            {
                writeln!(errors, "warning: {warning}")?;
            }
            // Registration happens before displaced owners leave the registry.
            // Withdraw their Serve registrations once the replacement is recorded.
            if config.force {
                for warning in converge_tailscale_now(&store) {
                    writeln!(errors, "warning: {warning}")?;
                }
            }
            refresh_following_aliases(&store, routes, &running.hostname, errors)?;
            let _ready = running.wait_for_readiness(&store, |warning| {
                let _ = writeln!(errors, "warning: {warning}");
            })?;
            let outcome = running.finish(&store, routes)?;
            for warning in outcome.warnings {
                writeln!(errors, "warning: {warning}")?;
            }
            if registration.is_some() {
                for warning in converge_tailscale_now(&store) {
                    writeln!(errors, "warning: {warning}")?;
                }
            }
            Ok(outcome.exit_code)
        },
    )
}

fn run_workspace_command(
    workspace: crate::workspace_config::ResolvedWorkspaceConfig,
    only: Option<&str>,
    runner_command: Option<&[OsString]>,
    global: &crate::config::GlobalConfig,
    errors: &mut impl Write,
) -> crate::Result<i32> {
    let selected: Vec<_> = workspace
        .apps
        .iter()
        .filter(|app| only.is_none_or(|id| id == app.id))
        .collect();
    let ngrok: Vec<_> = selected.iter().filter(|app| app.config.ngrok).collect();
    if ngrok.len() > 1 && ngrok.iter().any(|app| app.config.ngrok_url.is_none()) {
        return Err(io::Error::other("multiple ngrok apps require distinct explicit ngrok_url values; use --only for the account dev domain").into());
    }
    let urls: BTreeSet<_> = ngrok
        .iter()
        .filter_map(|app| app.config.ngrok_url.as_ref())
        .collect();
    if urls.len()
        != ngrok
            .iter()
            .filter(|app| app.config.ngrok_url.is_some())
            .count()
    {
        return Err(
            io::Error::other("ngrok apps must have distinct URLs (pooling is disabled)").into(),
        );
    }
    if !ngrok.is_empty() {
        crate::ngrok::preflight()?;
    }
    if selected
        .iter()
        .any(|app| app.config.tunnel && !app.config.ngrok)
    {
        crate::tunnel::preflight()?;
    }
    let prepared = crate::workspace::prepare(workspace, only)?;
    let https = prepared
        .apps
        .iter()
        .any(|app| app.app.config.tls || (app.app.config.tunnel && !app.app.config.ngrok));
    let http = prepared
        .apps
        .iter()
        .any(|app| !app.app.config.tls || app.app.config.lan);
    let lan = prepared.apps.iter().any(|app| app.app.config.lan);
    let store = state_store()?;
    writeln!(
        errors,
        "nook: workspace={} group_id={}",
        prepared.root.display(),
        prepared.group_id
    )?;
    with_caddy_routes(global, https, http, |routes| {
        if lan {
            routes.require_lan_listener()?;
        }
        for app in &prepared.apps {
            let config = &app.app.config;
            writeln!(
                errors,
                "nook: app={} domain={} url={}://{} port={}",
                app.app.id,
                config.hostname,
                if config.tls { "https" } else { "http" },
                config.hostname,
                app.port
            )?;
            if config.lan {
                writeln!(
                    errors,
                    "nook: app={} lan_url=http://{}",
                    app.app.id,
                    crate::lan::hostname(&config.hostname)
                )?;
                if let Some(alternate) = crate::lan::alternate_hostname(&config.hostname) {
                    writeln!(
                        errors,
                        "nook: app={} lan_alt_url=http://{alternate}",
                        app.app.id
                    )?;
                }
            }
            if let Some(path) = &config.ignored_local_config {
                writeln!(
                    errors,
                    "warning: ignoring local configuration {}; add --local to apply it",
                    path.display()
                )?;
            }
        }
        if let Some(command) = runner_command {
            let outcome = prepared.run_runner(command, &store, routes, |warning| {
                let _ = writeln!(errors, "warning: {warning}");
            })?;
            for warning in outcome.warnings {
                writeln!(errors, "warning: {warning}")?;
            }
            return Ok(outcome.exit_code);
        }
        let hostnames: Vec<_> = prepared
            .apps
            .iter()
            .map(|app| app.app.config.hostname.clone())
            .collect();
        let mut running = prepared.start(&store, routes)?;
        for hostname in &hostnames {
            refresh_following_aliases(&store, routes, hostname, errors)?;
        }
        for (id, app) in &running.apps {
            if let Some(warning) = &app.warning {
                let _ = writeln!(errors, "warning: [{id}] {warning}");
            }
        }
        let outcome = running.finish(&store, routes, |warning| {
            let _ = writeln!(errors, "warning: {warning}");
        })?;
        for warning in outcome.warnings {
            writeln!(errors, "warning: {warning}")?;
        }
        Ok(outcome.exit_code)
    })
}

fn stop_command(arguments: StopArgs, output: &mut impl Write) -> crate::Result<()> {
    let hostname = crate::config::normalize_hostname(&arguments.name)?;
    let store = state_store()?;
    let cancelled = store.mutate(|registry| {
        let mut cancelled = false;
        for entry in registry
            .preparing
            .values_mut()
            .filter(|entry| entry.hostname == hostname)
        {
            entry.cancelled = true;
            cancelled = true;
        }
        for entry in registry
            .tunnels
            .values_mut()
            .filter(|entry| entry.hostname == hostname)
        {
            entry.phase = crate::tunnel::Phase::Stopping;
        }
        Ok(cancelled)
    })?;
    if cancelled
        && !store
            .load()?
            .leases
            .values()
            .any(|lease| lease.hostname == hostname)
    {
        writeln!(output, "cancelled startup of {hostname}")?;
        return Ok(());
    }
    let mut system = crate::process::NativeStopSystem;
    let signal = crate::process::stop_managed(&store, &hostname, arguments.force, &mut system)?;
    let signal_name = match signal {
        #[cfg(unix)]
        crate::process::ProcessSignal::Terminate => "SIGTERM",
        #[cfg(unix)]
        crate::process::ProcessSignal::Kill => "SIGKILL",
        #[cfg(windows)]
        crate::process::ProcessSignal::Terminate => "CTRL_BREAK",
        #[cfg(windows)]
        crate::process::ProcessSignal::Kill => "forced termination",
        crate::process::ProcessSignal::Interrupt => "interrupt",
    };
    writeln!(output, "sent {signal_name} to {hostname}")?;
    Ok(())
}

fn set_alias_command(
    arguments: AliasSetArgs,
    global: &crate::config::GlobalConfig,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> crate::Result<()> {
    let hostname = crate::config::normalize_hostname(&arguments.name)?;
    let store = crate::state::Store::new(crate::state::state_path()?);
    let (target, run) = resolve_alias_target(&arguments.target, &store.load()?)?;
    if arguments.follow && run.is_none() {
        return Err(io::Error::other("--follow requires the name of a running Nook run").into());
    }
    let upstream = crate::caddy::normalize_upstream(&target)?;
    let scheme = match upstream.url.scheme() {
        "https" => crate::state::Scheme::Https,
        _ => crate::state::Scheme::Http,
    };
    let request = crate::reconcile::AliasRequest {
        hostname,
        target: upstream.url.to_string(),
        scheme,
        tls: !arguments.no_tls,
        preserve_host: arguments.preserve_host,
        force: arguments.force,
        follows: run.filter(|_| arguments.follow),
    };
    let tailscale = (arguments.tailscale || arguments.funnel)
        .then(crate::tailscale::Client::from_environment)
        .map(|client| client.with_funnel(arguments.funnel));
    if let Some(client) = &tailscale {
        crate::tailscale::serve_target(&request.target)?;
        client.require_ready()?;
    }
    with_caddy_routes(global, request.tls, !request.tls, |routes| {
        let (outcome, registration) =
            crate::reconcile::set_alias_with(&store, routes, request, |operations, alias| {
                tailscale
                    .as_ref()
                    .map(|client| {
                        client.register(
                            operations,
                            &store,
                            alias.id,
                            &alias.hostname,
                            &alias.target,
                            crate::process::lease_liveness,
                        )
                    })
                    .transpose()
                    .map_err(crate::Error::from)
            })?;
        for warning in outcome.warnings {
            writeln!(errors, "warning: {warning}")?;
        }
        for warning in converge_tailscale_now(&store) {
            writeln!(errors, "warning: {warning}")?;
        }
        let alias = outcome.alias;
        writeln!(output, "{} -> {}", alias.hostname, alias.target)?;
        if let Some(registration) = registration {
            if arguments.funnel {
                writeln!(
                    output,
                    "exposure=public (Tailscale Funnel; accessible from the internet)"
                )?;
            }
            for warning in &registration.warnings {
                writeln!(errors, "warning: {warning}")?;
            }
            writeln!(output, "{} -> {}", registration.url, alias.target)?;
        }
        Ok(())
    })
}

/// Resolves an alias target naming a Nook route (`api`, `api.localhost` or
/// `https://api.localhost`) to that route's current upstream. Tailscale Serve
/// cannot proxy to a `.localhost` name, and Caddy should not loop through itself.
/// Ports and other URLs are returned unchanged. The second value is the run
/// hostname when the target named a run, which `--follow` records.
fn resolve_alias_target(
    target: &str,
    registry: &crate::state::Registry,
) -> crate::Result<(String, Option<String>)> {
    let unchanged = || Ok((target.to_owned(), None));
    if target.bytes().all(|byte| byte.is_ascii_digit()) {
        return unchanged();
    }
    let is_url = target.contains("://");
    let name = target
        .strip_prefix("https://")
        .or_else(|| target.strip_prefix("http://"))
        .unwrap_or(target);
    let name = name.strip_suffix('/').unwrap_or(name);
    if is_url && (name.len() == target.len() || !name.ends_with(".localhost")) {
        return unchanged();
    }
    let Ok(hostname) = crate::config::normalize_hostname(name) else {
        return unchanged();
    };
    let upstream = registry
        .leases
        .values()
        .find(|lease| lease.hostname == hostname)
        .map(|lease| (lease.target.clone(), Some(hostname.clone())))
        .or_else(|| {
            registry
                .aliases
                .values()
                .find(|alias| alias.hostname == hostname)
                .map(|alias| (alias.target.clone(), None))
        });
    match upstream {
        Some(upstream) => Ok(upstream),
        // An explicit URL keeps its previous meaning when no route matches.
        None if is_url => unchanged(),
        None => Err(io::Error::other(format!(
            "no Nook run or alias named {hostname}; start it first or pass a port or URL"
        ))
        .into()),
    }
}

fn remove_alias_command(
    arguments: AliasRemoveArgs,
    global: &crate::config::GlobalConfig,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> crate::Result<()> {
    let hostname = crate::config::normalize_hostname(&arguments.name)?;
    let store = crate::state::Store::new(crate::state::state_path()?);
    if crate::compose::claims(&store.load()?, &hostname) {
        return Err(io::Error::other("hostname belongs to Compose; use nook compose down").into());
    }
    let aliases = crate::reconcile::list_aliases(&store)?;
    let Some(alias) = aliases.iter().find(|alias| alias.hostname == hostname) else {
        writeln!(output, "alias {hostname} is not configured")?;
        return Ok(());
    };
    with_caddy_routes(global, alias.tls, !alias.tls, |routes| {
        for warning in crate::reconcile::remove_alias(&store, routes, &hostname)? {
            writeln!(errors, "warning: {warning}")?;
        }
        for warning in converge_tailscale_now(&store) {
            writeln!(errors, "warning: {warning}")?;
        }
        writeln!(output, "removed {hostname}")?;
        Ok(())
    })
}

fn list_alias_command(output: &mut impl Write) -> crate::Result<()> {
    let store = crate::state::Store::new(crate::state::state_path()?);
    for alias in crate::reconcile::list_aliases(&store)? {
        write!(output, "{} -> {}", alias.hostname, alias.target)?;
        if let Some(run) = &alias.follows {
            write!(output, " (follows {run})")?;
        }
        writeln!(output)?;
    }
    Ok(())
}

/// Re-points aliases set with `--follow` at a run's current upstream. Failures
/// are warnings: the run itself must not fail because of an alias.
fn refresh_following_aliases(
    store: &crate::state::Store,
    routes: &mut impl crate::reconcile::RouteBackend,
    hostname: &str,
    errors: &mut impl Write,
) -> io::Result<()> {
    let Ok(registry) = store.load() else {
        return Ok(());
    };
    let Some(target) = registry
        .leases
        .values()
        .find(|lease| lease.hostname == hostname)
        .and_then(|lease| crate::caddy::normalize_upstream(&lease.target).ok())
        .map(|upstream| upstream.url.to_string())
    else {
        return Ok(());
    };
    for alias in registry
        .aliases
        .values()
        .filter(|alias| alias.follows.as_deref() == Some(hostname) && alias.target != target)
    {
        match retarget_alias(store, routes, alias, &target) {
            Ok(()) => writeln!(
                errors,
                "nook: alias {} -> {target} (follow)",
                alias.hostname
            )?,
            Err(error) => writeln!(
                errors,
                "warning: cannot update alias {}: {error}",
                alias.hostname
            )?,
        }
    }
    Ok(())
}

fn retarget_alias(
    store: &crate::state::Store,
    routes: &mut impl crate::reconcile::RouteBackend,
    alias: &crate::state::Alias,
    target: &str,
) -> crate::Result<()> {
    let _operations = store.lock_operations()?;
    routes
        .ensure(&crate::reconcile::RouteSpec {
            public_host: None,
            lan: false,
            owner_id: alias.id,
            hostname: alias.hostname.clone(),
            target: target.to_owned(),
            scheme: alias.scheme,
            tls: alias.tls,
            replace_existing: false,
            preserve_host: alias.preserve_host,
        })
        .map_err(crate::reconcile::AliasError::Route)?;
    let exposed = store.mutate(|registry| {
        if let Some(stored) = registry.aliases.values_mut().find(|a| a.id == alias.id) {
            stored.target = target.to_owned();
        }
        Ok(registry
            .tailscale
            .registrations
            .values()
            .any(|registration| registration.owner_id == alias.id))
    })?;
    if exposed {
        crate::tailscale::Client::from_environment().retarget(store, alias.id, target)?;
    }
    Ok(())
}

fn list_command(output: &mut impl Write) -> crate::Result<()> {
    let registry = state_store()?.load()?;
    write_registry_list(&registry, output)
}

fn write_registry_list(
    registry: &crate::state::Registry,
    output: &mut impl Write,
) -> crate::Result<()> {
    write_tunnels(registry, output)?;
    let mut leases: Vec<_> = registry.leases.values().collect();
    leases.sort_by(|left, right| left.hostname.cmp(&right.hostname));
    for lease in leases {
        let state = match lease.state {
            crate::state::LeaseState::Starting => "starting",
            crate::state::LeaseState::Ready => "ready",
        };
        write!(output, "run\t{state}\t{}\t{}", lease.hostname, lease.target)?;
        if let Some(group_id) = lease.group_id {
            write!(output, "\tgroup={group_id}")?;
        }
        write_tailscale_columns(registry, lease.id, &lease.hostname, lease.tls, output)?;
    }
    crate::compose::write_status(registry, output)?;
    for alias in registry.aliases.values() {
        write!(
            output,
            "alias\tpersistent\t{}\t{}",
            alias.hostname, alias.target
        )?;
        write_tailscale_columns(registry, alias.id, &alias.hostname, alias.tls, output)?;
    }
    Ok(())
}

/// Tailscale-exposed entries also list their local and tailnet URLs.
fn write_tailscale_columns(
    registry: &crate::state::Registry,
    owner_id: uuid::Uuid,
    hostname: &str,
    tls: bool,
    output: &mut impl Write,
) -> crate::Result<()> {
    match crate::tailscale::recorded_url(registry, owner_id) {
        Some(url) => {
            let scheme = if tls { "https" } else { "http" };
            write!(output, "\t{scheme}://{hostname}\t{url}")?;
            if registry
                .tailscale
                .registrations
                .values()
                .any(|registration| registration.owner_id == owner_id && registration.funnel)
            {
                write!(output, "\tpublic")?;
            }
            writeln!(output)?;
        }
        None => writeln!(output)?,
    }
    Ok(())
}

fn tailscale_status_command(output: &mut impl Write, errors: &mut impl Write) -> crate::Result<()> {
    let store = state_store()?;
    let client = crate::tailscale::Client::from_environment();
    for warning in converge_tailscale_now(&store) {
        writeln!(errors, "warning: {warning}")?;
    }
    let diagnosis = client.diagnose();
    let registry = store.load()?;
    let unknown = "unknown";
    writeln!(
        output,
        "client\t{}",
        diagnosis.version.as_deref().unwrap_or("unavailable")
    )?;
    let daemon = match (&diagnosis.backend_state, &diagnosis.result) {
        (Some(_), _) => "reachable",
        (None, Err(crate::tailscale::Error::DaemonUnavailable(_))) => "unreachable",
        (None, _) => unknown,
    };
    writeln!(output, "tailscaled\t{daemon}")?;
    writeln!(
        output,
        "backend\t{}",
        diagnosis.backend_state.as_deref().unwrap_or(unknown)
    )?;
    let https = match diagnosis.https_enabled {
        Some(true) => "enabled",
        Some(false) => "disabled",
        None => unknown,
    };
    writeln!(output, "https\t{https}")?;
    writeln!(
        output,
        "dns_name\t{}",
        diagnosis.dns_name.as_deref().unwrap_or(unknown)
    )?;
    writeln!(
        output,
        "exposure\tprivate tailnet Serve; public internet Funnel with --funnel or funnel = true"
    )?;
    let mut public_port = None;
    for observed in client.observe(&registry, &diagnosis) {
        let state = match observed.observation {
            Some(crate::tailscale::Observation::Owned) if observed.registration.funnel => {
                "active-public"
            }
            Some(crate::tailscale::Observation::Owned) => "active",
            Some(crate::tailscale::Observation::Public) => {
                public_port.get_or_insert(observed.port);
                "public"
            }
            Some(crate::tailscale::Observation::Absent) => "missing",
            Some(crate::tailscale::Observation::Foreign) => "foreign",
            None => "pending",
        };
        writeln!(
            output,
            "registration\t{}\t{}\t{}\t{}\t{state}",
            observed.port,
            observed.registration.hostname,
            observed.registration.target,
            observed.url.as_deref().unwrap_or(unknown)
        )?;
    }
    diagnosis.result?;
    if let Some(dns_name) = diagnosis.dns_name.as_deref() {
        crate::tailscale::check_identity(&registry, dns_name)?;
    }
    if let Some(port) = public_port {
        return Err(crate::tailscale::Error::FunnelEnabled(port).into());
    }
    Ok(())
}

fn status_command(
    global: &crate::config::GlobalConfig,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> crate::Result<()> {
    let registry = state_store()?.load()?;
    write_tunnels(&registry, output)?;
    let client = crate::caddy::Client::new(&global.caddy_admin)?;
    let config = client.fetch_config()?;
    let selection = available_servers(global, &config)?;
    let inspection = crate::caddy::inspect_managed(&config, &selection)?;
    crate::compose::write_status(&registry, output)?;
    writeln!(output, "caddy\tok")?;
    writeln!(output, "run_bind_address\t{}", global.run_bind_address)?;
    writeln!(
        output,
        "caddy_loopback_host\t{}",
        global.caddy_loopback_host
    )?;
    writeln!(
        output,
        "caddy_client_ip_ranges\t{}",
        global.caddy_client_ip_ranges.join(",")
    )?;
    writeln!(
        output,
        "https_server\t{}",
        selection.https.as_deref().unwrap_or("not required")
    )?;
    writeln!(
        output,
        "http_server\t{}",
        selection.http.as_deref().unwrap_or("not required")
    )?;
    writeln!(
        output,
        "https_container\t{}",
        if inspection.https_container {
            "present"
        } else {
            "absent"
        }
    )?;
    writeln!(
        output,
        "http_container\t{}",
        if inspection.http_container {
            "present"
        } else {
            "absent"
        }
    )?;
    let drift = drift_messages(&registry, &inspection);
    writeln!(
        output,
        "drift\t{}",
        if drift.is_empty() {
            "clean"
        } else {
            "detected"
        }
    )?;
    for warning in drift {
        writeln!(errors, "warning: {warning}")?;
    }
    let local_ca = client.fetch_local_ca()?;
    let (_, local_ca_der) = crate::caddy::canonical_local_ca(&local_ca)?;
    writeln!(output, "local_ca_sha256\t{}", sha256_hex(&local_ca_der))?;
    let trusted = crate::caddy::local_ca_is_trusted(&local_ca)?;
    writeln!(
        output,
        "local_ca\t{}",
        if trusted { "trusted" } else { "not trusted" }
    )?;
    if !trusted {
        writeln!(
            errors,
            "warning: Caddy's local CA is not trusted; export it with `nook ca export caddy-local-ca.pem` and install it explicitly (native Caddy users may run `{}`)",
            client.trust_command(),
        )?;
    }
    Ok(())
}

fn prune_command(
    global: &crate::config::GlobalConfig,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> crate::Result<()> {
    let store = state_store()?;
    for warning in crate::tunnel::revoke_orphans(&store)? {
        writeln!(errors, "warning: {warning}")?;
    }
    let operations = store.lock_operations()?;
    let registry = store.load()?;
    let client = crate::caddy::Client::new(&global.caddy_admin)?;
    let config = client.fetch_config()?;
    let selection = available_servers(global, &config)?;
    let inspection = crate::caddy::inspect_managed(&config, &selection)?;
    let mut routes = crate::caddy::ManagedCaddyRoutes {
        client: &client,
        https_server: selection.https.as_deref(),
        http_server: selection.http.as_deref(),
        loopback_host: &global.caddy_loopback_host,
        client_ip_ranges: &global.caddy_client_ip_ranges,
    };
    let expected = expected_routes(&registry);
    let mut removed_orphans = 0;
    for observed in inspection.routes {
        if !expected.iter().any(|(id, _, _)| *id == observed.owner_id) {
            match routes.remove_if_owned(&observed.hostname, observed.owner_id, observed.tls) {
                Ok(()) => removed_orphans += 1,
                Err(error) => writeln!(
                    errors,
                    "warning: cleanup of {} is pending: {error}",
                    observed.hostname
                )?,
            }
        }
    }
    let report = reconcile_and_record(&store, &mut routes, &selection)?;
    for warning in &report.warnings {
        writeln!(errors, "warning: {warning}")?;
    }
    let tailscale = converge_tailscale(&operations, &store);
    for warning in &tailscale.warnings {
        writeln!(errors, "warning: {warning}")?;
    }
    writeln!(
        output,
        "restored={} removed_dead={} removed_orphans={} completed_operations={} tailscale_restored={} tailscale_removed={}",
        report.restored,
        report.removed_dead_leases,
        removed_orphans,
        report.completed_operations,
        tailscale.restored,
        tailscale.removed
    )?;
    Ok(())
}

pub(crate) fn reconcile_before_command(
    global: &crate::config::GlobalConfig,
    errors: &mut impl Write,
) -> crate::Result<()> {
    let store = state_store()?;
    for warning in crate::tunnel::revoke_orphans(&store)? {
        writeln!(errors, "warning: {warning}")?;
    }
    let operations = store.lock_operations()?;
    let registry = store.load()?;
    let client = crate::caddy::Client::new(&global.caddy_admin)?;
    let config = client.fetch_config()?;
    let mut protocols: BTreeSet<_> = expected_routes(&registry)
        .into_iter()
        .map(|(_, _, tls)| tls)
        .collect();
    for operation in &registry.pending_operations {
        use crate::state::PendingOperationKind::*;
        match operation.kind {
            InstallRoute { tls, .. }
            | RestoreRoute { tls, .. }
            | RemoveRoute { tls, .. }
            | StartProcess { tls, .. } => {
                protocols.insert(tls);
            }
            FinalizeLease { .. } => {}
        }
    }
    let mut selection = crate::caddy::ServerSelection {
        https: None,
        http: None,
    };
    for tls in protocols {
        match select_servers(global, &config, tls, !tls) {
            Ok(selected) => {
                if tls {
                    selection.https = selected.https;
                } else {
                    selection.http = selected.http;
                }
            }
            Err(error) => writeln!(errors, "warning: route reconciliation is pending: {error}")?,
        }
    }
    let mut routes = crate::caddy::ManagedCaddyRoutes {
        client: &client,
        https_server: selection.https.as_deref(),
        http_server: selection.http.as_deref(),
        loopback_host: &global.caddy_loopback_host,
        client_ip_ranges: &global.caddy_client_ip_ranges,
    };
    let report = reconcile_and_record(&store, &mut routes, &selection)?;
    for warning in report.warnings {
        writeln!(errors, "warning: {warning}")?;
    }
    for warning in converge_tailscale(&operations, &store).warnings {
        writeln!(errors, "warning: {warning}")?;
    }
    Ok(())
}

/// Converges Tailscale Serve registrations; Tailscale only runs when the
/// registry tracks at least one, and failures never abort the command.
fn converge_tailscale(
    operations: &crate::state::OperationGuard,
    store: &crate::state::Store,
) -> crate::tailscale::Report {
    crate::tailscale::Client::from_environment()
        .reconcile(operations, store, crate::process::lease_liveness)
        .unwrap_or_else(|error| crate::tailscale::Report {
            warnings: vec![format!(
                "Tailscale Serve reconciliation is pending: {error}"
            )],
            ..crate::tailscale::Report::default()
        })
}

fn converge_tailscale_now(store: &crate::state::Store) -> Vec<String> {
    match store.lock_operations() {
        Ok(operations) => converge_tailscale(&operations, store).warnings,
        Err(error) => vec![format!(
            "Tailscale Serve reconciliation is pending: {error}"
        )],
    }
}

fn reconcile_and_record(
    store: &crate::state::Store,
    routes: &mut impl RouteBackend,
    selection: &crate::caddy::ServerSelection,
) -> crate::Result<crate::reconcile::Report> {
    let synchronized_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX);
    Ok(store.mutate(|registry| {
        let mut report =
            crate::reconcile::reconcile(registry, routes, crate::process::lease_liveness);
        report
            .warnings
            .extend(crate::tunnel::reconcile(registry, store, routes));
        registry.selected_servers.https = selection.https.clone();
        registry.selected_servers.http = selection.http.clone();
        registry.last_synchronized_at_unix_ms = Some(synchronized_at);
        Ok(report)
    })?)
}

fn state_store() -> crate::Result<crate::state::Store> {
    Ok(crate::state::Store::new(crate::state::state_path()?))
}

fn sha256_hex(input: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    let digest = Sha256::digest(input);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

fn select_servers(
    global: &crate::config::GlobalConfig,
    config: &serde_json::Value,
    need_https: bool,
    need_http: bool,
) -> crate::Result<crate::caddy::ServerSelection> {
    Ok(crate::caddy::discover_servers(
        config,
        crate::caddy::ServerOverrides {
            https: global.https_server.as_deref(),
            http: global.http_server.as_deref(),
        },
        need_https,
        need_http,
    )?)
}

fn available_servers(
    global: &crate::config::GlobalConfig,
    config: &serde_json::Value,
) -> crate::Result<crate::caddy::ServerSelection> {
    Ok(crate::caddy::discover_available_servers(
        config,
        crate::caddy::ServerOverrides {
            https: global.https_server.as_deref(),
            http: global.http_server.as_deref(),
        },
    )?)
}

fn expected_routes(
    registry: &crate::state::Registry,
) -> std::collections::BTreeSet<(uuid::Uuid, String, bool)> {
    let mut routes: std::collections::BTreeSet<_> = registry
        .aliases
        .values()
        .map(|alias| (alias.id, alias.hostname.clone(), alias.tls))
        .chain(
            registry
                .leases
                .values()
                .map(|lease| (lease.id, lease.hostname.clone(), lease.tls)),
        )
        .collect();
    for project in registry.compose_projects.values() {
        for endpoint in project.routes.values() {
            routes.insert((
                endpoint.alias.id,
                endpoint.alias.hostname.clone(),
                endpoint.alias.tls,
            ));
        }
    }
    for entry in registry
        .tunnels
        .values()
        .filter(|e| e.provider == "cloudflare")
    {
        routes.insert((entry.id, entry.route().hostname, true));
    }
    for (id, entry) in &registry.preparing {
        routes.insert((*id, entry.hostname.clone(), entry.tls));
    }
    for lease in registry.leases.values().filter(|lease| lease.lan) {
        routes.insert((lease.id, crate::lan::hostname(&lease.hostname), false));
    }
    routes
}

fn drift_messages(
    registry: &crate::state::Registry,
    inspection: &crate::caddy::ManagedInspection,
) -> Vec<String> {
    let mut expected = expected_routes(registry);
    for project in registry.compose_projects.values() {
        for endpoint in project.routes.values().filter(|e| !e.active) {
            expected.remove(&(
                endpoint.alias.id,
                endpoint.alias.hostname.clone(),
                endpoint.alias.tls,
            ));
        }
    }
    let observed: std::collections::BTreeSet<_> = inspection
        .routes
        .iter()
        .map(|route| (route.owner_id, route.hostname.clone(), route.tls))
        .collect();
    let mut messages = Vec::new();
    for (_, hostname, _) in expected.difference(&observed) {
        messages.push(format!(
            "route {hostname} is missing or differs from the registry"
        ));
    }
    for (owner, hostname, _) in observed.difference(&expected) {
        if !expected.iter().any(|(id, _, _)| id == owner) {
            messages.push(format!("route {hostname} has no registry owner"));
        }
    }
    messages
}

/// Hostnames the registry expects in Caddy that Caddy does not serve.
pub(crate) fn missing_routes(global: &crate::config::GlobalConfig) -> crate::Result<Vec<String>> {
    let expected = installed_routes(&state_store()?.load()?);
    if expected.is_empty() {
        return Ok(Vec::new());
    }
    let client = crate::caddy::Client::new(&global.caddy_admin)?;
    let config = client.fetch_config()?;
    // Like reconciliation, select only the servers these routes need.
    let selection = select_servers(
        global,
        &config,
        expected.iter().any(|(_, _, tls)| *tls),
        expected.iter().any(|(_, _, tls)| !*tls),
    )?;
    let inspection = crate::caddy::inspect_managed(&config, &selection)?;
    Ok(missing_hostnames(&expected, &inspection))
}

/// Routes that should be in Caddy now: runs still being prepared and Compose
/// endpoints without a route are not installed yet, and a stopped endpoint's
/// route is meant to go.
fn installed_routes(
    registry: &crate::state::Registry,
) -> std::collections::BTreeSet<(uuid::Uuid, String, bool)> {
    let mut expected = expected_routes(registry);
    expected.retain(|(id, _, _)| !registry.preparing.contains_key(id));
    for (_, endpoint) in
        crate::compose::observations(registry).filter(|(_, e)| !e.active || !e.desired)
    {
        expected.remove(&(
            endpoint.alias.id,
            endpoint.alias.hostname.clone(),
            endpoint.alias.tls,
        ));
    }
    expected
}

fn missing_hostnames(
    expected: &std::collections::BTreeSet<(uuid::Uuid, String, bool)>,
    inspection: &crate::caddy::ManagedInspection,
) -> Vec<String> {
    let observed: BTreeSet<_> = inspection
        .routes
        .iter()
        .map(|route| (route.owner_id, route.hostname.clone(), route.tls))
        .collect();
    expected
        .difference(&observed)
        .map(|(_, hostname, _)| hostname.clone())
        .collect()
}

pub(crate) fn with_caddy_routes<T>(
    global: &crate::config::GlobalConfig,
    need_https: bool,
    need_http: bool,
    operation: impl FnOnce(&mut crate::caddy::ManagedCaddyRoutes<'_>) -> crate::Result<T>,
) -> crate::Result<T> {
    let client = crate::caddy::Client::new(&global.caddy_admin)?;
    let config = client.fetch_config()?;
    let selection = select_servers(global, &config, need_https, need_http)?;
    let mut routes = crate::caddy::ManagedCaddyRoutes {
        client: &client,
        https_server: selection.https.as_deref(),
        http_server: selection.http.as_deref(),
        loopback_host: &global.caddy_loopback_host,
        client_ip_ranges: &global.caddy_client_ip_ranges,
    };
    operation(&mut routes)
}

fn parse_from(arguments: impl IntoIterator<Item = OsString>) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(normalize_shortcuts(arguments))
}

fn normalize_shortcuts(arguments: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut arguments: Vec<_> = arguments.into_iter().collect();
    let option_boundary = arguments
        .iter()
        .position(|value| value == "--")
        .unwrap_or(arguments.len());

    if !arguments.get(1).is_some_and(|value| value == "config")
        && let Some(index) = arguments[..option_boundary]
            .iter()
            .position(|value| value == "--caddy-socket")
            .filter(|index| *index > 1 && *index + 1 < option_boundary)
    {
        let option = arguments.remove(index);
        let value = arguments.remove(index);
        arguments.splice(1..1, [option, value]);
    }

    if arguments.get(2).is_some_and(|value| value == "run")
        && arguments.get(1).is_some_and(|value| !is_command(value))
    {
        let name = arguments.remove(1);
        arguments.splice(2..2, [OsString::from("--name"), name]);
    }

    if arguments.get(1).is_some_and(|value| value == "alias") {
        match arguments.get(2).map(OsString::as_os_str) {
            Some(value) if value == OsStr::new("--remove") => {
                arguments[2] = OsString::from("remove");
            }
            Some(value) if !is_alias_command(value) && !looks_like_option(value) => {
                arguments.insert(2, OsString::from("set"));
            }
            _ => {}
        }
    }

    arguments
}

fn is_command(value: &OsStr) -> bool {
    value == "help"
        || value
            .to_str()
            .is_some_and(|name| Cli::command().find_subcommand(name).is_some())
}

fn is_alias_command(value: &OsStr) -> bool {
    ["set", "remove", "list"]
        .iter()
        .any(|command| value == OsStr::new(command))
}

fn looks_like_option(value: &OsStr) -> bool {
    value.as_encoded_bytes().starts_with(b"-")
}

fn observation_read(
    name: &str,
    args: ReadArgs,
    socket: Option<String>,
    output: &mut impl Write,
) -> crate::Result<i32> {
    let context = crate::api::Context::new(
        Default::default(),
        crate::api::Scope::User,
        false,
        Default::default(),
        socket,
    )?;
    let request = if name == "nook_status" {
        crate::mcp::Request::Status(crate::api::StatusInput {
            detail: crate::api::Detail::Full,
            timeout_ms: None,
        })
    } else {
        crate::mcp::Request::List(crate::api::ListInput {
            kind: if name == "aliases" {
                crate::api::Kind::Alias
            } else {
                crate::api::Kind::All
            },
            ..Default::default()
        })
    };
    let budget = crate::operation::Budget::new(15000, Default::default());
    let value = request.execute(&context, &budget);
    if args.json {
        writeln!(output, "{}", value)?;
    } else {
        writeln!(output, "{}", serde_json::to_string_pretty(&value).unwrap())?;
    }
    Ok(i32::from(
        value["ok"] != true || value["data"]["health"] == "error",
    ))
}
fn observation_url(
    args: UrlArgs,
    socket: Option<String>,
    output: &mut impl Write,
) -> crate::Result<i32> {
    let input = serde_json::json!({ "hostname": args.hostname, "app": args.app, "mode": if args.mode == crate::api::UrlMode::Configured { "configured" } else { "registered" } });
    let request = crate::mcp::Request::parse("nook_url", input)
        .map_err(|e| clap::Error::raw(clap::error::ErrorKind::ValueValidation, e.message))?;
    let context = crate::api::Context::new(
        args.context,
        crate::api::Scope::Context,
        false,
        Default::default(),
        socket,
    )?;
    let budget = crate::operation::Budget::new(5000, Default::default());
    let value = request.execute(&context, &budget);
    if args.json {
        writeln!(output, "{}", value)?;
    } else if let Some(url) = value["data"]["url"].as_str() {
        writeln!(output, "{url}")?;
    } else {
        return Err(io::Error::other(
            value["error"]["message"]
                .as_str()
                .unwrap_or("URL lookup failed"),
        )
        .into());
    }
    Ok(i32::from(value["ok"] != true))
}

fn tunnel_command(
    arguments: TunnelArgs,
    global: &crate::config::GlobalConfig,
    output: &mut impl Write,
) -> crate::Result<i32> {
    let store = state_store()?;
    match arguments.command {
        TunnelCommand::List => {
            write_tunnels(&store.load()?, output)?;
            Ok(0)
        }
        TunnelCommand::Stop { id } => {
            let _guard = store.lock_operations()?;
            let child = store.mutate(|registry| {
                let entry =
                    registry
                        .tunnels
                        .get_mut(&id)
                        .ok_or_else(|| crate::state::Error::Io {
                            path: store.path().to_owned(),
                            source: io::Error::other("unknown tunnel ID"),
                        })?;
                if !entry.alias {
                    return Err(crate::state::Error::Io {
                        path: store.path().to_owned(),
                        source: io::Error::other(
                            "run tunnels stop with their application; use nook stop",
                        ),
                    });
                }
                entry.phase = crate::tunnel::Phase::Stopping;
                Ok(entry.child.clone())
            })?;
            if let Some(child) = child {
                crate::process::kill_owned_lease(&child).map_err(io::Error::other)?;
            }
            Ok(0)
        }
        TunnelCommand::Alias {
            name,
            ngrok_url,
            upstream_ca,
            ..
        } => {
            crate::ngrok::preflight()?;
            let hostname = crate::config::normalize_hostname(&name)?;
            let alias = store
                .load()?
                .aliases
                .get(&hostname)
                .cloned()
                .ok_or_else(|| io::Error::other("unknown alias"))?;
            let config = crate::config::ResolvedRunConfig {
                provenance: Default::default(),
                tunnel: true,
                ngrok: true,
                ngrok_url,
                cloudflare_domain: None,
                overwrite_dns: false,
                worktree: None,
                hostname,
                command: Vec::new(),
                tls: alias.tls,
                tailscale: false,
                funnel: false,
                lan: false,
                app_port: None,
                strict_port: false,
                force: false,
                readiness_warn_after_seconds: 30,
                bind_address: "127.0.0.1".parse().expect("loopback"),
                ignored_local_config: None,
                framework: crate::framework::FrameworkChoice::Disabled,
            };
            with_caddy_routes(global, alias.tls, !alias.tls, |routes| {
                let (mut tunnel, url) = crate::ngrok::start(
                    &config,
                    alias.id,
                    &alias.target,
                    &store,
                    routes,
                    Some(crate::ngrok::AliasOptions {
                        preserve_host: alias.preserve_host,
                        ca: upstream_ca.as_deref(),
                    }),
                )?;
                eprintln!("{}", tunnel.flavor.legacy_line(&config.hostname, &url));
                let mut signals =
                    crate::process::ForwardedSignals::new().map_err(io::Error::other)?;
                let mut code = 0;
                loop {
                    if !signals.pending().is_empty() {
                        break;
                    }
                    tunnel.poll();
                    let registry = store.load()?;
                    let Some(entry) = registry.tunnels.get(&tunnel.id) else {
                        break;
                    };
                    if entry.phase == crate::tunnel::Phase::Stopping {
                        break;
                    }
                    if entry.phase == crate::tunnel::Phase::Failed {
                        code = 1;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                tunnel.stop();
                let _guard = store.lock_operations()?;
                store.mutate(|registry| {
                    for warning in crate::tunnel::reconcile(registry, &store, routes) {
                        eprintln!("warning: {warning}");
                    }
                    Ok(())
                })?;
                Ok(code)
            })
        }
    }
}

fn write_tunnels(registry: &crate::state::Registry, output: &mut impl Write) -> crate::Result<()> {
    for entry in registry.tunnels.values() {
        writeln!(
            output,
            "tunnel\t{}\t{:?}\t{}\t{}\t{}",
            entry.provider,
            entry.phase,
            entry.hostname,
            entry.url.as_deref().unwrap_or("pending"),
            entry.id
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::io::{self, Write};
    #[cfg(unix)]
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    use clap::error::ErrorKind;

    use super::{
        AliasCommand, CaCommand, Command, CompletionShell, CompletionsArgs, ConfigCommand,
        ConfigKey, ConfigSetArgs, UpdateArgs, color_enabled, completions_command, drift_messages,
        lan_ip_mode, parse_from, set_config_value, sha256_hex, shows_output, write_certificate,
        write_lan_addresses, write_output_url, write_registry_list, write_run_header,
    };
    use crate::state::{Alias, Lease, LeaseState, Registry, Scheme};
    use uuid::Uuid;

    #[test]
    fn sha256_hex_uses_lowercase_fixed_width_encoding() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn run_output_is_aligned_and_color_is_opt_in() {
        let mut plain = Vec::new();
        write_run_header(&mut plain, "web.localhost", 5173, false).unwrap();
        write_output_url(&mut plain, "local", "https://web.localhost", false).unwrap();
        write_output_url(&mut plain, "", "+2 more interfaces (--verbose)", false).unwrap();
        assert_eq!(
            String::from_utf8(plain).unwrap(),
            "nook: web.localhost (port 5173)\n  local      https://web.localhost\n             +2 more interfaces (--verbose)\n"
        );

        let mut colored = Vec::new();
        write_run_header(&mut colored, "web.localhost", 5173, true).unwrap();
        write_output_url(&mut colored, "local", "https://web.localhost", true).unwrap();
        let colored = String::from_utf8(colored).unwrap();
        assert!(colored.contains("\x1b[1mnook:\x1b[0m"));
        assert!(colored.contains("\x1b[36mlocal     \x1b[0m"));
    }

    #[test]
    fn output_preferences_cover_categories_lan_modes_and_no_color() {
        let settings = crate::config::OutputSettings {
            show: BTreeSet::from([crate::config::OutputUrl::Local]),
            lan_ips: crate::config::LanIpMode::Hidden,
            ..crate::config::OutputSettings::default()
        };
        assert!(shows_output(
            &settings,
            false,
            crate::config::OutputUrl::Local
        ));
        assert!(!shows_output(
            &settings,
            false,
            crate::config::OutputUrl::Lan
        ));
        assert!(shows_output(&settings, true, crate::config::OutputUrl::Lan));

        assert_eq!(
            lan_ip_mode(&settings, false),
            crate::config::LanIpMode::Hidden
        );
        assert_eq!(lan_ip_mode(&settings, true), crate::config::LanIpMode::All);
        assert!(color_enabled(crate::config::ColorMode::Auto, true, false));
        assert!(!color_enabled(crate::config::ColorMode::Auto, true, true));
        assert!(!color_enabled(crate::config::ColorMode::Auto, false, false));
        assert!(color_enabled(crate::config::ColorMode::Always, false, true));
        assert!(!color_enabled(crate::config::ColorMode::Never, true, false));
    }

    #[test]
    fn lan_address_output_honors_auto_all_hidden_and_bind() {
        let addresses = vec![
            ("wlan0".into(), "192.168.1.13".parse().unwrap()),
            ("eth0".into(), "192.168.1.15".parse().unwrap()),
            ("docker0".into(), "172.18.0.1".parse().unwrap()),
            ("tailscale0".into(), "100.83.185.25".parse().unwrap()),
            ("vmnet1".into(), "192.168.16.1".parse().unwrap()),
        ];
        let render = |mode, bind: std::net::IpAddr| {
            let mut output = Vec::new();
            write_lan_addresses(&mut output, &addresses, bind, 5173, mode, false).unwrap();
            String::from_utf8(output).unwrap()
        };
        let wildcard = "0.0.0.0".parse().unwrap();

        let automatic = render(crate::config::LanIpMode::Auto, wildcard);
        assert!(automatic.contains("http://192.168.1.13:5173"));
        assert!(automatic.contains("http://192.168.1.15:5173"));
        assert!(automatic.contains("+3 more interfaces (--verbose)"));
        assert!(!automatic.contains("172.18.0.1"));
        assert!(!automatic.contains("100.83.185.25"));
        assert!(!automatic.contains("192.168.16.1"));

        let all = render(crate::config::LanIpMode::All, wildcard);
        assert!(all.contains("http://172.18.0.1:5173"));
        assert!(all.contains("http://100.83.185.25:5173"));
        assert!(all.contains("http://192.168.16.1:5173"));
        assert!(!all.contains("more interfaces"));
        assert!(render(crate::config::LanIpMode::Hidden, wildcard).is_empty());

        let bound = render(
            crate::config::LanIpMode::All,
            "192.168.1.13".parse().unwrap(),
        );
        assert!(bound.contains("http://192.168.1.13:5173"));
        assert!(!bound.contains("192.168.1.15"));

        let bound_virtual = render(
            crate::config::LanIpMode::Auto,
            "100.83.185.25".parse().unwrap(),
        );
        assert!(bound_virtual.contains("http://100.83.185.25:5173"));
        assert!(!bound_virtual.contains("hidden"));
    }

    #[test]
    fn lan_address_output_filters_before_deduplicating_shared_addresses() {
        let address = "192.168.1.20".parse().unwrap();
        let addresses = vec![("docker0".into(), address), ("eth0".into(), address)];
        let mut output = Vec::new();
        write_lan_addresses(
            &mut output,
            &addresses,
            "0.0.0.0".parse().unwrap(),
            5173,
            crate::config::LanIpMode::Auto,
            false,
        )
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        assert_eq!(output.matches("http://192.168.1.20:5173").count(), 1);
        assert!(!output.contains("hidden"));
        assert!(!output.contains("more interface"));
    }

    #[test]
    fn parses_name_before_run_and_all_run_options() {
        let cli = parse(&[
            "api",
            "run",
            "--no-tls",
            "--app-port",
            "5173",
            "--strict-port",
            "--force",
            "--verbose",
            "--config",
            "custom.toml",
            "--local",
            "--readiness-warn-after",
            "12",
            "--",
            "bun",
            "dev",
        ]);

        let Command::Run(run) = cli.command else {
            panic!("expected run command");
        };
        assert_eq!(run.name.as_deref(), Some("api"));
        assert!(run.no_tls);
        assert_eq!(run.app_port, Some(5173));
        assert!(run.strict_port);
        assert!(run.force);
        assert!(run.verbose);
        assert_eq!(
            run.config.as_deref(),
            Some(std::path::Path::new("custom.toml"))
        );
        assert!(run.local);
        assert_eq!(run.readiness_warn_after, Some(12));
        assert_eq!(run.command, ["bun", "dev"]);
    }

    #[test]
    fn lan_is_opt_in_and_accepts_an_explicit_bind_address() {
        for command in ["run", "init"] {
            assert_eq!(
                try_parse(&[command, "--lan", "--no-lan"])
                    .unwrap_err()
                    .kind(),
                ErrorKind::ArgumentConflict
            );
            assert!(try_parse(&[command, "--no-lan"]).is_ok());
        }
        for args in [
            vec!["run", "--lan", "--", "server"],
            vec!["api", "run", "--lan", "--", "server"],
        ] {
            let Command::Run(run) = parse(&args).command else {
                unreachable!()
            };
            assert!(run.lan);
        }
        for command in ["run", "init"] {
            for address in ["127.0.0.1", "0.0.0.0"] {
                assert!(try_parse(&[command, "--lan", "--run-bind-address", address]).is_ok());
            }
        }
        let Command::Run(run) = parse(&["run", "--", "server", "--lan"]).command else {
            unreachable!()
        };
        assert!(!run.lan);
        assert_eq!(run.command, ["server", "--lan"]);
    }

    #[test]
    fn bind_address_accepts_ip_addresses_and_rejects_invalid_values() {
        for command in ["run", "init"] {
            for address in ["127.0.0.2", "0.0.0.0", "::1", "::"] {
                let cli = try_parse(&[command, "--run-bind-address", address]).unwrap();
                let parsed = match cli.command {
                    Command::Run(args) => args.run_bind_address,
                    Command::Init(args) => args.run_bind_address,
                    _ => unreachable!(),
                };
                assert_eq!(parsed, Some(address.parse().unwrap()));
            }
            for address in ["localhost", "127.0.0.1:3000", "invalid"] {
                assert_eq!(
                    try_parse(&[command, "--run-bind-address", address])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::ValueValidation
                );
            }
            assert!(try_parse(&[command, "--run-bind-address"]).is_err());
        }
    }

    #[test]
    fn parses_run_with_name_option() {
        let cli = parse(&["run", "--name", "api", "--", "server", "--flag"]);
        let Command::Run(run) = cli.command else {
            panic!("expected run command");
        };
        assert_eq!(run.name.as_deref(), Some("api"));
        assert_eq!(run.command, ["server", "--flag"]);
    }

    #[test]
    fn parses_framework_options_and_rejects_conflicts() {
        let cli = parse(&["run", "--framework", "astro", "--", "astro", "dev"]);
        let Command::Run(run) = cli.command else {
            panic!("expected run command");
        };
        assert_eq!(run.framework.as_deref(), Some("astro"));
        assert!(!run.no_framework);
        assert!(try_parse(&["run", "--framework", "angular", "--", "ng", "serve"]).is_err());
        for arguments in [
            ["run", "--framework", "vite", "--no-framework", "--", "vite"].as_slice(),
            [
                "run",
                "--no-framework",
                "--framework",
                "nuxt",
                "--",
                "nuxt",
                "dev",
            ]
            .as_slice(),
        ] {
            assert_eq!(
                try_parse(arguments).unwrap_err().kind(),
                ErrorKind::ArgumentConflict
            );
        }
    }

    #[test]
    fn local_requires_an_explicit_project_configuration() {
        assert!(try_parse(&["run", "--local", "--", "server"]).is_err());
        assert!(try_parse(&["run", "--config", "custom.toml", "--local"]).is_ok());
    }

    #[test]
    #[cfg(unix)]
    fn preserves_non_utf8_child_arguments() {
        let argument = OsString::from_vec(vec![b'a', 0x80, b'b']);
        let cli = parse_from([
            OsString::from("nook"),
            OsString::from("run"),
            OsString::from("--"),
            OsString::from("server"),
            argument.clone(),
        ])
        .expect("run should parse");
        let Command::Run(run) = cli.command else {
            panic!("expected run command");
        };
        assert_eq!(run.command[1].as_bytes(), argument.as_bytes());
    }

    #[test]
    fn alias_targets_resolve_nook_routes_to_their_upstream() {
        use crate::state::{Lease, LeaseState, Registry, Scheme};
        let mut registry = Registry::empty();
        let id = uuid::Uuid::new_v4();
        registry.leases.insert(
            id,
            Lease {
                worktree: None,
                group_id: None,
                workspace_supervisor: None,
                lan: false,
                id,
                hostname: "web.wt.localhost".into(),
                target: "http://127.0.0.1:40425".into(),
                scheme: Scheme::Http,
                tls: true,
                pid: 1,
                pgid: 1,
                process_start_time_ticks: 1,
                state: LeaseState::Ready,
            },
        );
        for target in [
            "web.wt",
            "web.wt.localhost",
            "WEB.wt.localhost",
            "https://web.wt.localhost",
            "http://web.wt.localhost/",
        ] {
            assert_eq!(
                super::resolve_alias_target(target, &registry).unwrap(),
                (
                    "http://127.0.0.1:40425".to_owned(),
                    Some("web.wt.localhost".to_owned())
                ),
                "{target}"
            );
        }
        for target in [
            "3000",
            "http://127.0.0.1:3000",
            "https://other.localhost",
            "https://web.wt.localhost:8443",
            "localhost:3000",
        ] {
            assert_eq!(
                super::resolve_alias_target(target, &registry).unwrap(),
                (target.to_owned(), None)
            );
        }
        assert!(super::resolve_alias_target("missing", &registry).is_err());
    }

    #[test]
    fn run_shortcut_does_not_capture_real_subcommands() {
        for command in ["help", "doctor", "tunnel", "mcp", "url"] {
            let normalized =
                super::normalize_shortcuts(["nook", command, "run"].map(OsString::from));
            assert_eq!(normalized[1], command, "{command} became a run name");
        }
        let normalized = super::normalize_shortcuts(["nook", "api", "run"].map(OsString::from));
        assert_eq!(
            normalized[1..4],
            ["run", "--name", "api"].map(OsString::from)
        );
    }

    #[test]
    fn parses_canonical_and_short_alias_forms() {
        for arguments in [
            &["alias", "set", "api", "3000"][..],
            &["alias", "api", "3000"][..],
        ] {
            let cli = parse(arguments);
            let Command::Alias(alias) = cli.command else {
                panic!("expected alias command");
            };
            let AliasCommand::Set(set) = alias.command else {
                panic!("expected alias set command");
            };
            assert_eq!(set.name, "api");
            assert_eq!(set.target, "3000");
        }

        for arguments in [
            &["alias", "remove", "api"][..],
            &["alias", "--remove", "api"][..],
        ] {
            let cli = parse(arguments);
            let Command::Alias(alias) = cli.command else {
                panic!("expected alias command");
            };
            assert!(matches!(alias.command, AliasCommand::Remove(_)));
        }
    }

    #[test]
    fn parses_operational_commands() {
        for arguments in [
            &["alias", "list"][..],
            &["list"][..],
            &["status"][..],
            &["stop", "api", "--force"][..],
            &["prune"][..],
            &["update"][..],
            &["update", "--check"][..],
            &["update", "--force"][..],
        ] {
            parse(arguments);
        }
    }

    #[test]
    fn parses_update_flags() {
        let cli = parse(&["update", "--check", "--force"]);
        assert!(matches!(
            cli.command,
            Command::Update(UpdateArgs {
                check: true,
                force: true
            })
        ));
    }

    #[test]
    fn parses_supported_completion_shells_and_rejects_others() {
        for (shell, expected) in [
            ("bash", CompletionShell::Bash),
            ("zsh", CompletionShell::Zsh),
            ("power-shell", CompletionShell::PowerShell),
        ] {
            let cli = parse(&["completions", shell]);
            let Command::Completions(arguments) = cli.command else {
                panic!("expected completions command");
            };
            assert_eq!(arguments.shell, expected);
        }

        assert_eq!(
            try_parse(&["completions", "fish"])
                .expect_err("unsupported shells should be rejected")
                .kind(),
            ErrorKind::InvalidValue
        );
    }

    #[test]
    fn completion_generation_propagates_output_errors() {
        struct FailingWriter;

        impl Write for FailingWriter {
            fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("completion output failed"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let error = completions_command(
            CompletionsArgs {
                shell: CompletionShell::Bash,
            },
            &mut FailingWriter,
        )
        .expect_err("completion write errors should be returned");
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(error.to_string(), "completion output failed");
    }

    #[test]
    fn parses_ca_export_and_writes_without_unsafe_overwrite() {
        let cli = parse(&["ca", "export", "/tmp/caddy-ca.pem", "--force"]);
        assert!(matches!(
            cli.command,
            Command::Ca(super::CaArgs {
                command: CaCommand::Export(super::CaExportArgs { force: true, .. })
            })
        ));

        let directory = std::env::temp_dir().join(format!("nook-ca-export-{}", Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("ca.pem");
        write_certificate(&path, b"certificate", false).unwrap();
        assert!(write_certificate(&path, b"other", false).is_err());
        write_certificate(&path, b"replacement", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn parses_global_configuration_commands() {
        let init = parse(&[
            "config",
            "init",
            "--caddy-socket",
            "/run/caddy/admin.socket",
            "--force",
        ]);
        assert!(matches!(
            init.command,
            Command::Config(super::ConfigArgs {
                command: ConfigCommand::Init(super::ConfigInitArgs {
                    caddy_socket: Some(ref socket),
                    force: true
                })
            }) if socket == "/run/caddy/admin.socket"
        ));
        assert!(matches!(
            parse(&["config", "show"]).command,
            Command::Config(super::ConfigArgs {
                command: ConfigCommand::Show
            })
        ));
        assert!(matches!(
            parse(&["config", "path"]).command,
            Command::Config(super::ConfigArgs {
                command: ConfigCommand::Path
            })
        ));
        assert!(matches!(
            parse(&["config", "migrate"]).command,
            Command::Config(super::ConfigArgs {
                command: ConfigCommand::Migrate
            })
        ));

        let set = parse(&["config", "set", "caddy-admin", "unix:///run/caddy.sock"]);
        let Command::Config(super::ConfigArgs {
            command: ConfigCommand::Set(set),
        }) = set.command
        else {
            panic!("expected config set");
        };
        assert!(matches!(set.key, ConfigKey::CaddyAdmin));
    }

    #[test]
    fn configuration_values_are_typed_and_validated() {
        let mut config = crate::config::GlobalConfig::default();
        set_config_value(
            &mut config,
            ConfigSetArgs {
                key: ConfigKey::CaddyClientIpRanges,
                value: "127.0.0.1/32, ::1".into(),
            },
        )
        .unwrap();
        assert_eq!(config.caddy_client_ip_ranges, ["127.0.0.1/32", "::1"]);
        assert!(
            set_config_value(
                &mut config,
                ConfigSetArgs {
                    key: ConfigKey::RunBindAddress,
                    value: "not-an-ip".into(),
                }
            )
            .is_err()
        );

        set_config_value(
            &mut config,
            ConfigSetArgs {
                key: ConfigKey::OutputShow,
                value: "local, public".into(),
            },
        )
        .unwrap();
        set_config_value(
            &mut config,
            ConfigSetArgs {
                key: ConfigKey::OutputLanIps,
                value: "all".into(),
            },
        )
        .unwrap();
        set_config_value(
            &mut config,
            ConfigSetArgs {
                key: ConfigKey::OutputColor,
                value: "never".into(),
            },
        )
        .unwrap();
        assert_eq!(
            config.output.show,
            BTreeSet::from([
                crate::config::OutputUrl::Local,
                crate::config::OutputUrl::Public,
            ])
        );
        assert_eq!(config.output.lan_ips, crate::config::LanIpMode::All);
        assert_eq!(config.output.color, crate::config::ColorMode::Never);
        assert!(
            set_config_value(
                &mut config,
                ConfigSetArgs {
                    key: ConfigKey::OutputLanIps,
                    value: "sometimes".into(),
                }
            )
            .is_err()
        );
    }

    #[test]
    fn caddy_socket_is_accepted_around_operational_commands() {
        for arguments in [
            &["--caddy-socket", "/run/caddy/admin.socket", "status"][..],
            &["status", "--caddy-socket", "/run/caddy/admin.socket"][..],
        ] {
            let cli = parse(arguments);
            assert_eq!(cli.caddy_socket.as_deref(), Some("/run/caddy/admin.socket"));
            assert!(matches!(cli.command, Command::Status(_)));
        }

        assert!(try_parse(&["config", "show", "--caddy-socket", "/tmp/caddy.sock"]).is_err());
    }

    #[test]
    fn accepts_a_run_without_cli_command_for_project_configuration() {
        let cli = parse(&["run"]);
        let Command::Run(run) = cli.command else {
            panic!("expected run command");
        };
        assert!(run.command.is_empty());
    }

    #[test]
    fn runner_preserves_argv_and_rejects_nook_app_filters() {
        let cli = parse(&[
            "run",
            "--runner",
            "--",
            "turbo",
            "dev",
            "--filter=web",
            "two words",
        ]);
        let Command::Run(run) = cli.command else {
            panic!("expected run");
        };
        assert!(run.runner);
        assert_eq!(run.command, ["turbo", "dev", "--filter=web", "two words"]);
        let error = try_parse(&["run", "--runner", "--only", "web", "--", "turbo", "dev"])
            .expect_err("runner filters belong to the runner");
        assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
    }

    #[test]
    fn rejects_strict_port_without_a_requested_port() {
        let error = try_parse(&["run", "--strict-port", "--", "server"])
            .expect_err("arguments should be rejected");
        assert_eq!(error.kind(), ErrorKind::MissingRequiredArgument);
    }

    #[test]
    fn list_output_distinguishes_starting_ready_and_persistent_aliases() {
        let mut registry = Registry::empty();
        for (hostname, state) in [
            ("starting.localhost", LeaseState::Starting),
            ("ready.localhost", LeaseState::Ready),
        ] {
            let id = Uuid::new_v4();
            registry.leases.insert(
                id,
                Lease {
                    worktree: None,
                    group_id: None,
                    workspace_supervisor: None,
                    lan: false,
                    id,
                    hostname: hostname.into(),
                    target: "http://127.0.0.1:3000".into(),
                    scheme: Scheme::Http,
                    tls: true,
                    pid: 1,
                    pgid: 1,
                    process_start_time_ticks: 1,
                    state,
                },
            );
        }
        let alias = Alias {
            id: Uuid::new_v4(),
            hostname: "alias.localhost".into(),
            target: "http://127.0.0.1:4000".into(),
            scheme: Scheme::Http,
            tls: true,
            preserve_host: false,
            follows: None,
        };
        registry.aliases.insert(alias.hostname.clone(), alias);
        let mut output = Vec::new();
        write_registry_list(&registry, &mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("run\tstarting\tstarting.localhost"));
        assert!(output.contains("run\tready\tready.localhost"));
        assert!(output.contains("alias\tpersistent\talias.localhost"));
    }

    #[test]
    fn list_output_identifies_workspace_groups() {
        let mut registry = Registry::empty();
        let group = Uuid::new_v4();
        for (name, group_id) in [("api", Some(group)), ("web", Some(group)), ("solo", None)] {
            let id = Uuid::new_v4();
            registry.leases.insert(
                id,
                Lease {
                    id,
                    group_id,
                    worktree: None,
                    workspace_supervisor: None,
                    hostname: format!("{name}.localhost"),
                    target: "http://127.0.0.1:3000".into(),
                    scheme: Scheme::Http,
                    tls: false,
                    lan: false,
                    pid: 1,
                    pgid: 1,
                    process_start_time_ticks: 1,
                    state: LeaseState::Ready,
                },
            );
        }
        let mut output = Vec::new();
        write_registry_list(&registry, &mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        for name in ["api", "web"] {
            assert!(
                output.contains(&format!(
                    "{name}.localhost\thttp://127.0.0.1:3000\tgroup={group}\n"
                )),
                "{output}"
            );
        }
        assert!(output.contains("solo.localhost\thttp://127.0.0.1:3000\n"));
    }

    #[test]
    fn list_output_adds_local_and_tailnet_urls_only_to_tailscale_exposed_entries() {
        let mut registry = Registry::empty();
        let exposed = Alias {
            id: Uuid::new_v4(),
            hostname: "exposed.localhost".into(),
            target: "http://127.0.0.1:4000/".into(),
            scheme: Scheme::Http,
            tls: false,
            preserve_host: false,
            follows: None,
        };
        let local = Alias {
            id: Uuid::new_v4(),
            hostname: "local.localhost".into(),
            ..exposed.clone()
        };
        registry.tailscale.dns_name = Some("host.example.ts.net".into());
        registry.tailscale.registrations.insert(
            8443,
            crate::state::ServeRegistration {
                funnel: false,
                owner_id: exposed.id,
                hostname: exposed.hostname.clone(),
                target: "http://127.0.0.1:4000".into(),
            },
        );
        registry.aliases.insert(exposed.hostname.clone(), exposed);
        registry.aliases.insert(local.hostname.clone(), local);
        let mut output = Vec::new();
        write_registry_list(&registry, &mut output).unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "alias\tpersistent\texposed.localhost\thttp://127.0.0.1:4000/\thttp://exposed.localhost\thttps://host.example.ts.net:8443\n\
             alias\tpersistent\tlocal.localhost\thttp://127.0.0.1:4000/\n"
        );
    }

    #[test]
    fn tailscale_is_opt_in_for_run_and_alias_and_has_a_status_command() {
        let Command::Run(run) = parse(&["api", "run", "--tailscale", "--", "server"]).command
        else {
            panic!("expected run command");
        };
        assert!(run.tailscale);
        let Command::Run(run) = parse(&["run", "--", "server", "--tailscale"]).command else {
            panic!("expected run command");
        };
        assert!(!run.tailscale);
        assert_eq!(run.command, ["server", "--tailscale"]);
        let Command::Alias(alias) = parse(&["alias", "api", "3000", "--tailscale"]).command else {
            panic!("expected alias command");
        };
        let AliasCommand::Set(set) = alias.command else {
            panic!("expected alias set");
        };
        assert!(set.tailscale);
        assert!(matches!(
            parse(&["tailscale", "status"]).command,
            Command::Tailscale(_)
        ));
        assert!(try_parse(&["tailscale", "funnel"]).is_err());
        assert!(try_parse(&["run", "--funnel", "--tailscale", "--", "server"]).is_err());
        assert!(try_parse(&["run", "--funnel", "--no-tailscale", "--", "server"]).is_err());
        assert!(try_parse(&["alias", "api", "3000", "--funnel", "--tailscale"]).is_err());
        assert!(try_parse(&["tailscale", "reset"]).is_err());
    }

    #[test]
    fn missing_routes_skip_what_is_not_installed_yet() {
        let mut registry = Registry::empty();
        let alias = |hostname: &str| Alias {
            id: Uuid::new_v4(),
            hostname: hostname.into(),
            target: "http://127.0.0.1:4000".into(),
            scheme: Scheme::Http,
            tls: true,
            preserve_host: false,
            follows: None,
        };
        let present = alias("present.localhost");
        let missing = alias("missing.localhost");
        for alias in [&present, &missing] {
            registry
                .aliases
                .insert(alias.hostname.clone(), alias.clone());
        }
        let pid = std::process::id();
        registry.preparing.insert(
            Uuid::new_v4(),
            crate::state::StartingRun {
                hostname: "starting.localhost".into(),
                lan: false,
                tls: true,
                cancelled: false,
                supervisor: crate::state::WorkspaceSupervisor {
                    pid,
                    process_start_time_ticks: 0,
                },
            },
        );
        let model = serde_json::json!({"name":"app","services":{"web":{"ports":[{"target":8080}],"labels":{"re.neotamia.nook.route.http.port":"8080"}}}});
        let mut endpoints = crate::compose_config::endpoints(&model, "app", None).unwrap();
        endpoints.values_mut().next().unwrap().active = false;
        registry.compose_projects.insert(
            "app".into(),
            crate::compose::Project::for_tests("app", endpoints),
        );
        // A stopped endpoint whose route is not removed yet.
        let model = serde_json::json!({"name":"old","services":{"web":{"ports":[{"target":8080}],"labels":{"re.neotamia.nook.route.http.port":"8080"}}}});
        let mut endpoints = crate::compose_config::endpoints(&model, "old", None).unwrap();
        let endpoint = endpoints.values_mut().next().unwrap();
        endpoint.active = true;
        endpoint.desired = false;
        endpoint.status = "unknown".into();
        registry.compose_projects.insert(
            "old".into(),
            crate::compose::Project::for_tests("old", endpoints),
        );
        let inspection = crate::caddy::ManagedInspection {
            routes: vec![crate::caddy::ManagedObservation {
                owner_id: present.id,
                hostname: present.hostname.clone(),
                tls: true,
            }],
            ..crate::caddy::ManagedInspection::default()
        };
        assert_eq!(
            super::missing_hostnames(&super::installed_routes(&registry), &inspection),
            ["missing.localhost"]
        );
    }

    #[test]
    fn status_drift_identifies_missing_and_orphaned_routes() {
        let mut registry = Registry::empty();
        let alias = Alias {
            id: Uuid::new_v4(),
            hostname: "missing.localhost".into(),
            target: "http://127.0.0.1:4000".into(),
            scheme: Scheme::Http,
            tls: true,
            preserve_host: false,
            follows: None,
        };
        registry.aliases.insert(alias.hostname.clone(), alias);
        let inspection = crate::caddy::ManagedInspection {
            routes: vec![crate::caddy::ManagedObservation {
                owner_id: Uuid::new_v4(),
                hostname: "orphan.localhost".into(),
                tls: true,
            }],
            ..crate::caddy::ManagedInspection::default()
        };
        let messages = drift_messages(&registry, &inspection);
        assert!(
            messages
                .iter()
                .any(|message| message.contains("missing.localhost"))
        );
        assert!(
            messages
                .iter()
                .any(|message| message.contains("orphan.localhost"))
        );
    }

    fn parse(arguments: &[&str]) -> super::Cli {
        try_parse(arguments).expect("arguments should parse")
    }

    fn try_parse(arguments: &[&str]) -> Result<super::Cli, clap::Error> {
        parse_from(
            std::iter::once(OsString::from("nook")).chain(arguments.iter().map(OsString::from)),
        )
    }
}
