//! Recovery of partial operations, dead leases, and missing managed routes.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use uuid::Uuid;

use crate::process::{Liveness, kill_owned_lease, workspace_supervisor_liveness};
use crate::state::{
    Alias, Lease, LeaseState, OperationGuard, PendingOperation, PendingOperationKind, Registry,
    Scheme, Store,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RouteSpec {
    pub(crate) public_host: Option<String>,
    pub(crate) lan: bool,
    pub(crate) owner_id: Uuid,
    pub(crate) hostname: String,
    pub(crate) target: String,
    pub(crate) scheme: Scheme,
    pub(crate) tls: bool,
    pub(crate) replace_existing: bool,
    pub(crate) preserve_host: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RouteError(pub(crate) String);

impl fmt::Display for RouteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RouteError {}

pub(crate) trait RouteBackend {
    fn local_ca(&self) -> Result<String, RouteError> {
        Err(RouteError("backend does not provide a local CA".into()))
    }

    fn ensure(&mut self, route: &RouteSpec) -> Result<(), RouteError>;
    fn remove_if_owned(
        &mut self,
        hostname: &str,
        owner_id: Uuid,
        tls: bool,
    ) -> Result<(), RouteError>;
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) restored: usize,
    pub(crate) removed_dead_leases: usize,
    pub(crate) completed_operations: usize,
    pub(crate) warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct AliasRequest {
    pub(crate) hostname: String,
    pub(crate) target: String,
    pub(crate) scheme: Scheme,
    pub(crate) tls: bool,
    pub(crate) preserve_host: bool,
    pub(crate) force: bool,
    pub(crate) follows: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AliasError {
    State(String),
    Route(RouteError),
    Conflict(String),
    Preparing(String),
}

impl fmt::Display for AliasError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::State(error) => formatter.write_str(error),
            Self::Route(error) => error.fmt(formatter),
            Self::Conflict(hostname) => write!(
                formatter,
                "hostname `{hostname}` is already managed by Nook; use --force to replace it"
            ),
            Self::Preparing(hostname) => write!(
                formatter,
                "hostname `{hostname}` is reserved by a starting run; wait for startup or stop it first"
            ),
        }
    }
}

