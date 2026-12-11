//! Versioned persistent aliases, run leases, and recovery operations.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

// v3 has Compose, Cloudflare and combined legacy shapes. v4 introduced
// provider-aware tunnels; v5 combined Compose and Cloudflare. v6 retains both.
const FORMAT_VERSION: u32 = 6;

#[derive(Debug)]
pub(crate) enum Error {
    MissingHome,
    InvalidJson(serde_json::Error),
    MissingVersion,
    UnsupportedVersion(u64),
    Io { path: PathBuf, source: io::Error },
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHome => write!(formatter, "cannot locate the state directory"),
            Self::InvalidJson(error) => write!(formatter, "invalid state registry: {error}"),
            Self::MissingVersion => {
                write!(formatter, "state registry has no numeric format_version")
            }
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported state format_version {version}")
            }
            Self::Io { path, source } => {
                write!(formatter, "state I/O error at {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidJson(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Registry {
    #[serde(default)]
    pub(crate) preparing: BTreeMap<Uuid, StartingRun>,
    #[serde(default)]
    pub(crate) tunnels: BTreeMap<Uuid, crate::tunnel::Registration>,
    pub(crate) format_version: u32,
    #[serde(default)]
    pub(crate) aliases: BTreeMap<String, Alias>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) compose_projects: BTreeMap<String, crate::compose::Project>,
    #[serde(default)]
    pub(crate) leases: BTreeMap<Uuid, Lease>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) workspace_groups: BTreeMap<Uuid, WorkspaceGroup>,
    #[serde(default)]
    pub(crate) tailscale: TailscaleState,
    #[serde(default)]
    pub(crate) selected_servers: SelectedServers,
    pub(crate) last_synchronized_at_unix_ms: Option<u64>,
    #[serde(default)]
    pub(crate) pending_operations: Vec<PendingOperation>,
}

