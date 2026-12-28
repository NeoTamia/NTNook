//! Global/project configuration and canonical application-name resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::cli::RunArgs;
use crate::framework::FrameworkChoice;

const FORMAT_VERSION: u32 = 1;
const DEFAULT_CADDY_ADMIN: &str = "http://127.0.0.1:2019";
const DEFAULT_READINESS_WARN_AFTER_SECONDS: u64 = 30;

fn default_run_bind_address() -> IpAddr {
    IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
}

fn default_caddy_loopback_host() -> String {
    "127.0.0.1".to_owned()
}

fn default_caddy_client_ip_ranges() -> Vec<String> {
    vec!["127.0.0.0/8".to_owned(), "::1".to_owned()]
}

#[derive(Debug)]
pub(crate) enum Error {
    MissingHome,
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Write {
        path: PathBuf,
        source: io::Error,
    },
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    EditParse {
        path: PathBuf,
        source: Box<toml_edit::TomlError>,
    },
    UnsupportedVersion {
        path: PathBuf,
        version: u32,
    },
    InvalidWorkspace {
        path: PathBuf,
        reason: String,
    },
    InvalidWorktree(String),
    MissingCommand,
    MissingName,
    InvalidName {
        name: String,
        reason: &'static str,
    },
    InvalidGlobal {
        field: &'static str,
        reason: String,
    },
    InvalidFramework {
        value: String,
        reason: String,
    },
    Serialize(toml::ser::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHome => {
                write!(formatter, "cannot locate the home configuration directory")
            }
            Self::Read { path, source } => {
                write!(formatter, "cannot read {}: {source}", path.display())
            }
            Self::Write { path, source } => {
                write!(formatter, "cannot write {}: {source}", path.display())
            }
            Self::Parse { path, source } => write!(
                formatter,
                "invalid configuration {}: {source}",
                path.display()
            ),
            Self::EditParse { path, source } => write!(
                formatter,
                "invalid configuration {}: {source}",
                path.display()
            ),
            Self::UnsupportedVersion { path, version } => write!(
                formatter,
                "unsupported format_version {version} in {}; expected {FORMAT_VERSION}",
                path.display()
            ),
            Self::InvalidWorkspace { path, reason } => write!(
                formatter,
                "invalid workspace configuration {}: {reason}",
                path.display()
            ),
            Self::InvalidWorktree(reason) => {
                write!(formatter, "invalid worktree configuration: {reason}")
            }
            Self::MissingCommand => write!(
                formatter,
                "a child command is required after `--` or in nook.toml"
            ),
            Self::MissingName => write!(formatter, "cannot infer an application name"),
            Self::InvalidName { name, reason } => {
                write!(formatter, "invalid application name `{name}`: {reason}")
            }
            Self::InvalidGlobal { field, reason } => {
                write!(
                    formatter,
                    "invalid global configuration `{field}`: {reason}"
                )
            }
            Self::InvalidFramework { value, reason } => {
                write!(formatter, "invalid framework `{value}`: {reason}")
            }
            Self::Serialize(error) => {
                write!(formatter, "cannot serialize global configuration: {error}")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } | Self::Write { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::EditParse { source, .. } => Some(source.as_ref()),
            Self::Serialize(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectConfig {
    #[serde(skip)]
    pub(crate) provenance: BTreeMap<String, String>,
    pub(crate) worktree: Option<crate::worktree::Setting>,
    format_version: u32,
    pub(crate) name: Option<String>,
    pub(crate) command: Option<Vec<String>>,
    tls: Option<bool>,
    tunnel: Option<TunnelChoice>,
    ngrok_url: Option<String>,
    cloudflare_domain: Option<String>,
    overwrite_dns: Option<bool>,
    tailscale: Option<bool>,
    funnel: Option<bool>,
    lan: Option<bool>,
    app_port: Option<u16>,
    strict_port: Option<bool>,
    readiness_warn_after_seconds: Option<u64>,
    run_bind_address: Option<IpAddr>,
    framework: Option<String>,
    pub(crate) env: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum OutputUrl {
    Local,
    Lan,
    Public,
    Tailscale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LanIpMode {
    Auto,
    All,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ColorMode {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct OutputSettings {
    pub(crate) show: BTreeSet<OutputUrl>,
    pub(crate) lan_ips: LanIpMode,
    pub(crate) color: ColorMode,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            show: BTreeSet::from([
                OutputUrl::Local,
                OutputUrl::Lan,
                OutputUrl::Public,
                OutputUrl::Tailscale,
            ]),
            lan_ips: LanIpMode::Auto,
            color: ColorMode::Auto,
        }
    }
}

impl OutputSettings {
    fn validate(&self) -> Result<(), String> {
        if self.show.is_empty() {
            return Err("at least one URL category is required".into());
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
pub(crate) struct GlobalConfig {
    #[serde(default)]
    pub(crate) cloudflare: crate::tunnel::Settings,
    #[serde(default)]
    pub(crate) ngrok: crate::ngrok::Settings,
    #[serde(default)]
    pub(crate) output: OutputSettings,
    #[serde(skip)]
    pub(crate) output_needs_migration: bool,
    format_version: u32,
    pub(crate) caddy_admin: String,
    pub(crate) https_server: Option<String>,
    pub(crate) http_server: Option<String>,
    #[serde(default = "default_run_bind_address")]
    pub(crate) run_bind_address: IpAddr,
    #[serde(default = "default_caddy_loopback_host")]
    pub(crate) caddy_loopback_host: String,
    #[serde(default = "default_caddy_client_ip_ranges")]
    pub(crate) caddy_client_ip_ranges: Vec<String>,
}

impl GlobalConfig {
    pub(crate) fn set_caddy_admin(&mut self, value: String) {
        self.caddy_admin = value;
    }

    pub(crate) fn set_https_server(&mut self, value: Option<String>) {
        self.https_server = value;
    }

    pub(crate) fn set_http_server(&mut self, value: Option<String>) {
        self.http_server = value;
    }

    pub(crate) fn set_run_bind_address(&mut self, value: IpAddr) {
        self.run_bind_address = value;
    }

    pub(crate) fn set_caddy_loopback_host(&mut self, value: String) {
        self.caddy_loopback_host = value;
    }

    pub(crate) fn set_caddy_client_ip_ranges(&mut self, value: Vec<String>) {
        self.caddy_client_ip_ranges = value;
    }
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            cloudflare: Default::default(),
            ngrok: Default::default(),
            output: Default::default(),
            output_needs_migration: false,
            format_version: FORMAT_VERSION,
            caddy_admin: DEFAULT_CADDY_ADMIN.to_owned(),
            https_server: None,
            http_server: None,
            run_bind_address: default_run_bind_address(),
            caddy_loopback_host: default_caddy_loopback_host(),
            caddy_client_ip_ranges: default_caddy_client_ip_ranges(),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct ResolvedRunConfig {
    pub(crate) provenance: BTreeMap<String, String>,
    pub(crate) tunnel: bool,
    pub(crate) ngrok: bool,
    pub(crate) ngrok_url: Option<String>,
    pub(crate) cloudflare_domain: Option<String>,
    pub(crate) overwrite_dns: bool,
    pub(crate) worktree: Option<crate::worktree::Identity>,
    pub(crate) hostname: String,
    pub(crate) command: Vec<OsString>,
    pub(crate) tls: bool,
    pub(crate) tailscale: bool,
    pub(crate) funnel: bool,
    pub(crate) lan: bool,
    pub(crate) app_port: Option<u16>,
    pub(crate) strict_port: bool,
    pub(crate) force: bool,
    pub(crate) readiness_warn_after_seconds: u64,
    pub(crate) bind_address: IpAddr,
    pub(crate) ignored_local_config: Option<PathBuf>,
    pub(crate) framework: FrameworkChoice,
}

pub(crate) fn load_global() -> Result<GlobalConfig, Error> {
    let path = global_config_path_with(|key| env::var_os(key))?;
    load_global_at(&path)
}

fn load_global_at(path: &Path) -> Result<GlobalConfig, Error> {
    let Some(contents) = read_optional(path)? else {
        return Ok(GlobalConfig::default());
    };
    let mut config: GlobalConfig = parse(path, &contents)?;
    config.output_needs_migration = output_migration_needed(path, &contents)?;
    validate_version(path, config.format_version)?;
    validate_global(&config)?;
    Ok(config)
}

pub(crate) fn update_global(
    update: impl FnOnce(&mut GlobalConfig) -> crate::Result<()>,
) -> crate::Result<PathBuf> {
    let path = global_config_path()?;
    update_global_at(&path, update)
}

fn update_global_at(
    path: &Path,
    update: impl FnOnce(&mut GlobalConfig) -> crate::Result<()>,
) -> crate::Result<PathBuf> {
    let _guard = lock_global_at(path)?;
    let mut config = load_global_at(path)?;
    update(&mut config)?;
    write_global_at_unlocked(path, &config, true)?;
    Ok(path.to_path_buf())
}

fn output_migration_needed(path: &Path, contents: &str) -> Result<bool, Error> {
    migrate_output_contents(path, contents).map(|(_, changed)| changed)
}

fn migrate_output_contents(path: &Path, contents: &str) -> Result<(String, bool), Error> {
    let mut document = contents
        .parse::<toml_edit::DocumentMut>()
        .map_err(|source| Error::EditParse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
    let defaults = OutputSettings::default();
    let mut changed = false;
    let root = document.as_table_mut();
    if !root.contains_key("output") {
        root.insert("output", toml_edit::Item::Table(toml_edit::Table::new()));
        changed = true;
    }
    let output = root
        .get_mut("output")
        .and_then(toml_edit::Item::as_table_like_mut)
        .ok_or_else(|| Error::InvalidGlobal {
            field: "output",
            reason: "expected a table".into(),
        })?;
    if !output.contains_key("show") {
        let mut show = toml_edit::Array::new();
        for category in &defaults.show {
            show.push(
                category
                    .to_possible_value()
                    .expect("output categories have clap values")
                    .get_name(),
            );
        }
        output.insert("show", toml_edit::value(show));
        changed = true;
    }
    if !output.contains_key("lan_ips") {
        output.insert(
            "lan_ips",
            toml_edit::value(
                defaults
                    .lan_ips
                    .to_possible_value()
                    .expect("LAN IP modes have clap values")
                    .get_name(),
            ),
        );
        changed = true;
    }
    if !output.contains_key("color") {
        output.insert(
            "color",
            toml_edit::value(
                defaults
                    .color
                    .to_possible_value()
                    .expect("color modes have clap values")
                    .get_name(),
            ),
        );
        changed = true;
    }
    let migrated = document.to_string();
    let migrated = preserve_existing_line_endings(contents, &migrated);
    Ok((migrated, changed))
}

fn preserve_existing_line_endings(contents: &str, migrated: &str) -> String {
    fn content(line: &str) -> &str {
        line.strip_suffix("\r\n")
            .or_else(|| line.strip_suffix('\n'))
            .unwrap_or(line)
    }

    fn line_ending(line: &str) -> &str {
        if line.ends_with("\r\n") {
            "\r\n"
        } else if line.ends_with('\n') {
            "\n"
        } else {
            ""
        }
    }

    let original_lines: Vec<_> = contents.split_inclusive('\n').collect();
    let migrated_lines: Vec<_> = migrated.split_inclusive('\n').collect();
    let mut prefix = 0;
    while prefix < original_lines.len()
        && prefix < migrated_lines.len()
        && content(original_lines[prefix]) == content(migrated_lines[prefix])
    {
        prefix += 1;
    }
    let mut suffix = 0;
    let max_suffix = (original_lines.len() - prefix).min(migrated_lines.len() - prefix);
    while suffix < max_suffix
        && content(original_lines[original_lines.len() - 1 - suffix])
            == content(migrated_lines[migrated_lines.len() - 1 - suffix])
    {
        suffix += 1;
    }

    let ending = if contents.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut result = String::with_capacity(migrated.len());
    for (index, line) in original_lines[..prefix].iter().enumerate() {
        result.push_str(line);
        if line_ending(line).is_empty() && !line_ending(migrated_lines[index]).is_empty() {
            result.push_str(ending);
        }
    }
    let original_middle = &original_lines[prefix..original_lines.len() - suffix];
    let migrated_middle = &migrated_lines[prefix..migrated_lines.len() - suffix];
    if original_middle.len() == 1 && migrated_middle.len() == 1 {
        let original_ending = line_ending(original_middle[0]);
        let line = migrated_middle[0];
        result.push_str(content(line));
        if !line_ending(line).is_empty() {
            result.push_str(if original_ending.is_empty() {
                ending
            } else {
                original_ending
            });
        }
    } else {
        for line in migrated_middle {
            result.push_str(content(line));
            if !line_ending(line).is_empty() {
                result.push_str(ending);
            }
        }
    }
    result.push_str(&original_lines[original_lines.len() - suffix..].concat());
    result
}

pub(crate) fn migrate_global() -> Result<(PathBuf, bool), Error> {
    let path = global_config_path()?;
    migrate_global_at(&path)
}

fn migrate_global_at(path: &Path) -> Result<(PathBuf, bool), Error> {
    if let Some(contents) = read_optional(path)?
        && !migrate_output_contents(path, &contents)?.1
    {
        return Ok((path.to_path_buf(), false));
    }
    let _guard = lock_global_at(path)?;
    migrate_global_locked(path)
}

fn migrate_global_locked(path: &Path) -> Result<(PathBuf, bool), Error> {
    let Some(contents) = read_optional(path)? else {
        write_global_at_unlocked(path, &GlobalConfig::default(), false)?;
        return Ok((path.to_path_buf(), true));
    };
    let (migrated, changed) = migrate_output_contents(path, &contents)?;
    if changed {
        let config: GlobalConfig = parse(path, &migrated)?;
        validate_version(path, config.format_version)?;
        validate_global(&config)?;
        write_contents_at(path, &migrated, true)?;
    }
    Ok((path.to_path_buf(), changed))
}

pub(crate) fn global_config_path() -> Result<PathBuf, Error> {
    global_config_path_with(|key| env::var_os(key))
}

pub(crate) fn format_global(config: &GlobalConfig) -> Result<String, Error> {
    validate_global(config)?;
    toml::to_string_pretty(config).map_err(Error::Serialize)
}

pub(crate) fn write_global(config: &GlobalConfig, force: bool) -> Result<PathBuf, Error> {
    let path = global_config_path()?;
    write_global_at(&path, config, force)?;
    Ok(path)
}

fn write_global_at(path: &Path, config: &GlobalConfig, force: bool) -> Result<(), Error> {
    let _guard = lock_global_at(path)?;
    write_global_at_unlocked(path, config, force)
}

fn write_global_at_unlocked(path: &Path, config: &GlobalConfig, force: bool) -> Result<(), Error> {
    let contents = format_global(config)?;
    write_contents_at(path, &contents, force)
}

fn lock_global_at(path: &Path) -> Result<fs::File, Error> {
    let parent = path.parent().ok_or_else(|| Error::Write {
        path: path.to_path_buf(),
        source: io::Error::new(
            io::ErrorKind::InvalidInput,
            "configuration path has no parent",
        ),
    })?;
    fs::create_dir_all(parent).map_err(|source| Error::Write {
        path: parent.to_path_buf(),
        source,
    })?;
    let lock_path = path.with_extension("lock");
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|source| Error::Write {
            path: lock_path.clone(),
            source,
        })?;
    file.lock().map_err(|source| Error::Write {
        path: lock_path,
        source,
    })?;
    Ok(file)
}

fn write_contents_at(path: &Path, contents: &str, force: bool) -> Result<(), Error> {
    let parent = path.parent().ok_or_else(|| Error::Write {
        path: path.to_path_buf(),
        source: io::Error::new(
            io::ErrorKind::InvalidInput,
            "configuration path has no parent",
        ),
    })?;
    fs::create_dir_all(parent).map_err(|source| Error::Write {
        path: parent.to_path_buf(),
        source,
    })?;
    let mut existing_permissions = None;
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !force {
            return Err(Error::Write {
                path: path.to_path_buf(),
                source: io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "configuration already exists; use --force to replace it",
                ),
            });
        }
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(Error::Write {
                path: path.to_path_buf(),
                source: io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "configuration path is not a regular file",
                ),
            });
        }
        existing_permissions = Some(metadata.permissions());
    }
    let temporary = parent.join(format!(".config.toml.{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        use std::io::Write;

        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        // Let the umask filter the final mode, but keep the file private while writing.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if existing_permissions.is_some() {
                0o600
            } else {
                0o644
            });
        }
        let mut file = options.open(&temporary)?;
        #[cfg(unix)]
        let created_permissions = {
            use std::os::unix::fs::PermissionsExt;
            let permissions = file.metadata()?.permissions();
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            permissions
        };
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if let Some(permissions) = existing_permissions {
            fs::set_permissions(&temporary, permissions)?;
        } else {
            #[cfg(unix)]
            fs::set_permissions(&temporary, created_permissions)?;
        }
        if force {
            crate::platform::replace_file(&temporary, path)?;
        } else {
            crate::platform::move_new_file(&temporary, path)?;
        }
        Ok::<(), io::Error>(())
    })();
    if temporary.exists() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|source| Error::Write {
        path: path.to_path_buf(),
        source,
    })
}

fn validate_global(config: &GlobalConfig) -> Result<(), Error> {
    config
        .output
        .validate()
        .map_err(|reason| Error::InvalidGlobal {
            field: "output",
            reason,
        })?;
    config
        .ngrok
        .validate()
        .map_err(|reason| Error::InvalidGlobal {
            field: "ngrok",
            reason,
        })?;
    config
        .cloudflare
        .validate()
        .map_err(|reason| Error::InvalidGlobal {
            field: "cloudflare",
            reason,
        })?;
    #[cfg(windows)]
    if config.caddy_admin.starts_with("unix/") {
        return Err(Error::InvalidGlobal {
            field: "caddy_admin",
            reason: "Unix sockets are not supported on Windows; use an HTTP(S) Admin API URL such as http://127.0.0.1:2019".into(),
        });
    }
    let valid_ip = config.caddy_loopback_host.parse::<IpAddr>().is_ok();
    if !valid_ip
        && (config.caddy_loopback_host.is_empty()
            || config.caddy_loopback_host.contains(['/', ':'])
            || config.caddy_loopback_host.split('.').any(|label| {
                label.is_empty()
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            }))
    {
        return Err(Error::InvalidGlobal {
            field: "caddy_loopback_host",
            reason: "expected an IP address or DNS hostname without scheme or port".into(),
        });
    }
    if config.caddy_client_ip_ranges.is_empty() {
        return Err(Error::InvalidGlobal {
            field: "caddy_client_ip_ranges",
            reason: "at least one IP address or CIDR is required".into(),
        });
    }
    for range in &config.caddy_client_ip_ranges {
        if range.parse::<ipnet::IpNet>().is_err() && range.parse::<IpAddr>().is_err() {
            return Err(Error::InvalidGlobal {
                field: "caddy_client_ip_ranges",
                reason: format!("`{range}` is not an IP address or CIDR"),
            });
        }
    }
    Ok(())
}

pub(crate) fn resolve_run(
    arguments: &RunArgs,
    current_directory: &Path,
    default_bind_address: IpAddr,
) -> Result<ResolvedRunConfig, Error> {
    let mut arguments = arguments.clone();
    arguments.config = arguments.config.map(|path| current_directory.join(path));
    let arguments = &arguments;
    let (project, ignored_local_config) = load_project(arguments, current_directory)?;
    let git_root = find_git_root(current_directory);
    let mut resolved = merge_run(
        arguments,
        project,
        git_root.as_deref(),
        current_directory,
        default_bind_address,
    )?;
    resolved.ignored_local_config = ignored_local_config;
    Ok(resolved)
}

fn load_project(
    arguments: &RunArgs,
    current_directory: &Path,
) -> Result<(Option<ProjectConfig>, Option<PathBuf>), Error> {
    if let Some(path) = arguments.config.as_deref() {
        let base = load_project_file(path, true)?;
        let local_path = path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join("nook.local.toml");
        if local_path == path {
            return Ok((base, None));
        }
        if arguments.local {
            let local = load_project_file(&local_path, true)?;
            return Ok((merge_project(base, local), None));
        }
        let ignored = local_path.exists().then_some(local_path);
        return Ok((base, ignored));
    }

    let base = load_project_file(&current_directory.join("nook.toml"), false)?;
    let local = load_project_file(&current_directory.join("nook.local.toml"), false)?;
    Ok((merge_project(base, local), None))
}

pub(crate) fn load_project_file(
    path: &Path,
    required: bool,
) -> Result<Option<ProjectConfig>, Error> {
    let contents = if required {
        Some(read_required(path)?)
    } else {
        read_optional(path)?
    };
    let Some(contents) = contents else {
        return Ok(None);
    };
    let mut config: ProjectConfig = parse(path, &contents)?;
    let fields: toml::Table = parse(path, &contents)?;
    config.provenance = fields
        .keys()
        .filter(|key| key.as_str() != "env" && key.as_str() != "format_version")
        .map(|key| (key.clone(), path.display().to_string()))
        .collect();
    validate_version(path, config.format_version)?;
    Ok(Some(config))
}

pub(crate) fn merge_project(
    base: Option<ProjectConfig>,
    local: Option<ProjectConfig>,
) -> Option<ProjectConfig> {
    let Some(local) = local else {
        return base;
    };
    let Some(base) = base else {
        return Some(local);
    };
    let mut provenance = base.provenance.clone();
    provenance.extend(local.provenance.clone());
    Some(ProjectConfig {
        provenance,
        format_version: local.format_version,
        name: local.name.or(base.name),
        worktree: local.worktree.or(base.worktree),
        command: local.command.or(base.command),
        tls: local.tls.or(base.tls),
        ngrok_url: local.ngrok_url.or(base.ngrok_url),
        cloudflare_domain: local.cloudflare_domain.or(base.cloudflare_domain),
        overwrite_dns: local.overwrite_dns.or(base.overwrite_dns),
        tunnel: local.tunnel.or(base.tunnel),
        tailscale: local.tailscale.or(base.tailscale),
        funnel: local.funnel.or(base.funnel),
        lan: local.lan.or(base.lan),
        app_port: local.app_port.or(base.app_port),
        strict_port: local.strict_port.or(base.strict_port),
        readiness_warn_after_seconds: local
            .readiness_warn_after_seconds
            .or(base.readiness_warn_after_seconds),
        run_bind_address: local.run_bind_address.or(base.run_bind_address),
        framework: local.framework.or(base.framework),
        env: match (base.env, local.env) {
            (Some(mut base), Some(local)) => {
                base.extend(local);
                Some(base)
            }
            (base, local) => local.or(base),
        },
    })
}

pub(crate) fn merge_run(
    arguments: &RunArgs,
    project: Option<ProjectConfig>,
    git_root: Option<&Path>,
    current_directory: &Path,
    default_bind_address: IpAddr,
) -> Result<ResolvedRunConfig, Error> {
    let project = project.unwrap_or(ProjectConfig {
        provenance: Default::default(),
        format_version: FORMAT_VERSION,
        name: None,
        worktree: None,
        command: None,
        tls: None,
        tunnel: None,
        ngrok_url: None,
        cloudflare_domain: None,
        overwrite_dns: None,
        tailscale: None,
        funnel: None,
        lan: None,
        app_port: None,
        strict_port: None,
        readiness_warn_after_seconds: None,
        run_bind_address: None,
        framework: None,
        env: None,
    });
    let mut provenance = project.provenance.clone();
    for key in [
        "name",
        "command",
        "tls",
        "tunnel",
        "ngrok_url",
        "cloudflare_domain",
        "overwrite_dns",
        "tailscale",
        "funnel",
        "lan",
        "worktree",
        "app_port",
        "strict_port",
        "readiness_warn_after_seconds",
        "run_bind_address",
        "framework",
    ] {
        provenance.entry(key.into()).or_insert_with(|| {
            if key == "run_bind_address" {
                "global/default".into()
            } else if key == "name" {
                "inferred Git root/directory".into()
            } else {
                "default".into()
            }
        });
    }
    for (key, supplied) in [
        ("name", arguments.name.is_some()),
        ("command", !arguments.command.is_empty()),
        ("tls", arguments.no_tls),
        ("tunnel", arguments.tunnel.is_some() || arguments.no_tunnel),
        ("ngrok_url", arguments.ngrok_url.is_some()),
        ("cloudflare_domain", arguments.cloudflare_domain.is_some()),
        ("overwrite_dns", arguments.overwrite_dns),
        (
            "tailscale",
            arguments.tailscale || arguments.funnel || arguments.no_tailscale,
        ),
        (
            "funnel",
            arguments.funnel || arguments.tailscale || arguments.no_tailscale,
        ),
        ("lan", arguments.lan || arguments.no_lan),
        (
            "worktree",
            arguments.worktree.is_some() || arguments.no_worktree,
        ),
        ("app_port", arguments.app_port.is_some()),
        ("strict_port", arguments.strict_port),
        (
            "readiness_warn_after_seconds",
            arguments.readiness_warn_after.is_some(),
        ),
        ("run_bind_address", arguments.run_bind_address.is_some()),
        (
            "framework",
            arguments.framework.is_some() || arguments.no_framework,
        ),
    ] {
        if supplied {
            provenance.insert(key.into(), "CLI".into());
        }
    }
    let lan = arguments.lan || (!arguments.no_lan && project.lan.unwrap_or(false));
    let hostname = resolve_hostname(
        arguments.name.as_deref(),
        project.name.as_deref(),
        git_root,
        current_directory,
    )?;
    let command = if arguments.command.is_empty() {
        project
            .command
            .map(|values| values.into_iter().map(OsString::from).collect())
            .or_else(|| (arguments.runner || arguments.observation).then(Vec::new))
            .ok_or(Error::MissingCommand)?
    } else {
        arguments.command.clone()
    };
    let choice = if arguments.no_tunnel {
        TunnelChoice::None
    } else {
        match arguments.tunnel.as_deref() {
            Some("ngrok") => TunnelChoice::Ngrok,
            Some("cloudflare") => TunnelChoice::Cloudflare,
            _ => project.tunnel.unwrap_or(TunnelChoice::None),
        }
    };
    let tunnel = choice != TunnelChoice::None;
    let ngrok = choice == TunnelChoice::Ngrok;
    let ngrok_url = arguments.ngrok_url.clone().or(project.ngrok_url);
    if arguments.ngrok_url.is_some() && !ngrok {
        return Err(Error::InvalidGlobal {
            field: "ngrok_url",
            reason: "--ngrok-url requires --tunnel ngrok or tunnel='ngrok'".into(),
        });
    }
    if ngrok && let Some(url) = &ngrok_url {
        crate::ngrok::validate_url(url).map_err(|reason| Error::InvalidGlobal {
            field: "ngrok_url",
            reason,
        })?;
    }
    let cloudflare = choice == TunnelChoice::Cloudflare;
    let cloudflare_domain = arguments
        .cloudflare_domain
        .clone()
        .or(project.cloudflare_domain)
        .filter(|_| cloudflare);
    if arguments.cloudflare_domain.is_some() && !cloudflare {
        return Err(Error::InvalidGlobal {
            field: "cloudflare_domain",
            reason: "--cloudflare-domain requires --tunnel cloudflare or tunnel='cloudflare'"
                .into(),
        });
    }
    if let Some(domain) = &cloudflare_domain {
        crate::tunnel::validate_domain(domain).map_err(|reason| Error::InvalidGlobal {
            field: "cloudflare_domain",
            reason,
        })?;
    }
    if arguments.overwrite_dns && !cloudflare {
        return Err(Error::InvalidGlobal {
            field: "overwrite_dns",
            reason: "--overwrite-dns requires --tunnel cloudflare or tunnel='cloudflare'".into(),
        });
    }
    let overwrite_dns =
        cloudflare && (arguments.overwrite_dns || project.overwrite_dns.unwrap_or(false));
    if !tunnel
        && command
            .iter()
            .any(|arg| arg.to_string_lossy().contains("{tunnel_url}"))
    {
        return Err(Error::InvalidGlobal {
            field: "command",
            reason: "{tunnel_url} requires an enabled tunnel".into(),
        });
    }
    let funnel = !arguments.no_tailscale
        && !arguments.tailscale
        && (arguments.funnel || project.funnel.unwrap_or(false));
    let worktree = crate::worktree::resolve(
        crate::worktree::setting(
            &arguments.worktree,
            arguments.no_worktree,
            project.worktree.clone(),
        )
        .as_ref(),
        current_directory,
    )?;
    if worktree.is_some() && funnel {
        return Err(Error::InvalidWorktree("Funnel is not supported in worktree mode; use --no-tailscale or --tailscale for private Serve".into()));
    }
    let hostname = match &worktree {
        Some(identity) => crate::worktree::hostname(&hostname, identity, None)?,
        None => hostname,
    };
    Ok(ResolvedRunConfig {
        provenance,
        tunnel,
        ngrok,
        ngrok_url,
        cloudflare_domain,
        overwrite_dns,
        worktree,
        hostname,
        command,
        tls: if arguments.no_tls {
            false
        } else {
            project.tls.unwrap_or(true)
        },
        tailscale: if arguments.no_tailscale {
            false
        } else {
            funnel || arguments.tailscale || project.tailscale.unwrap_or(false)
        },
        funnel,
        app_port: arguments.app_port.or(project.app_port),
        lan,
        strict_port: arguments.strict_port || project.strict_port.unwrap_or(false),
        force: arguments.force,
        readiness_warn_after_seconds: arguments
            .readiness_warn_after
            .or(project.readiness_warn_after_seconds)
            .unwrap_or(DEFAULT_READINESS_WARN_AFTER_SECONDS),
        bind_address: arguments
            .run_bind_address
            .or(project.run_bind_address)
            .unwrap_or(default_bind_address),
        ignored_local_config: None,
        framework: resolve_framework(arguments, project.framework.as_deref())?,
    })
}

fn resolve_framework(arguments: &RunArgs, project: Option<&str>) -> Result<FrameworkChoice, Error> {
    if arguments.no_framework {
        return Ok(FrameworkChoice::Disabled);
    }
    if let Some(value) = arguments.framework.as_deref() {
        return parse_framework(value);
    }
    match project {
        Some(value) => parse_framework(value),
        None => Ok(FrameworkChoice::Auto),
    }
}

fn parse_framework(value: &str) -> Result<FrameworkChoice, Error> {
    FrameworkChoice::parse(value).map_err(|reason| Error::InvalidFramework {
        value: value.to_owned(),
        reason,
    })
}

fn resolve_hostname(
    cli_name: Option<&str>,
    project_name: Option<&str>,
    git_root: Option<&Path>,
    current_directory: &Path,
) -> Result<String, Error> {
    let inferred = git_root
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .or_else(|| current_directory.file_name().and_then(|name| name.to_str()));
    normalize_hostname(
        cli_name
            .or(project_name)
            .or(inferred)
            .ok_or(Error::MissingName)?,
    )
}

pub(crate) fn infer_project_name(current_directory: &Path) -> Result<String, Error> {
    let hostname = resolve_hostname(
        None,
        None,
        find_git_root(current_directory).as_deref(),
        current_directory,
    )?;
    Ok(hostname
        .strip_suffix(".localhost")
        .unwrap_or(&hostname)
        .to_owned())
}

pub(crate) fn project_name(name: &str) -> Result<String, Error> {
    let hostname = normalize_hostname(name)?;
    Ok(hostname
        .strip_suffix(".localhost")
        .unwrap_or(&hostname)
        .to_owned())
}

pub(crate) fn normalize_hostname(name: &str) -> Result<String, Error> {
    if !name.is_ascii() {
        return invalid_name(name, "only ASCII DNS labels are supported");
    }
    let name = name.to_ascii_lowercase();
    if name == "localhost" {
        return invalid_name(&name, "an application label is required before .localhost");
    }
    if name.contains(".localhost") && !name.ends_with(".localhost") {
        return invalid_name(&name, ".localhost may only appear as the final suffix");
    }
    let labels = name.strip_suffix(".localhost").unwrap_or(&name);
    if labels.is_empty() {
        return invalid_name(&name, "an application label is required");
    }
    for label in labels.split('.') {
        if label.is_empty() {
            return invalid_name(&name, "DNS labels cannot be empty");
        }
        if label.len() > 63 {
            return invalid_name(&name, "DNS labels cannot exceed 63 bytes");
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return invalid_name(
                &name,
                "DNS labels may contain only letters, digits, and hyphens",
            );
        }
        if label.starts_with('-') || label.ends_with('-') {
            return invalid_name(
                &name,
                "DNS labels must start and end with a letter or digit",
            );
        }
    }
    let hostname = if name.ends_with(".localhost") {
        name
    } else {
        format!("{name}.localhost")
    };
    if hostname.len() > 253 {
        return invalid_name(&hostname, "the hostname cannot exceed 253 bytes");
    }
    Ok(hostname)
}

fn invalid_name<T>(name: &str, reason: &'static str) -> Result<T, Error> {
    Err(Error::InvalidName {
        name: name.to_owned(),
        reason,
    })
}

fn find_git_root(current_directory: &Path) -> Option<PathBuf> {
    let output = crate::doctor_io::git_output(
        Command::new("git")
            .arg("-C")
            .arg(current_directory)
            .args(["rev-parse", "--show-toplevel"]),
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    git_root_from_output(output.stdout)
}

#[cfg(unix)]
fn git_root_from_output(mut output: Vec<u8>) -> Option<PathBuf> {
    while output.last().is_some_and(u8::is_ascii_whitespace) {
        output.pop();
    }
    (!output.is_empty()).then(|| PathBuf::from(OsString::from_vec(output)))
}

#[cfg(windows)]
fn git_root_from_output(output: Vec<u8>) -> Option<PathBuf> {
    let path = String::from_utf8_lossy(&output)
        .trim_end_matches(['\r', '\n'])
        .to_owned();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[cfg(unix)]
fn global_config_path_with(get: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, Error> {
    if let Some(directory) = get("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(directory).join("nook/config.toml"));
    }
    get("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|home| home.join(".config/nook/config.toml"))
        .ok_or(Error::MissingHome)
}

#[cfg(windows)]
fn global_config_path_with(get: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, Error> {
    if let Some(directory) = get("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(directory).join("nook/config.toml"));
    }
    get("APPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|directory| directory.join("Nook/config.toml"))
        .ok_or(Error::MissingHome)
}

pub(crate) fn read_required(path: &Path) -> Result<String, Error> {
    fs::read_to_string(path).map_err(|source| Error::Read {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn read_optional(path: &Path) -> Result<Option<String>, Error> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(Error::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

pub(crate) fn parse<T: for<'de> Deserialize<'de>>(path: &Path, contents: &str) -> Result<T, Error> {
    toml::from_str(contents).map_err(|source| Error::Parse {
        path: path.to_path_buf(),
        source,
    })
}

fn validate_version(path: &Path, version: u32) -> Result<(), Error> {
    if version == FORMAT_VERSION {
        Ok(())
    } else {
        Err(Error::UnsupportedVersion {
            path: path.to_path_buf(),
            version,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ColorMode, Error, GlobalConfig, LanIpMode, OutputSettings, OutputUrl, ProjectConfig,
        default_run_bind_address, format_global, global_config_path_with, load_global_at,
        merge_run, migrate_global_at, migrate_output_contents, normalize_hostname,
        output_migration_needed, preserve_existing_line_endings, resolve_hostname,
        update_global_at, validate_global, write_global_at,
    };
    use crate::cli::{Cli, Command};
    use crate::framework::{Framework, FrameworkChoice};
    use clap::Parser;
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    #[cfg(unix)]
    fn global_path_prefers_xdg_and_falls_back_to_home() {
        let xdg = global_config_path_with(|key| match key {
            "XDG_CONFIG_HOME" => Some(OsString::from("/xdg")),
            "HOME" => Some(OsString::from("/home/user")),
            _ => None,
        })
        .unwrap();
        assert_eq!(xdg, Path::new("/xdg/nook/config.toml"));
        let home =
            global_config_path_with(|key| (key == "HOME").then(|| OsString::from("/home/user")))
                .unwrap();
        assert_eq!(home, Path::new("/home/user/.config/nook/config.toml"));
    }

    #[test]
    #[cfg(windows)]
    fn global_path_uses_roaming_app_data_on_windows() {
        let path = global_config_path_with(|key| {
            (key == "APPDATA").then(|| OsString::from(r"C:\Users\dev\AppData\Roaming"))
        })
        .unwrap();
        assert_eq!(
            path,
            Path::new(r"C:\Users\dev\AppData\Roaming\Nook\config.toml")
        );
    }

    #[test]
    fn global_defaults_include_admin_api_and_empty_overrides() {
        let config = GlobalConfig::default();
        assert_eq!(config.caddy_admin, "http://127.0.0.1:2019");
        assert!(config.https_server.is_none() && config.http_server.is_none());
        assert_eq!(config.run_bind_address.to_string(), "127.0.0.1");
        assert_eq!(config.caddy_loopback_host, "127.0.0.1");
        assert_eq!(config.caddy_client_ip_ranges, ["127.0.0.0/8", "::1"]);
        assert_eq!(config.output, OutputSettings::default());
        assert_eq!(config.output.lan_ips, LanIpMode::Auto);
        assert_eq!(config.output.color, ColorMode::Auto);
        assert!(config.output.show.contains(&OutputUrl::Local));
        assert!(config.output.show.contains(&OutputUrl::Tailscale));
    }

    #[test]
    fn output_migration_detects_missing_settings_without_rejecting_old_configs() {
        let path = Path::new("config.toml");
        assert!(output_migration_needed(path, "format_version = 1\n").unwrap());
        assert!(output_migration_needed(path, "[output]\nshow = [\"local\"]\n").unwrap());
        assert!(
            !output_migration_needed(
                path,
                "[output]\nshow = [\"local\"]\nlan_ips = \"all\"\ncolor = \"never\"\n",
            )
            .unwrap()
        );
        let (migrated, changed) = migrate_output_contents(
            path,
            "output = { show = [\"local\"] } # keep inline comment\n",
        )
        .unwrap();
        assert!(changed);
        assert!(migrated.contains("# keep inline comment"));
        assert!(migrated.contains("lan_ips"));
        assert!(migrated.contains("color"));
        let (crlf, changed) =
            migrate_output_contents(path, "format_version = 1\r\n# keep CRLF\r\n").unwrap();
        assert!(changed);
        assert!(crlf.contains("# keep CRLF\r\n"));
        assert!(!crlf.replace("\r\n", "").contains('\n'));

        let mixed = "format_version = 1\r\n# keep LF\n# keep CRLF\r\n";
        let (mixed_migrated, changed) = migrate_output_contents(path, mixed).unwrap();
        assert!(changed);
        assert!(mixed_migrated.starts_with("format_version = 1\r\n"));
        assert!(mixed_migrated.ends_with("# keep LF\n# keep CRLF\r\n"));
        assert_eq!(
            preserve_existing_line_endings(
                "first\r\nsecond\nthird\r\n",
                "first\r\nsecond\ninserted\nthird\r\n",
            ),
            "first\r\nsecond\ninserted\r\nthird\r\n"
        );

        let mut config = GlobalConfig::default();
        config.output.show.clear();
        assert!(matches!(
            validate_global(&config),
            Err(Error::InvalidGlobal {
                field: "output",
                ..
            })
        ));
    }

    #[test]
    fn output_migration_handles_eof_without_a_trailing_newline() {
        let path = Path::new("config.toml");
        for input in [
            "format_version = 1\n[output]\nshow = [\"local\"]",
            "format_version = 1\n[output]\nshow = [\"local\"] # keep",
            "format_version = 1\r\n[output]\r\nshow = [\"local\"]",
            "format_version = 1\r\n[output]\r\nshow = [\"local\"] # keep",
            "format_version = 1\n[output]\nshow = [\"local\"]\n\n[other]\nvalue = true",
            "format_version = 1\r\n[output]\r\nshow = [\"local\"]\r\n\r\n[other]\r\nvalue = true",
        ] {
            let (migrated, changed) = migrate_output_contents(path, input).unwrap();
            assert!(changed, "{input:?}");
            assert!(migrated.contains("lan_ips = \"auto\""), "{migrated:?}");
            if input.ends_with("# keep") {
                let ending = if input.contains("\r\n") { "\r\n" } else { "\n" };
                assert!(
                    migrated.contains(&format!("# keep{ending}")),
                    "{migrated:?}"
                );
            }
            let (_, changed_again) = migrate_output_contents(path, &migrated)
                .unwrap_or_else(|error| panic!("{input:?} produced {migrated:?}: {error}"));
            assert!(!changed_again, "{input:?} produced {migrated:?}");
            if input.contains("\r\n") {
                assert!(!migrated.replace("\r\n", "").contains('\n'), "{migrated:?}");
            }
        }
    }

    #[test]
    fn output_migration_preserves_mixed_endings_around_edits() {
        let path = Path::new("config.toml");
        let inline = "format_version = 1\r\noutput = { show = [\"local\"] }\n# tail\r\n";
        let (migrated, changed) = migrate_output_contents(path, inline).unwrap();
        assert!(changed);
        assert!(migrated.starts_with("format_version = 1\r\n"));
        let tail = migrated.find("# tail").unwrap();
        assert!(migrated[..tail].ends_with("}\n"), "{migrated:?}");
        assert!(migrated.ends_with("# tail\r\n"));

        let table = "[output]\r\nshow = [\"local\"]\n# tail\r\n";
        let (migrated, changed) = migrate_output_contents(path, table).unwrap();
        assert!(changed);
        assert!(migrated.starts_with("[output]\r\nshow = [\"local\"]\n"));
        assert!(migrated.ends_with("# tail\r\n"));
    }

    #[test]
    fn up_to_date_migration_does_not_acquire_the_write_lock() {
        let directory = temporary_directory();
        let path = directory.join("config.toml");
        fs::write(&path, format_global(&GlobalConfig::default()).unwrap()).unwrap();
        fs::create_dir(path.with_extension("lock")).unwrap();

        let (migrated_path, changed) = migrate_global_at(&path).unwrap();
        assert_eq!(migrated_path, path);
        assert!(!changed);

        fs::write(
            &path,
            "format_version = 1\ncaddy_admin = \"http://127.0.0.1:2019\"\n",
        )
        .unwrap();
        assert!(migrate_global_at(&path).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn global_configuration_is_serialized_and_written_safely() {
        let directory = temporary_directory();
        let path = directory.join("nested/config.toml");
        let config = GlobalConfig::default();

        write_global_at(&path, &config, false).unwrap();
        let contents = fs::read_to_string(&path).unwrap();
        assert_eq!(contents, format_global(&config).unwrap());
        assert!(contents.contains("caddy_admin = \"http://127.0.0.1:2019\""));
        assert!(write_global_at(&path, &config, false).is_err());

        let mut replacement = GlobalConfig::default();
        replacement.set_caddy_admin("http://127.0.0.1:2020".into());
        write_global_at(&path, &replacement, true).unwrap();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("http://127.0.0.1:2020")
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn global_updates_serialize_read_modify_write_cycles() {
        let directory = temporary_directory();
        let path = directory.join("config.toml");
        write_global_at(&path, &GlobalConfig::default(), false).unwrap();

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let first_path = path.clone();
        let first = std::thread::spawn(move || {
            update_global_at(&first_path, |config| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                config.set_caddy_admin("http://127.0.0.1:2020".into());
                Ok(())
            })
            .unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (second_tx, second_rx) = std::sync::mpsc::channel();
        let second_path = path.clone();
        let second = std::thread::spawn(move || {
            ready_tx.send(()).unwrap();
            update_global_at(&second_path, |config| {
                second_tx.send(()).unwrap();
                config.set_run_bind_address("127.0.0.2".parse().unwrap());
                Ok(())
            })
            .unwrap();
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let second_started_early = second_rx.recv_timeout(Duration::from_millis(200)).is_ok();
        release_tx.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        assert!(
            !second_started_early,
            "second update entered during the first"
        );

        let config = load_global_at(&path).unwrap();
        assert_eq!(config.caddy_admin, "http://127.0.0.1:2020");
        assert_eq!(
            config.run_bind_address,
            "127.0.0.2".parse::<std::net::IpAddr>().unwrap()
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn docker_network_settings_are_validated() {
        let mut config = GlobalConfig {
            run_bind_address: "172.30.0.1".parse().unwrap(),
            caddy_loopback_host: "host.docker.internal".into(),
            caddy_client_ip_ranges: vec!["172.30.0.1/32".into()],
            ..GlobalConfig::default()
        };
        validate_global(&config).unwrap();
        config.caddy_client_ip_ranges = vec!["not-a-range".into()];
        assert!(matches!(
            validate_global(&config),
            Err(Error::InvalidGlobal { .. })
        ));
    }

    #[test]
    fn cli_values_override_project_values() {
        let run = run_args(&[
            "run",
            "--name",
            "cli",
            "--no-tls",
            "--app-port",
            "9000",
            "--strict-port",
            "--force",
            "--readiness-warn-after",
            "5",
            "--",
            "cli-command",
        ]);
        let resolved = merge_run(
            &run,
            Some(project()),
            Some(Path::new("/git")),
            Path::new("/cwd"),
            default_run_bind_address(),
        )
        .unwrap();
        assert_eq!(resolved.hostname, "cli.localhost");
        assert_eq!(resolved.command, ["cli-command"]);
        assert!(!resolved.tls);
        assert_eq!(resolved.app_port, Some(9000));
        assert!(resolved.strict_port);
        assert!(resolved.force);
        assert_eq!(resolved.readiness_warn_after_seconds, 5);
    }

    #[test]
    fn project_values_and_defaults_are_used_without_cli_values() {
        let resolved = merge_run(
            &run_args(&["run"]),
            Some(project()),
            Some(Path::new("/git")),
            Path::new("/cwd"),
            default_run_bind_address(),
        )
        .unwrap();
        assert_eq!(resolved.hostname, "project.localhost");
        assert_eq!(resolved.command, ["project-command"]);
        assert!(resolved.tls);
        assert_eq!(resolved.app_port, Some(8000));
        assert!(!resolved.strict_port);
        assert!(!resolved.force);
        assert_eq!(resolved.readiness_warn_after_seconds, 20);
    }

    #[test]
    fn overwrite_dns_applies_only_to_cloudflare_tunnels() {
        let resolve = |arguments: &[&str], tunnel, overwrite_dns| {
            let mut project = project();
            project.tunnel = tunnel;
            project.overwrite_dns = overwrite_dns;
            merge_run(
                &run_args(arguments),
                Some(project),
                None,
                Path::new("/cwd"),
                default_run_bind_address(),
            )
        };
        let cloudflare = Some(super::TunnelChoice::Cloudflare);
        assert!(
            resolve(&["run"], cloudflare, Some(true))
                .unwrap()
                .overwrite_dns
        );
        assert!(!resolve(&["run"], cloudflare, None).unwrap().overwrite_dns);
        assert!(
            resolve(&["run", "--overwrite-dns"], cloudflare, None)
                .unwrap()
                .overwrite_dns
        );
        assert!(
            !resolve(&["run", "--no-tunnel"], cloudflare, Some(true))
                .unwrap()
                .overwrite_dns
        );
        assert!(matches!(
            resolve(&["run", "--overwrite-dns"], None, None),
            Err(Error::InvalidGlobal {
                field: "overwrite_dns",
                ..
            })
        ));
    }

    #[test]
    fn lan_preserves_configured_bind_address_and_the_local_route() {
        let mut project = project();
        project.run_bind_address = Some("::1".parse().unwrap());
        let resolved = merge_run(
            &run_args(&["run", "--lan"]),
            Some(project),
            None,
            Path::new("/cwd"),
            "127.0.0.2".parse().unwrap(),
        )
        .unwrap();
        assert!(resolved.lan);
        assert_eq!(resolved.bind_address.to_string(), "::1");
        assert_eq!(resolved.hostname, "project.localhost");
        assert!(resolved.tls);
    }

    #[test]
    fn lan_file_and_cli_precedence_preserves_explicit_false() {
        let directory = temporary_directory();
        for (base, local, flag, expected) in [
            (None, None, None, false),
            (Some(true), None, None, true),
            (Some(false), Some(true), None, true),
            (Some(true), Some(false), None, false),
            (Some(false), Some(false), Some("--lan"), true),
            (Some(true), Some(true), Some("--no-lan"), false),
            (Some(true), Some(false), Some("--lan"), true),
            (Some(false), Some(true), Some("--no-lan"), false),
        ] {
            let setting = |value: Option<bool>| {
                value
                    .map(|value| format!("lan = {value}\n"))
                    .unwrap_or_default()
            };
            fs::write(directory.join("nook.toml"), format!(
                "format_version = 1\ncommand = [\"server\"]\nrun_bind_address = \"127.0.0.2\"\n{}", setting(base)
            )).unwrap();
            fs::write(
                directory.join("nook.local.toml"),
                format!("format_version = 1\n{}", setting(local)),
            )
            .unwrap();
            let arguments = match flag {
                Some(flag) => run_args(&["run", flag]),
                None => run_args(&["run"]),
            };
            let resolved = resolve_run(&arguments, &directory).unwrap();
            assert_eq!(
                resolved.lan, expected,
                "base={base:?}, local={local:?}, flag={flag:?}"
            );
            assert_eq!(resolved.bind_address.to_string(), "127.0.0.2");
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn lan_bind_defaults_to_loopback_and_accepts_direct_access_overrides() {
        for address in [None, Some("127.0.0.1"), Some("0.0.0.0")] {
            let mut project = project();
            project.lan = Some(true);
            let args = match address {
                Some(value) => run_args(&["run", "--run-bind-address", value]),
                None => run_args(&["run"]),
            };
            let resolved = merge_run(
                &args,
                Some(project),
                None,
                Path::new("/cwd"),
                default_run_bind_address(),
            )
            .unwrap();
            assert!(resolved.lan);
            assert_eq!(
                resolved.bind_address.to_string(),
                address.unwrap_or("127.0.0.1")
            );
        }
    }

    #[test]
    fn bind_address_precedence_is_cli_then_project_then_global() {
        for (cli, project_address, expected) in [
            (Some("::1"), Some("127.0.0.2"), "::1"),
            (Some("0.0.0.0"), None, "0.0.0.0"),
            (None, Some("127.0.0.2"), "127.0.0.2"),
            (None, None, "127.0.0.3"),
        ] {
            let mut project = project();
            project.run_bind_address = project_address.map(|address| address.parse().unwrap());
            let args = match cli {
                Some(address) => run_args(&["run", "--run-bind-address", address]),
                None => run_args(&["run"]),
            };
            let resolved = merge_run(
                &args,
                Some(project),
                None,
                Path::new("/cwd"),
                "127.0.0.3".parse().unwrap(),
            )
            .unwrap();
            assert_eq!(resolved.bind_address.to_string(), expected);
            assert!(!resolved.lan);
        }
    }

    #[test]
    fn tailscale_exposure_is_off_by_default_and_cli_flags_override_the_project() {
        for (flag, project_value, expected) in [
            (None, None, false),
            (None, Some(true), true),
            (None, Some(false), false),
            (Some("--tailscale"), Some(false), true),
            (Some("--tailscale"), None, true),
            (Some("--funnel"), None, true),
            (Some("--funnel"), Some(false), true),
            (Some("--funnel"), Some(true), true),
            (Some("--no-tailscale"), Some(true), false),
            (Some("--no-tailscale"), None, false),
        ] {
            let mut project = project();
            project.tailscale = project_value;
            let args = run_args(&["run"].into_iter().chain(flag).collect::<Vec<_>>());
            let resolved = merge_run(
                &args,
                Some(project),
                None,
                Path::new("/cwd"),
                default_run_bind_address(),
            )
            .unwrap();
            assert_eq!(
                resolved.tailscale, expected,
                "{flag:?} with project {project_value:?}"
            );
        }
        let both = Cli::try_parse_from(["nook", "run", "--tailscale", "--no-tailscale"]);
        assert!(both.is_err(), "--tailscale and --no-tailscale conflict");
    }

    #[test]
    fn funnel_configuration_respects_cli_exposure_overrides() {
        for (flag, configured, private, exposure, public) in [
            (None, None, None, false, false),
            (None, Some(false), None, false, false),
            (None, Some(true), None, true, true),
            (None, Some(true), Some(false), true, true),
            (None, Some(true), Some(true), true, true),
            (None, Some(false), Some(true), true, false),
            (Some("--funnel"), Some(false), None, true, true),
            (Some("--tailscale"), Some(true), None, true, false),
            (Some("--no-tailscale"), Some(true), Some(true), false, false),
        ] {
            let mut project = project();
            project.funnel = configured;
            project.tailscale = private;
            let args = run_args(&["run"].into_iter().chain(flag).collect::<Vec<_>>());
            let resolved = merge_run(
                &args,
                Some(project),
                None,
                Path::new("/cwd"),
                default_run_bind_address(),
            )
            .unwrap();
            assert_eq!(
                (resolved.tailscale, resolved.funnel),
                (exposure, public),
                "{flag:?}, funnel={configured:?}, tailscale={private:?}"
            );
        }
    }

    #[test]
    fn lan_and_funnel_can_be_disabled_independently() {
        for (flag, lan, funnel) in [("--no-lan", false, true), ("--no-tailscale", true, false)] {
            let mut project = project();
            project.lan = Some(true);
            project.funnel = Some(true);
            let resolved = merge_run(
                &run_args(&["run", flag]),
                Some(project),
                None,
                Path::new("/cwd"),
                default_run_bind_address(),
            )
            .unwrap();
            assert_eq!(resolved.lan, lan, "{flag}");
            assert_eq!(resolved.funnel, funnel, "{flag}");
            assert_eq!(resolved.tailscale, funnel, "{flag}");
            assert!(resolved.bind_address.is_loopback(), "{flag}");
        }
    }

    #[test]
    fn command_is_required_after_merge() {
        assert!(matches!(
            merge_run(
                &run_args(&["run"]),
                None,
                Some(Path::new("/git")),
                Path::new("/cwd"),
                default_run_bind_address(),
            ),
            Err(Error::MissingCommand)
        ));
    }

    #[test]
    fn explicit_missing_file_and_unknown_version_fail() {
        let directory = temporary_directory();
        let missing = directory.join("missing.toml");
        let run = run_args(&["run", "--config", missing.to_str().unwrap(), "--", "server"]);
        assert!(matches!(
            resolve_run(&run, &directory),
            Err(Error::Read { .. })
        ));
        let invalid = directory.join("invalid.toml");
        fs::write(&invalid, "format_version = 2\ncommand = [\"server\"]\n").unwrap();
        let run = run_args(&["run", "--config", invalid.to_str().unwrap()]);
        assert!(matches!(
            resolve_run(&run, &directory),
            Err(Error::UnsupportedVersion { version: 2, .. })
        ));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn conventional_local_configuration_overrides_base_fields() {
        let directory = temporary_directory();
        fs::write(
            directory.join("nook.toml"),
            concat!(
                "format_version = 1\n",
                "name = \"base\"\n",
                "command = [\"base-command\"]\n",
                "tls = true\n",
                "tailscale = true\n",
                "funnel = true\n",
                "app_port = 8000\n",
                "strict_port = true\n",
                "readiness_warn_after_seconds = 20\n",
                "run_bind_address = \"127.0.0.2\"\n",
            ),
        )
        .unwrap();
        fs::write(
            directory.join("nook.local.toml"),
            concat!(
                "format_version = 1\n",
                "name = \"local\"\n",
                "command = [\"local-command\"]\n",
                "tls = false\n",
                "tailscale = false\n",
                "funnel = false\n",
                "strict_port = false\n",
                "readiness_warn_after_seconds = 5\n",
                "run_bind_address = \"0.0.0.0\"\n",
            ),
        )
        .unwrap();

        let resolved = resolve_run(&run_args(&["run"]), &directory).unwrap();
        assert_eq!(resolved.hostname, "local.localhost");
        assert_eq!(resolved.command, ["local-command"]);
        assert!(!resolved.tls);
        assert!(!resolved.tailscale);
        assert!(!resolved.funnel);
        assert_eq!(resolved.app_port, Some(8000));
        assert!(!resolved.strict_port);
        assert_eq!(resolved.readiness_warn_after_seconds, 5);
        assert_eq!(resolved.bind_address.to_string(), "0.0.0.0");
        assert!(resolved.ignored_local_config.is_none());

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn conventional_local_configuration_can_exist_without_base() {
        let directory = temporary_directory();
        fs::write(
            directory.join("nook.local.toml"),
            "format_version = 1\nname = \"local-only\"\ncommand = [\"server\"]\nlan = true\n",
        )
        .unwrap();

        let resolved = resolve_run(&run_args(&["run"]), &directory).unwrap();
        assert_eq!(resolved.hostname, "local-only.localhost");
        assert_eq!(resolved.command, ["server"]);
        assert!(resolved.lan);

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn explicit_configuration_ignores_or_applies_its_local_neighbor() {
        let directory = temporary_directory();
        let base = directory.join("custom.toml");
        let local = directory.join("nook.local.toml");
        fs::write(
            &base,
            "format_version = 1\nname = \"base\"\ncommand = [\"server\"]\n",
        )
        .unwrap();
        fs::write(&local, "format_version = 1\nname = \"local\"\nlan = true\n").unwrap();

        let base_path = base.to_str().unwrap();
        let ignored = resolve_run(&run_args(&["run", "--config", base_path]), &directory).unwrap();
        assert_eq!(ignored.hostname, "base.localhost");
        assert!(!ignored.lan);
        assert_eq!(
            ignored.ignored_local_config.as_deref(),
            Some(local.as_path())
        );

        let applied = resolve_run(
            &run_args(&["run", "--config", base_path, "--local"]),
            &directory,
        )
        .unwrap();
        assert_eq!(applied.hostname, "local.localhost");
        assert!(applied.lan);
        assert!(applied.ignored_local_config.is_none());

        fs::remove_file(&local).unwrap();
        assert!(matches!(
            resolve_run(
                &run_args(&["run", "--config", base_path, "--local"]),
                &directory
            ),
            Err(Error::Read { path, .. }) if path == local
        ));

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn explicit_local_file_is_not_loaded_twice() {
        let directory = temporary_directory();
        let local = directory.join("nook.local.toml");
        fs::write(
            &local,
            "format_version = 1\nname = \"local\"\ncommand = [\"server\"]\n",
        )
        .unwrap();
        let resolved = resolve_run(
            &run_args(&["run", "--config", local.to_str().unwrap(), "--local"]),
            &directory,
        )
        .unwrap();
        assert_eq!(resolved.hostname, "local.localhost");
        assert!(resolved.ignored_local_config.is_none());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_local_configuration_reports_its_own_path() {
        let directory = temporary_directory();
        let local = directory.join("nook.local.toml");
        fs::write(&local, "format_version = 2\ncommand = [\"server\"]\n").unwrap();
        assert!(matches!(
            resolve_run(&run_args(&["run"]), &directory),
            Err(Error::UnsupportedVersion { path, version: 2 }) if path == local
        ));
        fs::write(&local, "format_version = 1\nunknown = true\n").unwrap();
        assert!(matches!(
            resolve_run(&run_args(&["run", "--", "server"]), &directory),
            Err(Error::Parse { path, .. }) if path == local
        ));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn project_environment_overrides_individual_keys_and_v1_rejects_apps() {
        let base: ProjectConfig =
            toml::from_str("format_version = 1\n[env]\nKEEP = \"base\"\nOVERRIDE = \"base\"\n")
                .unwrap();
        let local: ProjectConfig =
            toml::from_str("format_version = 1\n[env]\nOVERRIDE = \"local\"\nADDED = \"local\"\n")
                .unwrap();
        let merged = super::merge_project(Some(base), Some(local)).unwrap();
        let environment = merged.env.unwrap();
        assert_eq!(environment["KEEP"], "base");
        assert_eq!(environment["OVERRIDE"], "local");
        assert_eq!(environment["ADDED"], "local");
        assert!(
            toml::from_str::<ProjectConfig>(
                "format_version = 1\n[[apps]]\nid = \"api\"\ndir = \".\"\n",
            )
            .is_err()
        );
    }

    #[test]
    fn command_must_be_a_toml_array() {
        assert!(
            toml::from_str::<ProjectConfig>("format_version = 1\ncommand = \"bun dev\"\n").is_err()
        );
    }

    #[test]
    fn framework_comes_from_project_then_cli() {
        let directory = temporary_directory();
        fs::write(
            directory.join("nook.toml"),
            "format_version = 1\nname = \"app\"\ncommand = [\"nuxt\", \"dev\"]\nframework = \"nuxt\"\n",
        )
        .unwrap();
        let from_file = resolve_run(&run_args(&["run"]), &directory).unwrap();
        assert_eq!(
            from_file.framework,
            FrameworkChoice::Forced(Framework::Nuxt)
        );

        let from_cli = resolve_run(&run_args(&["run", "--framework", "vite"]), &directory).unwrap();
        assert_eq!(from_cli.framework, FrameworkChoice::Forced(Framework::Vite));

        let disabled = resolve_run(&run_args(&["run", "--no-framework"]), &directory).unwrap();
        assert_eq!(disabled.framework, FrameworkChoice::Disabled);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn unknown_framework_is_rejected() {
        let directory = temporary_directory();
        fs::write(
            directory.join("nook.toml"),
            "format_version = 1\ncommand = [\"server\"]\nframework = \"angular\"\n",
        )
        .unwrap();
        assert!(matches!(
            resolve_run(&run_args(&["run"]), &directory),
            Err(Error::InvalidFramework { value, .. }) if value == "angular"
        ));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn name_priority_is_cli_then_project_then_git_then_current_directory() {
        assert_eq!(
            resolve_hostname(
                Some("cli"),
                Some("project"),
                Some(Path::new("/roots/git")),
                Path::new("/work/current")
            )
            .unwrap(),
            "cli.localhost"
        );
        assert_eq!(
            resolve_hostname(
                None,
                Some("project"),
                Some(Path::new("/roots/git")),
                Path::new("/work/current")
            )
            .unwrap(),
            "project.localhost"
        );
        assert_eq!(
            resolve_hostname(
                None,
                None,
                Some(Path::new("/roots/git")),
                Path::new("/work/current")
            )
            .unwrap(),
            "git.localhost"
        );
        assert_eq!(
            resolve_hostname(None, None, None, Path::new("/work/current")).unwrap(),
            "current.localhost"
        );
    }

    #[test]
    #[cfg(unix)]
    fn non_utf8_git_root_falls_back_to_the_current_directory_name() {
        use std::os::unix::ffi::OsStrExt;

        let git_root = super::git_root_from_output(b"/roots/git-\xff\n".to_vec()).unwrap();
        assert_eq!(git_root.as_os_str().as_bytes(), b"/roots/git-\xff");
        assert_eq!(
            resolve_hostname(None, None, Some(&git_root), Path::new("/work/current")).unwrap(),
            "current.localhost"
        );
    }

    #[test]
    fn normalizes_valid_names() {
        assert_eq!(normalize_hostname("API").unwrap(), "api.localhost");
        assert_eq!(
            normalize_hostname("api.neotamia").unwrap(),
            "api.neotamia.localhost"
        );
        assert_eq!(
            normalize_hostname("Api.Localhost").unwrap(),
            "api.localhost"
        );
    }

    #[test]
    fn rejects_invalid_dns_labels() {
        for name in [
            "équipe",
            "api_name",
            "-api",
            "api-",
            "api..dev",
            "localhost",
            "api.localhost.dev",
        ] {
            assert!(
                matches!(normalize_hostname(name), Err(Error::InvalidName { .. })),
                "{name} should fail"
            );
        }
        assert!(matches!(
            normalize_hostname(&"a".repeat(64)),
            Err(Error::InvalidName { .. })
        ));
    }

    fn project() -> ProjectConfig {
        ProjectConfig {
            provenance: Default::default(),
            tunnel: None,
            ngrok_url: None,
            cloudflare_domain: None,
            overwrite_dns: None,
            worktree: None,
            format_version: 1,
            name: Some("project".into()),
            command: Some(vec!["project-command".into()]),
            tls: Some(true),
            tailscale: None,
            funnel: None,
            lan: None,
            app_port: Some(8000),
            strict_port: Some(false),
            readiness_warn_after_seconds: Some(20),
            run_bind_address: None,
            framework: None,
            env: None,
        }
    }

    fn resolve_run(
        arguments: &crate::cli::RunArgs,
        current_directory: &Path,
    ) -> Result<super::ResolvedRunConfig, Error> {
        super::resolve_run(arguments, current_directory, default_run_bind_address())
    }

    fn run_args(arguments: &[&str]) -> crate::cli::RunArgs {
        let cli =
            Cli::try_parse_from(std::iter::once("nook").chain(arguments.iter().copied())).unwrap();
        let Command::Run(run) = cli.command else {
            panic!("expected run")
        };
        run
    }

    fn temporary_directory() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("nook-config-{}-{unique}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TunnelChoice {
    None,
    Cloudflare,
    Ngrok,
}