impl std::error::Error for AliasError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Route(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AliasOutcome {
    pub(crate) alias: Alias,
    pub(crate) warnings: Vec<String>,
}

pub(crate) fn set_alias(
    store: &Store,
    routes: &mut impl RouteBackend,
    request: AliasRequest,
) -> Result<AliasOutcome, AliasError> {
    set_alias_with(store, routes, request, |_, _| Ok::<_, AliasError>(()))
        .map(|(outcome, ())| outcome)
}

/// Creates or replaces an alias and runs `publish` under the same operations
/// lock, after the new route exists and before the replaced owners are
/// dropped from the registry.
///
/// When `publish` fails, the previous routes are restored and the registry
/// keeps the replaced aliases or leases, so the command changes nothing.
pub(crate) fn set_alias_with<T, E: From<AliasError>>(
    store: &Store,
    routes: &mut impl RouteBackend,
    request: AliasRequest,
    publish: impl FnOnce(&OperationGuard, &Alias) -> Result<T, E>,
) -> Result<(AliasOutcome, T), E> {
    let operations = store
        .lock_operations()
        .map_err(|error| AliasError::State(error.to_string()))?;
    if crate::compose::claims(
        &store.load().map_err(|e| AliasError::State(e.to_string()))?,
        &request.hostname,
    ) {
        return Err(
            AliasError::State("hostname belongs to Compose; use nook compose".into()).into(),
        );
    }
    if store
        .load()
        .map_err(|error| AliasError::State(error.to_string()))?
        .preparing
        .values()
        .any(|entry| entry.hostname == request.hostname)
    {
        return Err(AliasError::Preparing(request.hostname).into());
    }
    let replaced = store
        .mutate(|registry| {
            let aliases = registry
                .aliases
                .values()
                .filter(|alias| alias.hostname == request.hostname)
                .map(route_for_alias);
            let leases = registry
                .leases
                .values()
                .filter(|lease| lease.hostname == request.hostname)
                .map(route_for_lease);
            Ok(aliases.chain(leases).collect::<Vec<_>>())
        })
        .map_err(|error| AliasError::State(error.to_string()))?;
    if !replaced.is_empty() && !request.force {
        return Err(AliasError::Conflict(request.hostname).into());
    }
    let conflicts: Vec<_> = replaced
        .iter()
        .map(|route| (route.owner_id, route.tls))
        .collect();

    let alias = Alias {
        id: Uuid::new_v4(),
        hostname: request.hostname,
        target: request.target,
        scheme: request.scheme,
        tls: request.tls,
        preserve_host: request.preserve_host,
        follows: request.follows,
    };
    let operation_id = Uuid::new_v4();
    store
        .mutate(|registry| {
            registry.pending_operations.push(PendingOperation {
                id: operation_id,
                kind: PendingOperationKind::InstallRoute {
                    hostname: alias.hostname.clone(),
                    target: alias.target.clone(),
                    scheme: alias.scheme,
                    owner_id: alias.id,
                    tls: alias.tls,
                },
            });
            Ok(())
        })
        .map_err(|error| AliasError::State(error.to_string()))?;
    routes
        .ensure(&RouteSpec {
            public_host: None,
            lan: false,
            owner_id: alias.id,
            hostname: alias.hostname.clone(),
            target: alias.target.clone(),
            scheme: alias.scheme,
            tls: alias.tls,
            replace_existing: request.force,
            preserve_host: request.preserve_host,
        })
        .map_err(AliasError::Route)?;
    let published = match publish(&operations, &alias) {
        Ok(published) => published,
        Err(error) => {
            let removed = routes.remove_if_owned(&alias.hostname, alias.id, alias.tls);
            for route in &replaced {
                // A route that cannot be restored now is restored by the next
                // reconciliation, because the registry still records its owner.
                let _ = routes.ensure(&RouteSpec {
                    public_host: None,
                    replace_existing: true,
                    ..route.clone()
                });
            }
            store
                .mutate(|registry| {
                    registry
                        .pending_operations
                        .retain(|operation| operation.id != operation_id);
                    if removed.is_err() {
                        queue_remove(registry, &alias.hostname, alias.id, alias.tls);
                    }
                    Ok(())
                })
                .map_err(|error| AliasError::State(error.to_string()))?;
            return Err(error);
        }
    };
    let cleanup: Vec<_> = conflicts
        .iter()
        .map(|(owner, tls)| {
            (
                *owner,
                *tls,
                routes.remove_if_owned(&alias.hostname, *owner, *tls),
            )
        })
        .collect();
    let mut warnings = Vec::new();
    if !conflicts.is_empty() {
        warnings.push(format!(
            "replaced existing Nook route for {}",
            alias.hostname
        ));
    }
    store
        .mutate(|registry| {
            let old_owners: BTreeSet<_> = conflicts.iter().map(|(owner, _)| *owner).collect();
            registry
                .aliases
                .retain(|_, old| !old_owners.contains(&old.id));
            registry
                .leases
                .retain(|owner, _| !old_owners.contains(owner));
            registry.pending_operations.retain(|operation| {
                operation.id == operation_id
                    || pending_owner(&operation.kind)
                        .is_none_or(|owner| !old_owners.contains(&owner))
            });
            registry
                .aliases
                .insert(alias.hostname.clone(), alias.clone());
            registry
                .pending_operations
                .retain(|operation| operation.id != operation_id);
            for (owner_id, tls, result) in &cleanup {
                if let Err(error) = result {
                    warnings.push(format!(
                        "cleanup of previous route is pending: {error}; run `nook prune` to retry"
                    ));
                    queue_remove(registry, &alias.hostname, *owner_id, *tls);
                }
            }
            Ok(())
        })
        .map_err(|error| AliasError::State(error.to_string()))?;
    Ok((AliasOutcome { alias, warnings }, published))
}

pub(crate) fn remove_alias(
    store: &Store,
    routes: &mut impl RouteBackend,
    hostname: &str,
) -> Result<Vec<String>, AliasError> {
    let _operations = store
        .lock_operations()
        .map_err(|error| AliasError::State(error.to_string()))?;
    if crate::compose::claims(
        &store.load().map_err(|e| AliasError::State(e.to_string()))?,
        hostname,
    ) {
        return Err(AliasError::State(
            "hostname belongs to Compose; use nook compose".into(),
        ));
    }
    let removal = store
        .mutate(|registry| {
            let Some(alias) = registry.aliases.remove(hostname) else {
                return Ok(None);
            };
            let operation_id = Uuid::new_v4();
            registry.pending_operations.push(PendingOperation {
                id: operation_id,
                kind: PendingOperationKind::RemoveRoute {
                    hostname: alias.hostname.clone(),
                    owner_id: alias.id,
                    tls: alias.tls,
                },
            });
            Ok(Some((alias, operation_id)))
        })
        .map_err(|error| AliasError::State(error.to_string()))?;
    let Some((alias, operation_id)) = removal else {
        return Ok(Vec::new());
    };
    match routes.remove_if_owned(&alias.hostname, alias.id, alias.tls) {
        Ok(()) => {
            store
                .mutate(|registry| {
                    registry
                        .pending_operations
                        .retain(|operation| operation.id != operation_id);
                    Ok(())
                })
                .map_err(|error| AliasError::State(error.to_string()))?;
            Ok(Vec::new())
        }
        Err(error) => Ok(vec![format!(
            "alias cleanup is pending: {error}; run `nook prune` to retry"
        )]),
    }
}

pub(crate) fn list_aliases(store: &Store) -> Result<Vec<Alias>, AliasError> {
    store
        .load()
        .map(|registry| registry.aliases.into_values().collect())
        .map_err(|error| AliasError::State(error.to_string()))
}

fn pending_owner(kind: &PendingOperationKind) -> Option<Uuid> {
    match kind {
        PendingOperationKind::InstallRoute { owner_id, .. }
        | PendingOperationKind::RestoreRoute { owner_id, .. }
        | PendingOperationKind::RemoveRoute { owner_id, .. }
        | PendingOperationKind::StartProcess { owner_id, .. } => Some(*owner_id),
        PendingOperationKind::FinalizeLease { lease_id } => Some(*lease_id),
    }
}

pub(crate) fn reconcile(
    registry: &mut Registry,
    routes: &mut impl RouteBackend,
    liveness: impl FnMut(&Lease) -> Liveness,
) -> Report {
    reconcile_with_supervisors(registry, routes, liveness, workspace_supervisor_liveness)
}

fn reconcile_with_supervisors(
    registry: &mut Registry,
    routes: &mut impl RouteBackend,
    mut liveness: impl FnMut(&Lease) -> Liveness,
    mut supervisor_liveness: impl FnMut(&crate::state::WorkspaceSupervisor) -> Liveness,
) -> Report {
    let mut report = Report::default();
    report
        .warnings
        .extend(crate::compose::reconcile(registry, routes));
    // Resolve workspace ownership before replaying any route restorations.
    let mut live: BTreeMap<_, _> = registry
        .leases
        .values_mut()
        .map(|lease| {
            let member = liveness(lease);
            let live = match lease.workspace_supervisor.as_ref() {
                None => member,
                Some(supervisor) => match supervisor_liveness(supervisor) {
                    Liveness::Alive => {
                        if member == Liveness::Dead {
                            // The runner may restart this app using the same route/port.
                            lease.state = LeaseState::Starting;
                            Liveness::Alive
                        } else {
                            member
                        }
                    }
                    Liveness::Dead => match kill_owned_lease(lease) {
                        Ok(()) => Liveness::Dead,
                        Err(error) => {
                            report.warnings.push(format!(
                                "workspace cleanup for {} is pending: {error}",
                                lease.hostname
                            ));
                            Liveness::Indeterminate
                        }
                    },
                    Liveness::Indeterminate => {
                        report.warnings.push(format!(
                            "workspace supervisor identity for {} is temporarily indeterminate",
                            lease.hostname
                        ));
                        Liveness::Indeterminate
                    }
                },
            };
            (lease.id, live)
        })
        .collect();
    let mut dead_groups: BTreeMap<_, _> = registry
        .leases
        .values()
        .filter_map(|lease| {
            (live[&lease.id] == Liveness::Dead).then_some((
                lease.group_id?,
                lease.workspace_supervisor.as_ref()?.clone(),
            ))
        })
        .collect();
    for (id, group) in &registry.workspace_groups {
        match supervisor_liveness(&group.supervisor) {
            Liveness::Dead => {
                dead_groups.insert(*id, group.supervisor.clone());
            }
            Liveness::Indeterminate => report.warnings.push(format!(
                "workspace group {id} supervisor identity is temporarily indeterminate"
            )),
            Liveness::Alive => {}
        }
    }
    for (group_id, _) in dead_groups {
        if registry
            .leases
            .values()
            .any(|lease| lease.group_id == Some(group_id) && live[&lease.id] != Liveness::Dead)
        {
            continue;
        }
        let cleanup = (|| -> crate::Result<()> {
            if let Some(group) = registry.workspace_groups.get(&group_id) {
                crate::process::cleanup_workspace_processes(group_id, group)?;
                crate::workspace_session::cleanup_stale(group_id, group)
            } else {
                Err(std::io::Error::other(
                    "original workspace session path is unknown; cleanup remains pending",
                )
                .into())
            }
        })();
        if let Err(error) = cleanup {
            report
                .warnings
                .push(format!("workspace session cleanup is pending: {error}"));
            // Keep a durable reference so a later prune can retry this context.
            for lease in registry
                .leases
                .values()
                .filter(|lease| lease.group_id == Some(group_id))
            {
                live.insert(lease.id, Liveness::Indeterminate);
            }
        } else {
            registry.workspace_groups.remove(&group_id);
        }
    }
    let mut liveness = |lease: &Lease| live[&lease.id];
    retry_pending(registry, routes, &mut liveness, &mut report);

    let leases: Vec<_> = registry.leases.values().cloned().collect();
    for lease in leases {
        match liveness(&lease) {
            Liveness::Alive => {
                restore(route_for_lease(&lease), registry, routes, &mut report);
            }
            Liveness::Dead => {
                registry.leases.remove(&lease.id);
                match routes.remove_if_owned(&lease.hostname, lease.id, lease.tls) {
                    Ok(()) => report.removed_dead_leases += 1,
                    Err(error) => {
                        queue_remove(registry, &lease.hostname, lease.id, lease.tls);
                        report
                            .warnings
                            .push(format!("cleanup of {} is pending: {error}", lease.hostname));
                    }
                }
            }
            Liveness::Indeterminate => report.warnings.push(format!(
                "process identity for {} is temporarily indeterminate",
                lease.hostname
            )),
        }
    }

    let aliases: Vec<_> = registry.aliases.values().cloned().collect();
    for alias in aliases {
        restore(route_for_alias(&alias), registry, routes, &mut report);
    }
    registry
        .preparing
        .retain(|_, entry| workspace_supervisor_liveness(&entry.supervisor) != Liveness::Dead);
    deduplicate_pending(registry);
    report
}

pub(crate) fn reconcile_store(
    store: &Store,
    routes: &mut impl RouteBackend,
    mut liveness: impl FnMut(&Lease) -> Liveness,
) -> Result<Report, crate::state::Error> {
    store.mutate(|registry| Ok(reconcile(registry, routes, &mut liveness)))
}

fn retry_pending(
    registry: &mut Registry,
    routes: &mut impl RouteBackend,
    liveness: &mut impl FnMut(&Lease) -> Liveness,
    report: &mut Report,
) {
    let pending = std::mem::take(&mut registry.pending_operations);
    for operation in pending {
        if pending_owner(&operation.kind).is_some_and(|owner| {
            registry.preparing.get(&owner).is_some_and(|entry| {
                workspace_supervisor_liveness(&entry.supervisor) != Liveness::Dead
            })
        }) {
            registry.pending_operations.push(operation);
            continue;
        }
        let result = match &operation.kind {
            PendingOperationKind::RestoreRoute {
                hostname, owner_id, ..
            } => {
                if let Some(lease) = registry.leases.get(owner_id) {
                    match liveness(lease) {
                        Liveness::Dead => {
                            report.completed_operations += 1;
                            continue;
                        }
                        Liveness::Indeterminate => {
                            registry.pending_operations.push(operation);
                            continue;
                        }
                        Liveness::Alive => {}
                    }
                }
                current_route(registry, hostname, *owner_id)
                    .map_or(Ok(()), |route| routes.ensure(&route))
            }
            PendingOperationKind::InstallRoute {
                hostname,
                owner_id,
                tls,
                ..
            }
            | PendingOperationKind::StartProcess {
                hostname,
                owner_id,
                tls,
                ..
            } => routes.remove_if_owned(hostname, *owner_id, *tls),
            PendingOperationKind::RemoveRoute {
                hostname,
                owner_id,
                tls,
            } => routes.remove_if_owned(hostname, *owner_id, *tls),
            PendingOperationKind::FinalizeLease { lease_id } => {
                match registry.leases.get(lease_id) {
                    Some(lease) if liveness(lease) == Liveness::Indeterminate => {
                        registry.pending_operations.push(operation);
                        continue;
                    }
                    _ => Ok(()),
                }
            }
        };
        match result {
            Ok(()) => report.completed_operations += 1,
            Err(error) => {
                report.warnings.push(format!(
                    "recovery operation {} is pending: {error}",
                    operation.id
                ));
                registry.pending_operations.push(operation);
            }
        }
    }
}

fn restore(
    route: RouteSpec,
    registry: &mut Registry,
    routes: &mut impl RouteBackend,
    report: &mut Report,
) {
    match routes.ensure(&route) {
        Ok(()) => report.restored += 1,
        Err(error) => {
            queue_restore(registry, &route);
            report.warnings.push(format!(
                "restoration of {} is pending: {error}",
                route.hostname
            ));
        }
    }
}

fn current_route(registry: &Registry, hostname: &str, owner_id: Uuid) -> Option<RouteSpec> {
    registry
        .leases
        .get(&owner_id)
        .filter(|lease| lease.hostname == hostname)
        .map(route_for_lease)
        .or_else(|| {
            registry
                .aliases
                .values()
                .find(|alias| alias.id == owner_id && alias.hostname == hostname)
                .map(route_for_alias)
        })
}

pub(crate) fn route_for_lease(lease: &Lease) -> RouteSpec {
    RouteSpec {
        public_host: None,
        lan: lease.lan,
        owner_id: lease.id,
        hostname: lease.hostname.clone(),
        target: lease.target.clone(),
        scheme: lease.scheme,
        tls: lease.tls,
        replace_existing: false,
        preserve_host: false,
    }
}

pub(crate) fn preparing_routes(registry: &Registry) -> impl Iterator<Item = RouteSpec> + '_ {
    registry.pending_operations.iter().filter_map(|operation| {
        let (hostname, target, scheme, owner_id, tls) = match &operation.kind {
            PendingOperationKind::InstallRoute {
                hostname,
                target,
                scheme,
                owner_id,
                tls,
            }
            | PendingOperationKind::StartProcess {
                hostname,
                target,
                scheme,
                owner_id,
                tls,
            } => (hostname, target, scheme, owner_id, tls),
            _ => return None,
        };
        let preparation = registry.preparing.get(owner_id)?;
        Some(RouteSpec {
            owner_id: *owner_id,
            hostname: hostname.clone(),
            target: target.clone(),
            scheme: *scheme,
            tls: *tls,
            lan: preparation.lan,
            public_host: None,
            replace_existing: false,
            preserve_host: false,
        })
    })
}