impl Registry {
    pub(crate) fn empty() -> Self {
        Self {
            format_version: FORMAT_VERSION,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Alias {
    #[serde(default = "Uuid::new_v4")]
    pub(crate) id: Uuid,
    pub(crate) hostname: String,
    pub(crate) target: String,
    pub(crate) scheme: Scheme,
    #[serde(default = "default_true")]
    pub(crate) tls: bool,
    pub(crate) preserve_host: bool,
    /// Run hostname whose upstream this alias follows when the run restarts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) follows: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lease {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worktree: Option<crate::worktree::Identity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) workspace_supervisor: Option<WorkspaceSupervisor>,
    #[serde(default)]
    pub(crate) lan: bool,
    pub(crate) id: Uuid,
    pub(crate) hostname: String,
    pub(crate) target: String,
    pub(crate) scheme: Scheme,
    #[serde(default = "default_true")]
    pub(crate) tls: bool,
    pub(crate) pid: u32,
    pub(crate) pgid: i32,
    pub(crate) process_start_time_ticks: u64,
    pub(crate) state: LeaseState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceSupervisor {
    pub(crate) pid: u32,
    pub(crate) process_start_time_ticks: u64,
}

/// Independent of app leases, which are replaced whenever a member restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceGroup {
    pub(crate) supervisor: WorkspaceSupervisor,
    pub(crate) runner: Option<Lease>,
    // OsString serde preserves Unix bytes and Windows code units. Older journals
    // remain readable, but an unknown original path cannot authorize recovery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) session_path: Option<OsString>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Scheme {
    Http,
    Https,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LeaseState {
    Starting,
    Ready,
}

/// Tailscale Serve registrations created by Nook, keyed by tailnet HTTPS port.
///
/// A registration is written before the Serve change is applied and removed
/// only after Tailscale confirms the removal, so it doubles as the journal for
/// interrupted operations. Its owner is the UUID of a lease or alias.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TailscaleState {
    pub(crate) dns_name: Option<String>,
    #[serde(default)]
    pub(crate) registrations: BTreeMap<u16, ServeRegistration>,
    #[serde(default)]
    pub(crate) preferred_ports: BTreeMap<String, u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServeRegistration {
    /// Public exposure must be explicitly requested; older registrations are private.
    #[serde(default)]
    pub(crate) funnel: bool,
    pub(crate) owner_id: Uuid,
    pub(crate) hostname: String,
    pub(crate) target: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SelectedServers {
    pub(crate) https: Option<String>,
    pub(crate) http: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PendingOperation {
    pub(crate) id: Uuid,
    pub(crate) kind: PendingOperationKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum PendingOperationKind {
    InstallRoute {
        hostname: String,
        target: String,
        scheme: Scheme,
        owner_id: Uuid,
        #[serde(default = "default_true")]
        tls: bool,
    },
    RestoreRoute {
        hostname: String,
        target: String,
        scheme: Scheme,
        owner_id: Uuid,
        #[serde(default = "default_true")]
        tls: bool,
    },
    RemoveRoute {
        hostname: String,
        owner_id: Uuid,
        #[serde(default = "default_true")]
        tls: bool,
    },
    StartProcess {
        hostname: String,
        target: String,
        scheme: Scheme,
        owner_id: Uuid,
        #[serde(default = "default_true")]
        tls: bool,
    },
    FinalizeLease {
        lease_id: Uuid,
    },
}

pub(crate) fn decode(contents: &[u8]) -> Result<Registry, Error> {
    let value: Value = serde_json::from_slice(contents).map_err(Error::InvalidJson)?;
    let version = value
        .get("format_version")
        .and_then(Value::as_u64)
        .ok_or(Error::MissingVersion)?;
    match version {
        1 => migrate_v1(value),
        2..=6 => {
            let mut registry: Registry =
                serde_json::from_value(value).map_err(Error::InvalidJson)?;
            registry.format_version = FORMAT_VERSION;
            Ok(registry)
        }
        other => Err(Error::UnsupportedVersion(other)),
    }
}

/// Version 2 only adds the `tailscale` section; aliases, leases, and journals
/// keep their v1 wire format and are carried over unchanged.
fn migrate_v1(value: Value) -> Result<Registry, Error> {
    if value.get("tailscale").is_some() {
        return Err(Error::InvalidJson(serde::de::Error::custom(
            "format_version 1 registries cannot contain `tailscale`",
        )));
    }
    let mut registry: Registry = serde_json::from_value(value).map_err(Error::InvalidJson)?;
    registry.format_version = FORMAT_VERSION;
    Ok(registry)
}

fn default_true() -> bool {
    true
}

pub(crate) fn state_path() -> Result<PathBuf, Error> {
    state_path_with(|key| env::var_os(key))
}

#[derive(Debug, Clone)]
pub(crate) struct Store {
    path: PathBuf,
    budget: Option<crate::operation::Budget>,
}

impl Store {
    /// Diagnostic snapshot: never create directories/locks or wait for a writer.
    /// Keep both handles alive until the registry bytes have been copied.
    pub(crate) fn inspect(&self) -> Result<(Option<Registry>, Option<Vec<u8>>), Error> {
        let mut guards = Vec::new();
        for extension in ["operations.lock", "lock"] {
            let path = self.path.with_extension(extension);
            match File::open(&path) {
                Ok(file) => {
                    file.try_lock_shared()
                        .map_err(|error| io_error(&path, error.into()))?;
                    guards.push(file);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(io_error(&path, error)),
            }
        }
        match fs::read(&self.path) {
            Ok(bytes) => {
                let raw: Value = serde_json::from_slice(&bytes).map_err(Error::InvalidJson)?;
                if raw
                    .get("aliases")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flat_map(|aliases| aliases.values())
                    .chain(
                        raw.get("compose_projects")
                            .and_then(Value::as_object)
                            .into_iter()
                            .flat_map(|projects| projects.values())
                            .filter_map(|project| project.get("routes").and_then(Value::as_object))
                            .flat_map(|routes| routes.values())
                            .filter_map(|endpoint| endpoint.get("alias")),
                    )
                    .any(|alias| alias.get("id").is_none())
                {
                    return Err(Error::InvalidJson(serde::de::Error::custom(
                        "alias has no stable owner ID; diagnostic cannot infer ownership",
                    )));
                }
                Ok((Some(decode(&bytes)?), Some(bytes)))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((None, None)),
            Err(error) => Err(io_error(&self.path, error)),
        }
    }

    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path, budget: None }
    }

    pub(crate) fn with_budget(mut self, budget: crate::operation::Budget) -> Self {
        self.budget = Some(budget);
        self
    }

    fn acquire(&self, file: &File, path: &Path) -> Result<(), Error> {
        if let Some(budget) = &self.budget {
            budget.lock(file).map_err(|source| io_error(path, source))
        } else {
            file.lock().map_err(|source| io_error(path, source))
        }
    }

    /// Strict atomic snapshot: never creates directories or lock files.
    pub(crate) fn snapshot(&self) -> Result<Registry, Error> {
        let path = self.path.with_extension("lock");
        let guard = match File::open(&path) {
            Ok(file) => {
                if let Some(budget) = &self.budget {
                    budget
                        .lock_shared(&file)
                        .map_err(|source| io_error(&path, source))?;
                } else {
                    file.lock_shared()
                        .map_err(|source| io_error(&path, source))?;
                }
                Some(file)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(source) => return Err(io_error(&path, source)),
        };
        let result = match fs::read(&self.path) {
            Ok(bytes) => decode(&bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Registry::empty()),
            Err(source) => Err(io_error(&self.path, source)),
        };
        drop(guard);
        result
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the registry for shell completion without creating or changing
    /// any state files. A concurrent mutation makes the completion stale at
    /// worst, so a busy lock is treated as an empty result instead of
    /// blocking the interactive shell.
    pub(crate) fn load_for_completion(&self) -> Option<Registry> {
        let lock_path = self.path.with_extension("lock");
        match File::open(&lock_path) {
            Ok(lock) => {
                lock.try_lock_shared().ok()?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }

        let contents = fs::read(&self.path).ok()?;
        decode(&contents).ok()
    }

    pub(crate) fn lock_operations(&self) -> Result<OperationGuard, Error> {
        let parent = self.path.parent().ok_or_else(|| {
            io_error(
                &self.path,
                io::Error::new(io::ErrorKind::InvalidInput, "state path has no parent"),
            )
        })?;
        fs::create_dir_all(parent).map_err(|source| io_error(parent, source))?;
        let path = self.path.with_extension("operations.lock");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|source| io_error(&path, source))?;
        self.acquire(&file, &path)?;
        Ok(OperationGuard { _file: file })
    }

    pub(crate) fn load(&self) -> Result<Registry, Error> {
        let parent = self.path.parent().ok_or_else(|| {
            io_error(
                &self.path,
                io::Error::new(io::ErrorKind::InvalidInput, "state path has no parent"),
            )
        })?;
        fs::create_dir_all(parent).map_err(|source| io_error(parent, source))?;
        let lock_path = self.path.with_extension("lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|source| io_error(&lock_path, source))?;
        self.acquire(&lock, &lock_path)?;
        match fs::read(&self.path) {
            Ok(contents) => decode(&contents),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Registry::empty()),
            Err(source) => Err(io_error(&self.path, source)),
        }
    }

    pub(crate) fn mutate<T>(
        &self,
        operation: impl FnOnce(&mut Registry) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let parent = self.path.parent().ok_or_else(|| {
            io_error(
                &self.path,
                io::Error::new(io::ErrorKind::InvalidInput, "state path has no parent"),
            )
        })?;
        fs::create_dir_all(parent).map_err(|source| io_error(parent, source))?;
        let lock_path = self.path.with_extension("lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|source| io_error(&lock_path, source))?;
        self.acquire(&lock, &lock_path)?;

        let temporary_path = self.path.with_extension("json.tmp");
        match fs::remove_file(&temporary_path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(io_error(&temporary_path, source)),
        }
        let mut registry = match fs::read(&self.path) {
            Ok(contents) => {
                let registry = decode(&contents)?;
                let old: Value = serde_json::from_slice(&contents).map_err(Error::InvalidJson)?;
                if old["format_version"]
                    .as_u64()
                    .is_some_and(|v| v < u64::from(FORMAT_VERSION))
                {
                    // Keep the Compose-era backup intact. This snapshot belongs to
                    // the provider-aware v6 migration and must contain the exact input.
                    let backup = self.path.with_extension("pre-v6.json");
                    match OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&backup)
                    {
                        Ok(mut file) => {
                            file.write_all(&contents)
                                .map_err(|e| io_error(&backup, e))?;
                            file.sync_all().map_err(|e| io_error(&backup, e))?;
                        }
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                            let previous = fs::read(&backup).map_err(|e| io_error(&backup, e))?;
                            if previous != contents {
                                return Err(io_error(
                                    &backup,
                                    io::Error::other(
                                        "migration backup differs from registry; preserve both files and resolve explicitly",
                                    ),
                                ));
                            }
                        }
                        Err(e) => return Err(io_error(&backup, e)),
                    }
                }
                crate::platform::sync_directory(parent).map_err(|e| io_error(parent, e))?;
                registry
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Registry::empty(),
            Err(source) => return Err(io_error(&self.path, source)),
        };
        let result = operation(&mut registry)?;
        let bytes = serde_json::to_vec_pretty(&registry).map_err(Error::InvalidJson)?;
        let mut temporary = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary_path)
            .map_err(|source| io_error(&temporary_path, source))?;
        temporary
            .write_all(&bytes)
            .and_then(|()| temporary.flush())
            .and_then(|()| temporary.sync_all())
            .map_err(|source| io_error(&temporary_path, source))?;
        crate::platform::replace_file(&temporary_path, &self.path)
            .map_err(|source| io_error(&self.path, source))?;
        crate::platform::sync_directory(parent).map_err(|source| io_error(parent, source))?;
        Ok(result)
    }
}

pub(crate) struct OperationGuard {
    _file: File,
}

fn io_error(path: impl Into<PathBuf>, source: io::Error) -> Error {
    Error::Io {
        path: path.into(),
        source,
    }
}

#[cfg(unix)]
fn state_path_with(get: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, Error> {
    if let Some(directory) = get("XDG_STATE_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(directory).join("nook/state.json"));
    }
    get("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|home| home.join(".local/state/nook/state.json"))
        .ok_or(Error::MissingHome)
}

#[cfg(windows)]
fn state_path_with(get: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, Error> {
    if let Some(directory) = get("XDG_STATE_HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(directory).join("nook/state.json"));
    }
    get("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|directory| directory.join("Nook/state.json"))
        .ok_or(Error::MissingHome)
}

#[cfg(test)]
mod tests {
    use super::{
        Alias, Error, LeaseState, PendingOperation, PendingOperationKind, Registry, Scheme,
        ServeRegistration, Store, decode, state_path_with,
    };
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;
    use uuid::Uuid;

    #[test]
    #[cfg(unix)]
    fn state_path_prefers_xdg_and_falls_back_to_home() {
        let xdg =
            state_path_with(|key| (key == "XDG_STATE_HOME").then(|| OsString::from("/state")))
                .unwrap();
        assert_eq!(xdg, Path::new("/state/nook/state.json"));
        let home =
            state_path_with(|key| (key == "HOME").then(|| OsString::from("/home/user"))).unwrap();
        assert_eq!(home, Path::new("/home/user/.local/state/nook/state.json"));
    }

    #[test]
    #[cfg(windows)]
    fn state_path_uses_local_app_data_on_windows() {
        let path = state_path_with(|key| {
            (key == "LOCALAPPDATA").then(|| OsString::from(r"C:\Users\dev\AppData\Local"))
        })
        .unwrap();
        assert_eq!(
            path,
            Path::new(r"C:\Users\dev\AppData\Local\Nook\state.json")
        );
    }

    #[test]
    fn registry_round_trip_preserves_recovery_operations_without_argv() {
        let mut registry = Registry::empty();
        let owner = Uuid::new_v4();
        registry.pending_operations.push(PendingOperation {
            id: Uuid::new_v4(),
            kind: PendingOperationKind::RemoveRoute {
                hostname: "api.localhost".into(),
                owner_id: owner,
                tls: true,
            },
        });
        let json = serde_json::to_vec(&registry).unwrap();
        assert!(!String::from_utf8_lossy(&json).contains("argv"));
        assert_eq!(decode(&json).unwrap(), registry);
    }

    #[test]
    fn old_v2_registries_default_to_no_workspace_groups_and_keep_the_idle_shape() {
        let registry =
            decode(br#"{"format_version":2,"last_synchronized_at_unix_ms":null}"#).unwrap();
        assert!(registry.workspace_groups.is_empty());
        let json = serde_json::to_value(&registry).unwrap();
        assert!(json.get("workspace_groups").is_none());
    }

    #[test]
    fn lease_states_have_stable_wire_names() {
        assert_eq!(
            serde_json::to_string(&LeaseState::Starting).unwrap(),
            "\"starting\""
        );
        assert_eq!(
            serde_json::to_string(&LeaseState::Ready).unwrap(),
            "\"ready\""
        );
    }

    #[test]
    fn v3_cloudflare_registration_keeps_its_owner_on_upgrade() {
        let id = Uuid::new_v4();
        let owner = Uuid::new_v4();
        let mut value = serde_json::to_value(Registry::empty()).unwrap();
        value["format_version"] = serde_json::json!(3);
        value["tunnels"] = serde_json::json!({id.to_string(): {
            "id": id, "owner_id": owner, "hostname": "web.localhost", "target": "http://127.0.0.1:3000",
            "supervisor": {"pid": 1, "process_start_time_ticks": 2}, "child": null,
            "url": "https://fixture.trycloudflare.com", "metrics_port": 12345, "phase": "connected", "committed": true
        }});
        let registry = decode(&serde_json::to_vec(&value).unwrap()).unwrap();
        assert_eq!(registry.format_version, 6);
        assert_eq!(registry.tunnels[&id].provider, "cloudflare");
        assert_eq!(registry.tunnels[&id].owner_id, owner);
        assert!(!registry.tunnels[&id].alias);
    }

    #[test]
    fn unknown_versions_corruption_and_unknown_fields_are_safe_errors() {
        assert!(matches!(
            decode(br#"{"format_version":7}"#),
            Err(Error::UnsupportedVersion(7))
        ));
        assert!(matches!(decode(b"not json"), Err(Error::InvalidJson(_))));
        assert!(matches!(decode(br#"{"format_version":1,"aliases":{},"leases":{},"selected_servers":{},"last_synchronized_at_unix_ms":null,"pending_operations":[],"surprise":true}"#), Err(Error::InvalidJson(_))));
        assert!(matches!(decode(br#"{"format_version":2,"tailscale":{"registrations":{},"surprise":1},"last_synchronized_at_unix_ms":null}"#), Err(Error::InvalidJson(_))));
        assert!(matches!(
            decode(br#"{"format_version":1,"tailscale":{},"last_synchronized_at_unix_ms":null}"#),
            Err(Error::InvalidJson(_))
        ));
    }

    #[test]
    fn v1_registry_is_rewritten_as_v6_without_losing_runs_aliases_or_journals() {
        let directory = temporary_directory("migration");
        let path = directory.join("state.json");
        let alias_id = Uuid::new_v4();
        let lease_id = Uuid::new_v4();
        let operation_id = Uuid::new_v4();
        fs::write(
            &path,
            format!(
                r#"{{"format_version":1,
                "aliases":{{"api.localhost":{{"id":"{alias_id}","hostname":"api.localhost","target":"http://127.0.0.1:3000/","scheme":"http","tls":true,"preserve_host":true}}}},
                "leases":{{"{lease_id}":{{"id":"{lease_id}","hostname":"web.localhost","target":"http://127.0.0.1:5173","scheme":"http","tls":false,"pid":42,"pgid":42,"process_start_time_ticks":7,"state":"ready"}}}},
                "selected_servers":{{"https":"srv0","http":null}},
                "last_synchronized_at_unix_ms":9,
                "pending_operations":[{{"id":"{operation_id}","kind":{{"kind":"remove_route","hostname":"old.localhost","owner_id":"{alias_id}","tls":true}}}}]}}"#
            ),
        )
        .unwrap();
        let store = Store::new(path.clone());
        store.mutate(|_| Ok(())).unwrap();

        let written: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["format_version"], 6);
        let registry = decode(&fs::read(&path).unwrap()).unwrap();
        assert!(registry.aliases["api.localhost"].preserve_host);
        assert_eq!(registry.aliases["api.localhost"].id, alias_id);
        assert_eq!(registry.leases[&lease_id].pid, 42);
        assert_eq!(registry.leases[&lease_id].group_id, None);
        assert_eq!(registry.leases[&lease_id].workspace_supervisor, None);
        assert!(
            written["leases"][lease_id.to_string()]
                .get("workspace_supervisor")
                .is_none()
        );
        assert!(!registry.leases[&lease_id].tls);
        assert_eq!(registry.selected_servers.https.as_deref(), Some("srv0"));
        assert_eq!(registry.last_synchronized_at_unix_ms, Some(9));
        assert_eq!(registry.pending_operations[0].id, operation_id);
        assert!(registry.tailscale.registrations.is_empty());
        fs::remove_dir_all(directory).unwrap();
    }

    mod compose_fixture {
        include!("../tests/support/compose_registry.rs");
    }

    #[test]
    fn historical_shapes_migrate_losslessly_and_observations_never_write() {
        use serde_json::json;
        for (version, compose, tunnel) in [
            (3, true, false),
            (3, false, true),
            (3, true, true),
            (4, false, true),
            (5, true, true),
        ] {
            let directory = temporary_directory("v3-shapes");
            let path = directory.join("state.json");
            let id = Uuid::new_v4();
            let mut value = compose_fixture::registry(&directory, id, true);
            value["format_version"] = json!(version);
            if !compose {
                value.as_object_mut().unwrap().remove("compose_projects");
            }
            if tunnel {
                value["preparing"] = json!({id.to_string(): {
                    "hostname":"tunnel-app.localhost", "lan":true, "tls":true,
                    "supervisor":{"pid":42,"process_start_time_ticks":7},"cancelled":false
                }});
                value["tunnels"] = json!({id.to_string(): {
                    "id":id,"owner_id":id,"hostname":"tunnel-app.localhost",
                    "target":"http://127.0.0.1:9000/",
                    "supervisor":{"pid":42,"process_start_time_ticks":7},
                    "child":null,"url":"https://fixture.trycloudflare.com",
                    "metrics_port":1234,"phase":"connected","committed":false
                }});
                value["pending_operations"] = json!([{"id":Uuid::new_v4(),"kind":{
                    "kind":"install_route","owner_id":id,"hostname":"tunnel-app.localhost",
                    "target":"http://127.0.0.1:9000/","scheme":"http","tls":true
                }}]);
            }
            if version == 4 {
                value["tunnels"][id.to_string()]["provider"] = json!("ngrok");
                value["tunnels"][id.to_string()]["alias"] = json!(true);
                value["tunnels"][id.to_string()]["url"] = json!("https://fixture.ngrok.app");
                let cf = Uuid::new_v4();
                let mut entry = value["tunnels"][id.to_string()].clone();
                entry["id"] = json!(cf);
                entry["provider"] = json!("cloudflare");
                entry["alias"] = json!(false);
                entry["url"] = json!("https://fixture.trycloudflare.com");
                value["tunnels"][cf.to_string()] = entry;
            }
            let original = serde_json::to_vec_pretty(&value).unwrap();
            fs::write(&path, &original).unwrap();
            let old_backup = path.with_extension("pre-compose.json");
            fs::write(&old_backup, b"previous v2 snapshot").unwrap();
            let v5_backup = path.with_extension("pre-v5.json");
            fs::write(&v5_backup, b"previous v3 snapshot").unwrap();
            let store = Store::new(path.clone());
            let expected = decode(&original).unwrap();
            assert_eq!(store.snapshot().unwrap(), expected);
            let (observed, bytes) = store.inspect().unwrap();
            assert_eq!(observed.unwrap(), expected);
            assert_eq!(bytes.unwrap(), original);
            assert_eq!(store.load_for_completion().unwrap(), expected);
            assert!(!path.with_extension("lock").exists());
            assert!(!path.with_extension("pre-v6.json").exists());
            assert_eq!(fs::read(&path).unwrap(), original);
            store.mutate(|_| Ok(())).unwrap();
            assert_eq!(store.snapshot().unwrap(), expected);
            assert_eq!(expected.format_version, 6);
            assert_eq!(expected.compose_projects.len(), usize::from(compose));
            assert_eq!(
                expected.tunnels.len(),
                if version == 4 { 2 } else { usize::from(tunnel) }
            );
            if tunnel {
                assert_eq!(expected.tunnels[&id].owner_id, id);
                assert_eq!(
                    expected.tunnels[&id].provider,
                    if version == 4 { "ngrok" } else { "cloudflare" }
                );
                assert_eq!(expected.tunnels[&id].alias, version == 4);
                assert_eq!(expected.preparing.len(), 1);
                assert_eq!(expected.pending_operations.len(), 1);
            }
            assert_eq!(fs::read(&v5_backup).unwrap(), b"previous v3 snapshot");
            assert_eq!(
                fs::read(path.with_extension("pre-v6.json")).unwrap(),
                original
            );
            assert_eq!(fs::read(&old_backup).unwrap(), b"previous v2 snapshot");
            store
                .mutate(|r| {
                    r.last_synchronized_at_unix_ms = Some(99);
                    Ok(())
                })
                .unwrap();
            assert_eq!(
                fs::read(path.with_extension("pre-v6.json")).unwrap(),
                original
            );
            fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn migration_refuses_unknown_schemas_or_conflicting_backups_without_data_loss() {
        for original in [
            br#"{"format_version":4,"tunnels":{"provider":"ngrok"}}"#.as_slice(),
            br#"{"format_version":7}"#,
            br#"{"format_version":3,"future_provider":{},"last_synchronized_at_unix_ms":null}"#,
            b"corrupt",
        ] {
            let directory = temporary_directory("refuse-migration");
            let path = directory.join("state.json");
            fs::write(&path, original).unwrap();
            assert!(
                Store::new(path.clone())
                    .mutate::<()>(|_| panic!("must not mutate"))
                    .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), original);
            assert!(!path.with_extension("pre-v6.json").exists());
            fs::remove_dir_all(directory).unwrap();
        }
        for version in [1, 2, 3, 4, 5] {
            let directory = temporary_directory("backup");
            let path = directory.join("state.json");
            let original =
                format!(r#"{{"format_version":{version},"last_synchronized_at_unix_ms":null}}"#);
            fs::write(&path, &original).unwrap();
            let backup = path.with_extension("pre-v6.json");
            fs::write(&backup, b"different original").unwrap();
            let store = Store::new(path.clone());
            assert!(store.mutate::<()>(|_| panic!("must not mutate")).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
            assert_eq!(fs::read(&backup).unwrap(), b"different original");
            fs::write(&backup, &original).unwrap();
            store.mutate(|_| Ok(())).unwrap();
            assert_eq!(store.snapshot().unwrap().format_version, 6);
            assert_eq!(fs::read_to_string(&backup).unwrap(), original);
            fs::remove_dir_all(directory).unwrap();
        }
    }

    #[test]
    fn v2_leases_default_to_no_supervisor_and_round_trip_workspace_ownership() {
        let id = Uuid::new_v4();
        let json = format!(
            r#"{{"format_version":2,"last_synchronized_at_unix_ms":null,
            "leases":{{"{id}":{{"id":"{id}","hostname":"app.localhost",
            "target":"http://127.0.0.1:3000","scheme":"http","pid":42,"pgid":42,
            "process_start_time_ticks":7,"state":"ready"}}}}}}"#
        );
        let mut registry = decode(json.as_bytes()).unwrap();
        assert_eq!(registry.leases[&id].workspace_supervisor, None);
        registry.leases.get_mut(&id).unwrap().workspace_supervisor =
            Some(super::WorkspaceSupervisor {
                pid: 12,
                process_start_time_ticks: 34,
            });
        assert_eq!(
            decode(&serde_json::to_vec(&registry).unwrap()).unwrap(),
            registry
        );
    }

    #[test]
    fn tailscale_registrations_round_trip_with_numeric_port_keys() {
        let mut registry = Registry::empty();
        let owner = Uuid::new_v4();
        registry.tailscale.dns_name = Some("host.example.ts.net".into());
        registry.tailscale.registrations.insert(
            8443,
            ServeRegistration {
                funnel: false,
                owner_id: owner,
                hostname: "api.localhost".into(),
                target: "http://127.0.0.1:3000".into(),
            },
        );
        registry
            .tailscale
            .preferred_ports
            .insert("api.localhost".into(), 8443);
        let json = serde_json::to_vec(&registry).unwrap();
        let decoded = decode(&json).unwrap();
        assert_eq!(decoded.tailscale.registrations[&8443].owner_id, owner);
        let mut old = serde_json::to_value(&registry).unwrap();
        old["tailscale"]["registrations"]["8443"]
            .as_object_mut()
            .unwrap()
            .remove("funnel");
        assert!(
            !decode(&serde_json::to_vec(&old).unwrap())
                .unwrap()
                .tailscale
                .registrations[&8443]
                .funnel
        );
        registry
            .tailscale
            .registrations
            .get_mut(&8443)
            .unwrap()
            .funnel = true;
        assert!(
            decode(&serde_json::to_vec(&registry).unwrap())
                .unwrap()
                .tailscale
                .registrations[&8443]
                .funnel
        );
        assert_eq!(decoded.tailscale.preferred_ports["api.localhost"], 8443);
    }

    #[test]
    fn legacy_v1_alias_without_owner_id_is_migrated_on_decode() {
        let registry = decode(br#"{"format_version":1,"aliases":{"api.localhost":{"hostname":"api.localhost","target":"http://127.0.0.1:3000","scheme":"http","tls":true,"preserve_host":false}},"leases":{},"selected_servers":{},"last_synchronized_at_unix_ms":null,"pending_operations":[]}"#).unwrap();
        assert_ne!(registry.aliases["api.localhost"].id, Uuid::nil());
    }

    #[test]
    fn atomic_mutations_recover_stale_temporary_file() {
        let directory = temporary_directory("recovery");
        let path = directory.join("state.json");
        fs::write(path.with_extension("json.tmp"), b"partial").unwrap();
        let store = Store::new(path.clone());
        store
            .mutate(|registry| {
                registry.last_synchronized_at_unix_ms = Some(42);
                Ok(())
            })
            .unwrap();
        assert!(!path.with_extension("json.tmp").exists());
        assert_eq!(
            decode(&fs::read(&path).unwrap())
                .unwrap()
                .last_synchronized_at_unix_ms,
            Some(42)
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn completion_load_is_read_only_and_tolerates_invalid_state() {
        let directory = temporary_directory("completion");
        let path = directory.join("nested/state.json");
        let store = Store::new(path.clone());

        assert!(store.load_for_completion().is_none());
        assert!(!path.parent().unwrap().exists());

        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"not json").unwrap();
        assert!(store.load_for_completion().is_none());
        assert!(!path.with_extension("lock").exists());

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn concurrent_mutations_do_not_lose_updates() {
        let directory = temporary_directory("concurrent");
        let path = directory.join("state.json");
        let handles: Vec<_> = (0..8)
            .map(|index| {
                let store = Store::new(path.clone());
                std::thread::spawn(move || {
                    store.mutate(|registry| {
                        registry.aliases.insert(
                            format!("app-{index}"),
                            Alias {
                                id: Uuid::new_v4(),
                                hostname: format!("app-{index}.localhost"),
                                target: format!("http://127.0.0.1:{}", 3000 + index),
                                scheme: Scheme::Http,
                                tls: true,
                                preserve_host: false,
                                follows: None,
                            },
                        );
                        Ok(())
                    })
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap().unwrap();
        }
        assert_eq!(decode(&fs::read(&path).unwrap()).unwrap().aliases.len(), 8);
        fs::remove_dir_all(directory).unwrap();
    }

    fn temporary_directory(label: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "nook-state-{label}-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        fs::create_dir(&path).unwrap();
        path
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StartingRun {
    pub(crate) hostname: String,
    #[serde(default)]
    pub(crate) lan: bool,
    pub(crate) tls: bool,
    pub(crate) supervisor: WorkspaceSupervisor,
    pub(crate) cancelled: bool,
}