pub(crate) fn route_for_alias(alias: &Alias) -> RouteSpec {
    RouteSpec {
        public_host: None,
        lan: false,
        owner_id: alias.id,
        hostname: alias.hostname.clone(),
        target: alias.target.clone(),
        scheme: alias.scheme,
        tls: alias.tls,
        replace_existing: false,
        preserve_host: alias.preserve_host,
    }
}

fn queue_restore(registry: &mut Registry, route: &RouteSpec) {
    registry.pending_operations.push(PendingOperation {
        id: Uuid::new_v4(),
        kind: PendingOperationKind::RestoreRoute {
            hostname: route.hostname.clone(),
            target: route.target.clone(),
            scheme: route.scheme,
            owner_id: route.owner_id,
            tls: route.tls,
        },
    });
}

fn queue_remove(registry: &mut Registry, hostname: &str, owner_id: Uuid, tls: bool) {
    registry.pending_operations.push(PendingOperation {
        id: Uuid::new_v4(),
        kind: PendingOperationKind::RemoveRoute {
            hostname: hostname.to_owned(),
            owner_id,
            tls,
        },
    });
}

fn deduplicate_pending(registry: &mut Registry) {
    let mut seen = BTreeSet::new();
    registry.pending_operations.retain(|operation| {
        let key = match &operation.kind {
            PendingOperationKind::InstallRoute {
                hostname,
                owner_id,
                tls,
                ..
            } => ("install", hostname.clone(), *owner_id, *tls),
            PendingOperationKind::RestoreRoute {
                hostname,
                owner_id,
                tls,
                ..
            } => ("restore", hostname.clone(), *owner_id, *tls),
            PendingOperationKind::RemoveRoute {
                hostname,
                owner_id,
                tls,
            } => ("remove", hostname.clone(), *owner_id, *tls),
            PendingOperationKind::StartProcess {
                hostname,
                owner_id,
                tls,
                ..
            } => ("start", hostname.clone(), *owner_id, *tls),
            PendingOperationKind::FinalizeLease { lease_id } => {
                ("finalize", String::new(), *lease_id, false)
            }
        };
        seen.insert(key)
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::Duration;

    use super::{
        AliasError, AliasRequest, RouteBackend, RouteError, RouteSpec, list_aliases, reconcile,
        reconcile_store, remove_alias, set_alias, set_alias_with,
    };
    use crate::process::Liveness;
    use crate::state::{
        Alias, Lease, LeaseState, PendingOperation, PendingOperationKind, Registry, Scheme, Store,
        decode,
    };
    use uuid::Uuid;

    #[derive(Default)]
    struct Routes {
        owners: BTreeMap<String, Uuid>,
        unavailable: bool,
    }

    impl RouteBackend for Routes {
        fn ensure(&mut self, route: &RouteSpec) -> Result<(), RouteError> {
            if self.unavailable {
                return Err(RouteError("Caddy unavailable".into()));
            }
            self.owners.insert(route.hostname.clone(), route.owner_id);
            Ok(())
        }

        fn remove_if_owned(
            &mut self,
            hostname: &str,
            owner_id: Uuid,
            _tls: bool,
        ) -> Result<(), RouteError> {
            if self.unavailable {
                return Err(RouteError("Caddy unavailable".into()));
            }
            if self.owners.get(hostname) == Some(&owner_id) {
                self.owners.remove(hostname);
            }
            Ok(())
        }
    }

    #[test]
    fn restores_aliases_and_live_runs_idempotently() {
        let mut registry = Registry::empty();
        let alias = alias("alias.localhost");
        let lease = lease("run.localhost");
        registry.aliases.insert(alias.hostname.clone(), alias);
        registry.leases.insert(lease.id, lease);
        let mut routes = Routes::default();
        reconcile(&mut registry, &mut routes, |_| Liveness::Alive);
        reconcile(&mut registry, &mut routes, |_| Liveness::Alive);
        assert_eq!(routes.owners.len(), 2);
        assert!(registry.pending_operations.is_empty());
    }

    #[test]
    fn recovers_journals_left_at_every_external_mutation_boundary() {
        let owner = Uuid::new_v4();
        let route_fields = || {
            (
                "boundary.localhost".to_owned(),
                "http://127.0.0.1:3000".to_owned(),
            )
        };

        for kind in [
            {
                let (hostname, target) = route_fields();
                PendingOperationKind::InstallRoute {
                    hostname,
                    target,
                    scheme: Scheme::Http,
                    owner_id: owner,
                    tls: true,
                }
            },
            {
                let (hostname, target) = route_fields();
                PendingOperationKind::StartProcess {
                    hostname,
                    target,
                    scheme: Scheme::Http,
                    owner_id: owner,
                    tls: true,
                }
            },
            PendingOperationKind::RemoveRoute {
                hostname: "boundary.localhost".into(),
                owner_id: owner,
                tls: true,
            },
        ] {
            let mut registry = Registry::empty();
            registry.pending_operations.push(PendingOperation {
                id: Uuid::new_v4(),
                kind,
            });
            let mut routes = Routes {
                owners: BTreeMap::from([("boundary.localhost".into(), owner)]),
                unavailable: false,
            };
            reconcile(&mut registry, &mut routes, |_| Liveness::Dead);
            assert!(registry.pending_operations.is_empty());
            assert!(routes.owners.is_empty());
        }

        let alias = alias("restore.localhost");
        let mut registry = Registry::empty();
        registry
            .aliases
            .insert(alias.hostname.clone(), alias.clone());
        registry.pending_operations.push(PendingOperation {
            id: Uuid::new_v4(),
            kind: PendingOperationKind::RestoreRoute {
                hostname: alias.hostname.clone(),
                target: alias.target.clone(),
                scheme: alias.scheme,
                owner_id: alias.id,
                tls: alias.tls,
            },
        });
        let mut routes = Routes::default();
        reconcile(&mut registry, &mut routes, |_| Liveness::Dead);
        assert!(registry.pending_operations.is_empty());
        assert_eq!(routes.owners[&alias.hostname], alias.id);

        let lease = lease("finalize.localhost");
        let mut registry = Registry::empty();
        registry.leases.insert(lease.id, lease.clone());
        registry.pending_operations.push(PendingOperation {
            id: Uuid::new_v4(),
            kind: PendingOperationKind::FinalizeLease { lease_id: lease.id },
        });
        let mut routes = Routes {
            owners: BTreeMap::from([(lease.hostname.clone(), lease.id)]),
            unavailable: false,
        };
        let report = reconcile(&mut registry, &mut routes, |_| Liveness::Dead);
        assert_eq!(report.completed_operations, 1);
        assert_eq!(report.removed_dead_leases, 1);
        assert!(registry.pending_operations.is_empty());
        assert!(registry.leases.is_empty());
        assert!(routes.owners.is_empty());
    }

    #[test]
    fn dead_lease_cleanup_never_removes_a_new_owner() {
        let mut registry = Registry::empty();
        let lease = lease("api.localhost");
        let old_owner = lease.id;
        registry.leases.insert(old_owner, lease);
        let new_owner = Uuid::new_v4();
        let mut routes = Routes {
            owners: BTreeMap::from([("api.localhost".into(), new_owner)]),
            unavailable: false,
        };
        reconcile(&mut registry, &mut routes, |_| Liveness::Dead);
        assert_eq!(routes.owners.get("api.localhost"), Some(&new_owner));
        assert!(!registry.leases.contains_key(&old_owner));
    }

    #[test]
    fn unavailable_cleanup_is_persisted_and_converges_on_retry() {
        let mut registry = Registry::empty();
        let lease = lease("api.localhost");
        let owner = lease.id;
        registry.leases.insert(owner, lease);
        let mut routes = Routes {
            owners: BTreeMap::from([("api.localhost".into(), owner)]),
            unavailable: true,
        };
        let report = reconcile(&mut registry, &mut routes, |_| Liveness::Dead);
        assert_eq!(report.warnings.len(), 1);
        assert_eq!(registry.pending_operations.len(), 1);

        routes.unavailable = false;
        reconcile(&mut registry, &mut routes, |_| Liveness::Dead);
        assert!(registry.pending_operations.is_empty());
        assert!(!routes.owners.contains_key("api.localhost"));
    }

    #[test]
    fn indeterminate_process_is_preserved_without_route_mutation() {
        let mut registry = Registry::empty();
        let lease = lease("api.localhost");
        let owner = lease.id;
        registry.leases.insert(owner, lease);
        let mut routes = Routes::default();
        reconcile(&mut registry, &mut routes, |_| Liveness::Indeterminate);
        assert!(registry.leases.contains_key(&owner));
        assert!(routes.owners.is_empty());
    }

    #[cfg(unix)]
    fn live_workspace_lease() -> (Lease, crate::process::ManagedChild) {
        let child = crate::process::spawn_child(&["/bin/sleep".into(), "10".into()], &[]).unwrap();
        let identity = crate::process::read_process_identity(std::process::id()).unwrap();
        let mut lease = lease("workspace.localhost");
        lease.pid = child.pid;
        lease.pgid = child.pgid;
        lease.process_start_time_ticks = child.start_time_ticks;
        lease.workspace_supervisor = Some(crate::state::WorkspaceSupervisor {
            pid: std::process::id(),
            process_start_time_ticks: identity.start_time_ticks,
        });
        (lease, child)
    }

    #[test]
    #[cfg(unix)]
    fn live_supervisor_preserves_exited_members_for_restart() {
        let (lease, mut child) = live_workspace_lease();
        crate::process::kill_owned_lease(&lease).unwrap();
        child.wait().unwrap();
        assert_eq!(crate::process::lease_liveness(&lease), Liveness::Dead);
        let mut registry = Registry::empty();
        registry.leases.insert(lease.id, lease.clone());
        let mut routes = Routes::default();
        let report = reconcile(&mut registry, &mut routes, crate::process::lease_liveness);
        assert!(report.warnings.is_empty());
        assert_eq!(registry.leases[&lease.id].state, LeaseState::Starting);
        assert_eq!(routes.owners[&lease.hostname], lease.id);
    }

    #[test]
    #[cfg(unix)]
    fn reused_supervisor_kills_live_member_and_prunes_without_touching_foreign_routes() {
        for foreign in [false, true] {
            let (mut lease, mut child) = live_workspace_lease();
            lease
                .workspace_supervisor
                .as_mut()
                .unwrap()
                .process_start_time_ticks += 1;
            // Supervisor death must not change the member's pure identity check.
            assert_eq!(crate::process::lease_liveness(&lease), Liveness::Alive);
            let mut registry = Registry::empty();
            registry.leases.insert(lease.id, lease.clone());
            registry.pending_operations.push(PendingOperation {
                id: Uuid::new_v4(),
                kind: PendingOperationKind::RestoreRoute {
                    hostname: lease.hostname.clone(),
                    target: lease.target.clone(),
                    scheme: lease.scheme,
                    owner_id: lease.id,
                    tls: lease.tls,
                },
            });
            let owner = if foreign { Uuid::new_v4() } else { lease.id };
            let mut routes = Routes {
                owners: BTreeMap::from([(lease.hostname.clone(), owner)]),
                unavailable: false,
            };
            let report = reconcile(&mut registry, &mut routes, crate::process::lease_liveness);
            assert_eq!(child.wait().unwrap(), 128 + libc::SIGKILL);
            assert_eq!(
                report.restored, 0,
                "orphan recovery must not replay restoration"
            );
            assert_eq!(report.removed_dead_leases, 1);
            assert!(registry.leases.is_empty());
            assert!(registry.pending_operations.is_empty());
            assert_eq!(
                routes.owners.get(&lease.hostname).copied(),
                foreign.then_some(owner)
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn zombie_supervisor_is_dead_even_before_it_is_reaped() {
        let (mut lease, mut child) = live_workspace_lease();
        let mut supervisor =
            crate::process::spawn_child(&["/bin/sleep".into(), "10".into()], &[]).unwrap();
        let owner = crate::state::WorkspaceSupervisor {
            pid: supervisor.pid,
            process_start_time_ticks: supervisor.start_time_ticks,
        };
        supervisor
            .signal(crate::process::ProcessSignal::Kill)
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while crate::process::workspace_supervisor_liveness(&owner) != Liveness::Dead {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        lease.workspace_supervisor = Some(owner);
        let mut registry = Registry::empty();
        registry.leases.insert(lease.id, lease);
        let report = reconcile(
            &mut registry,
            &mut Routes::default(),
            crate::process::lease_liveness,
        );
        supervisor.wait().unwrap();
        assert_eq!(child.wait().unwrap(), 128 + libc::SIGKILL);
        assert_eq!(report.removed_dead_leases, 1);
        assert!(registry.leases.is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn orphan_with_reused_member_identity_does_not_signal_the_current_process() {
        let (mut lease, mut child) = live_workspace_lease();
        lease
            .workspace_supervisor
            .as_mut()
            .unwrap()
            .process_start_time_ticks += 1;
        lease.process_start_time_ticks += 1;
        let mut registry = Registry::empty();
        registry.leases.insert(lease.id, lease);
        let report = reconcile(
            &mut registry,
            &mut Routes::default(),
            crate::process::lease_liveness,
        );
        let still_running = child.try_wait().unwrap().is_none();
        child.signal(crate::process::ProcessSignal::Kill).unwrap();
        child.wait().unwrap();
        assert!(
            still_running,
            "a reused PID must never receive a cleanup signal"
        );
        assert_eq!(report.removed_dead_leases, 1);
        assert!(registry.leases.is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn unreadable_supervisor_preserves_live_member_and_pending_restore() {
        let (lease, mut child) = live_workspace_lease();
        let mut registry = Registry::empty();
        registry.leases.insert(lease.id, lease.clone());
        registry.pending_operations.push(PendingOperation {
            id: Uuid::new_v4(),
            kind: PendingOperationKind::RestoreRoute {
                hostname: lease.hostname.clone(),
                target: lease.target.clone(),
                scheme: lease.scheme,
                owner_id: lease.id,
                tls: lease.tls,
            },
        });
        let mut routes = Routes::default();
        let report = super::reconcile_with_supervisors(
            &mut registry,
            &mut routes,
            crate::process::lease_liveness,
            |_| Liveness::Indeterminate,
        );
        let still_running = child.try_wait().unwrap().is_none();
        child.signal(crate::process::ProcessSignal::Kill).unwrap();
        child.wait().unwrap();
        assert!(still_running);
        assert!(registry.leases.contains_key(&lease.id));
        assert!(routes.owners.is_empty());
        assert_eq!(registry.pending_operations.len(), 1);
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("supervisor identity"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn session_cleanup_waits_for_verified_group_and_preserves_failed_cleanup_for_retry() {
        let (mut lease, mut child) = live_workspace_lease();
        let (store, state_path) = temporary_store();
        std::fs::create_dir_all(state_path.parent().unwrap()).unwrap();
        let group_id = Uuid::new_v4();
        let session = crate::workspace_session::SessionOwner::create(
            state_path.parent().unwrap().to_owned(),
            group_id,
            store.path().to_owned(),
            Vec::new(),
        )
        .unwrap();
        lease.group_id = Some(group_id);
        lease
            .workspace_supervisor
            .as_mut()
            .unwrap()
            .process_start_time_ticks += 1;
        let mut registry = store.load().unwrap();
        registry
            .workspace_groups
            .get_mut(&group_id)
            .unwrap()
            .supervisor = lease.workspace_supervisor.clone().unwrap();
        registry.leases.insert(lease.id, lease.clone());
        let mut routes = Routes::default();
        super::reconcile_with_supervisors(
            &mut registry,
            &mut routes,
            crate::process::lease_liveness,
            |_| Liveness::Indeterminate,
        );
        assert!(session.path().exists());
        assert!(child.try_wait().unwrap().is_none());

        // A context belonging to another identity must survive and remain
        // durably referenced, even after the app group has been killed.
        let report = reconcile(&mut registry, &mut routes, crate::process::lease_liveness);
        assert_eq!(child.wait().unwrap(), 128 + libc::SIGKILL);
        assert!(session.path().exists());
        assert!(registry.leases.contains_key(&lease.id));
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("session cleanup"))
        );
        let mut context: serde_json::Value =
            serde_json::from_slice(&std::fs::read(session.path()).unwrap()).unwrap();
        context["supervisor"]["process_start_time_ticks"] = serde_json::json!(
            lease
                .workspace_supervisor
                .as_ref()
                .unwrap()
                .process_start_time_ticks
        );
        std::fs::write(session.path(), serde_json::to_vec(&context).unwrap()).unwrap();
        let report = reconcile(&mut registry, &mut routes, crate::process::lease_liveness);
        assert_eq!(report.removed_dead_leases, 1);
        assert!(!session.path().exists());
        assert!(registry.leases.is_empty());
        std::fs::remove_dir_all(state_path.parent().unwrap()).unwrap();
    }

    #[test]
    fn legacy_workspace_without_original_path_keeps_its_cleanup_journal() {
        let group_id = Uuid::new_v4();
        let supervisor = crate::state::WorkspaceSupervisor {
            pid: u32::MAX,
            process_start_time_ticks: 0,
        };
        let mut member = lease("legacy.localhost");
        member.pid = u32::MAX;
        member.group_id = Some(group_id);
        member.workspace_supervisor = Some(supervisor.clone());
        let mut registry = Registry::empty();
        registry.workspace_groups.insert(
            group_id,
            crate::state::WorkspaceGroup {
                supervisor,
                runner: None,
                session_path: None,
            },
        );
        registry.leases.insert(member.id, member.clone());
        let mut routes = Routes::default();
        let report = super::reconcile_with_supervisors(
            &mut registry,
            &mut routes,
            |_| Liveness::Dead,
            |_| Liveness::Dead,
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("original workspace session path is unknown"))
        );
        assert!(registry.workspace_groups.contains_key(&group_id));
        assert!(registry.leases.contains_key(&member.id));
        assert_eq!(report.removed_dead_leases, 0);
        assert!(routes.owners.is_empty());
    }

    #[test]
    fn backend_failure_is_atomically_persisted_for_the_next_process() {
        let directory = std::env::temp_dir().join(format!("nook-reconcile-{}", Uuid::new_v4()));
        let path = directory.join("state.json");
        let store = Store::new(path.clone());
        let lease = lease("api.localhost");
        let owner = lease.id;
        store
            .mutate(|registry| {
                registry.leases.insert(owner, lease);
                Ok(())
            })
            .unwrap();
        let mut routes = Routes {
            owners: BTreeMap::from([("api.localhost".into(), owner)]),
            unavailable: true,
        };
        reconcile_store(&store, &mut routes, |_| Liveness::Dead).unwrap();
        let persisted = decode(&std::fs::read(&path).unwrap()).unwrap();
        assert!(!persisted.leases.contains_key(&owner));
        assert_eq!(persisted.pending_operations.len(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn alias_is_persisted_listed_and_requires_force_to_replace() {
        let (store, path) = temporary_store();
        let mut routes = Routes::default();
        let created = set_alias(&store, &mut routes, alias_request(false)).unwrap();
        let aliases = list_aliases(&store).unwrap();
        assert_eq!(aliases.len(), 1);
        assert_eq!(aliases[0], created.alias);
        assert!(matches!(
            set_alias(&store, &mut routes, alias_request(false)),
            Err(AliasError::Conflict(hostname)) if hostname == "alias.localhost"
        ));
        let replacement = set_alias(&store, &mut routes, alias_request(true)).unwrap();
        assert_eq!(replacement.warnings.len(), 1);
        assert_eq!(routes.owners["alias.localhost"], replacement.alias.id);
        assert_eq!(list_aliases(&store).unwrap(), [replacement.alias]);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn failed_publication_restores_the_replaced_alias_and_its_route() {
        let (store, path) = temporary_store();
        let mut routes = Routes::default();
        let previous = set_alias(&store, &mut routes, alias_request(false)).unwrap();
        let mut replacement = alias_request(true);
        replacement.target = "http://127.0.0.1:10".into();
        let mut published_owner = None;
        let result = set_alias_with(&store, &mut routes, replacement, |_, alias| {
            published_owner = Some(alias.id);
            assert_eq!(
                recorded_aliases(&store),
                std::slice::from_ref(&previous.alias),
                "replaced owners stay recorded while publishing"
            );
            Err::<(), _>(AliasError::State("publication refused".into()))
        });
        assert_eq!(
            result.unwrap_err(),
            AliasError::State("publication refused".into())
        );
        assert_ne!(published_owner, Some(previous.alias.id));
        assert_eq!(routes.owners["alias.localhost"], previous.alias.id);
        let registry = decode(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            registry.aliases.into_values().collect::<Vec<_>>(),
            [previous.alias]
        );
        assert!(registry.pending_operations.is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn concurrent_alias_removal_waits_until_publication_finishes() {
        let (store, path) = temporary_store();
        let mut routes = Routes::default();
        let removal_finished = Arc::new(AtomicBool::new(false));
        let mut remover = None;
        set_alias_with(&store, &mut routes, alias_request(false), |_, _| {
            let finished = Arc::clone(&removal_finished);
            let store = Store::new(path.clone());
            remover = Some(thread::spawn(move || {
                let warnings =
                    remove_alias(&store, &mut Routes::default(), "alias.localhost").unwrap();
                finished.store(true, Ordering::SeqCst);
                warnings
            }));
            thread::sleep(Duration::from_millis(300));
            assert!(
                !removal_finished.load(Ordering::SeqCst),
                "alias remove ran while the alias was being published"
            );
            Ok::<_, AliasError>(())
        })
        .unwrap();
        assert!(remover.unwrap().join().unwrap().is_empty());
        assert!(
            list_aliases(&store).unwrap().is_empty(),
            "the removal applies to the published alias, after publication"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    fn recorded_aliases(store: &Store) -> Vec<Alias> {
        store.load().unwrap().aliases.into_values().collect()
    }

    #[test]
    fn alias_removal_is_idempotent_and_cannot_remove_a_foreign_owner() {
        let (store, path) = temporary_store();
        let mut routes = Routes::default();
        let created = set_alias(&store, &mut routes, alias_request(false)).unwrap();
        let foreign_owner = Uuid::new_v4();
        routes
            .owners
            .insert(created.alias.hostname.clone(), foreign_owner);
        assert!(
            remove_alias(&store, &mut routes, "alias.localhost")
                .unwrap()
                .is_empty()
        );
        assert!(
            remove_alias(&store, &mut routes, "alias.localhost")
                .unwrap()
                .is_empty()
        );
        assert_eq!(routes.owners["alias.localhost"], foreign_owner);
        assert!(list_aliases(&store).unwrap().is_empty());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn failed_alias_cleanup_is_journaled_without_restoring_the_alias() {
        let (store, path) = temporary_store();
        let mut routes = Routes::default();
        set_alias(&store, &mut routes, alias_request(false)).unwrap();
        routes.unavailable = true;
        assert_eq!(
            remove_alias(&store, &mut routes, "alias.localhost")
                .unwrap()
                .len(),
            1
        );
        let registry = decode(&std::fs::read(&path).unwrap()).unwrap();
        assert!(registry.aliases.is_empty());
        assert_eq!(registry.pending_operations.len(), 1);
        routes.unavailable = false;
        reconcile_store(&store, &mut routes, |_| Liveness::Dead).unwrap();
        assert!(
            decode(&std::fs::read(&path).unwrap())
                .unwrap()
                .pending_operations
                .is_empty()
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    fn alias_request(force: bool) -> AliasRequest {
        AliasRequest {
            hostname: "alias.localhost".into(),
            target: "http://127.0.0.1:9".into(),
            scheme: Scheme::Http,
            tls: true,
            preserve_host: false,
            force,
            follows: None,
        }
    }

    fn temporary_store() -> (Store, std::path::PathBuf) {
        let directory = std::env::temp_dir().join(format!("nook-alias-{}", Uuid::new_v4()));
        let path = directory.join("state.json");
        (Store::new(path.clone()), path)
    }

    fn alias(hostname: &str) -> Alias {
        Alias {
            id: Uuid::new_v4(),
            hostname: hostname.into(),
            target: "http://127.0.0.1:3000".into(),
            scheme: Scheme::Http,
            tls: true,
            preserve_host: false,
            follows: None,
        }
    }

    fn lease(hostname: &str) -> Lease {
        Lease {
            worktree: None,
            group_id: None,
            workspace_supervisor: None,
            lan: false,
            id: Uuid::new_v4(),
            hostname: hostname.into(),
            target: "http://127.0.0.1:3001".into(),
            scheme: Scheme::Http,
            tls: true,
            pid: 1,
            pgid: 1,
            process_start_time_ticks: 1,
            state: LeaseState::Ready,
        }
    }
}
