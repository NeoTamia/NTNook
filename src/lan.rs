//! Per-run mDNS announcements for HTTP access through Caddy.

use std::io;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use mdns_sd::{DaemonEvent, IfKind, Receiver, ServiceDaemon, ServiceInfo};
use uuid::Uuid;

/// Flattens a route name into one `.local` label: Windows only sends mDNS
/// queries for single-label names, so `api.project` becomes `api-project.local`.
pub(crate) fn hostname(localhost: &str) -> String {
    format!("{}.local", label(localhost))
}

/// A route name as one DNS label (`api.project` becomes `api-project`), also
/// used for public tunnel hostnames.
pub(crate) fn label(localhost: &str) -> String {
    let name = localhost.strip_suffix(".localhost").unwrap_or(localhost);
    // Match mDNS's canonical .local suffix, including names such as api.local.
    let label = name.trim_end_matches(".local").replace('.', "-");
    if label.len() <= MAX_LABEL {
        return label;
    }
    // Keep long flattened names valid DNS labels while staying unique and stable.
    use sha2::Digest;
    let digest = sha2::Sha256::digest(label.as_bytes());
    let suffix: String = digest[..4]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let prefix = label[..MAX_LABEL - suffix.len() - 1].trim_end_matches('-');
    format!("{prefix}-{suffix}")
}

const MAX_LABEL: usize = 63;

/// The multi-label `.local` name (`api.project.local`), also announced for
/// resolvers that support it. `None` when the name is already a single label.
pub(crate) fn alternate_hostname(localhost: &str) -> Option<String> {
    let name = localhost.strip_suffix(".localhost").unwrap_or(localhost);
    let dotted = format!("{}.local", name.trim_end_matches(".local"));
    (dotted != hostname(localhost)).then_some(dotted)
}

/// Lets a LAN Caddy route also answer the multi-label name; the single-label
/// name stays first, as the route's identity.
pub(crate) fn add_alternate_host(route: &mut serde_json::Value, localhost: &str) {
    if let Some(alternate) = alternate_hostname(localhost)
        && let Some(hosts) = route["match"][0]["host"].as_array_mut()
    {
        hosts.push(alternate.into());
    }
}

/// Every LAN name of a route, the single-label one first.
pub(crate) fn hostnames(localhost: &str) -> Vec<String> {
    std::iter::once(hostname(localhost))
        .chain(alternate_hostname(localhost))
        .collect()
}

pub(crate) fn interface_addresses() -> io::Result<Vec<(String, Ipv4Addr)>> {
    let mut addresses: Vec<_> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|interface| interface.is_oper_up())
        .filter_map(|interface| match interface.addr {
            if_addrs::IfAddr::V4(address) if !address.ip.is_loopback() => {
                Some((interface.name, address.ip))
            }
            _ => None,
        })
        .collect();
    addresses.sort_by(|left, right| left.1.cmp(&right.1).then_with(|| left.0.cmp(&right.0)));
    Ok(addresses)
}

pub(crate) fn addresses() -> io::Result<Vec<Ipv4Addr>> {
    let mut addresses: Vec<_> = interface_addresses()?
        .into_iter()
        .map(|(_, address)| address)
        .collect();
    addresses.dedup();
    Ok(addresses)
}

pub(crate) fn is_virtual_interface(name: &str, address: Ipv4Addr) -> bool {
    let name = name.to_ascii_lowercase();
    let octets = address.octets();
    name.contains("tailscale")
        || [
            "docker",
            "br-",
            "virbr",
            "wsl",
            "vmware",
            "vmnet",
            "vboxnet",
            "hyper-v",
            "vethernet",
            "podman",
            "veth",
            "cni",
            "zt",
            "tun",
            "wg",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || address.is_link_local()
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
}

pub(crate) struct Advertisement {
    daemon: ServiceDaemon,
    events: Receiver<DaemonEvent>,
    hostnames: Vec<String>,
    port: u16,
    owner: Uuid,
    last_owner_check: Instant,
}

impl Advertisement {
    #[cfg(all(test, unix))]
    pub(crate) fn daemon_for_test(&self) -> ServiceDaemon {
        self.daemon.clone()
    }

    pub(crate) fn start(localhost: &str, port: u16, owner: Uuid) -> mdns_sd::Result<Self> {
        Self::register(ServiceDaemon::new()?, localhost, port, owner)
    }

    pub(crate) fn is_displaced(&mut self, store: &crate::state::Store) -> bool {
        if self.last_owner_check.elapsed() < Duration::from_millis(250) {
            return false;
        }
        self.last_owner_check = Instant::now();
        // A transient read failure does not prove that ownership was revoked.
        store.load().is_ok_and(|registry| {
            !registry
                .leases
                .get(&self.owner)
                .is_some_and(|lease| lease.lan)
        })
    }

    fn register(
        daemon: ServiceDaemon,
        localhost: &str,
        port: u16,
        owner: Uuid,
    ) -> mdns_sd::Result<Self> {
        // Keep the guard alive during setup too, so failures shut the daemon down.
        let events = match daemon.monitor() {
            Ok(events) => events,
            Err(error) => {
                let _ = daemon.shutdown();
                return Err(error);
            }
        };
        let advertisement = Self {
            daemon,
            events,
            hostnames: hostnames(localhost)
                .into_iter()
                .map(|name| format!("{name}."))
                .collect(),
            port,
            owner,
            last_owner_check: Instant::now(),
        };
        // The LAN Caddy route accepts IPv4 clients.
        advertisement.daemon.disable_interface(IfKind::IPv6)?;
        advertisement.daemon.disable_interface(IfKind::LoopbackV4)?;
        for (index, hostname) in advertisement.hostnames.iter().enumerate() {
            let instance = if index == 0 {
                format!("nook-{owner}")
            } else {
                format!("nook-{owner}-{index}")
            };
            let service = ServiceInfo::new(
                "_http._tcp.local.",
                &instance,
                hostname,
                "",
                port,
                &[("path", "/")][..],
            )?
            .enable_addr_auto();
            advertisement.daemon.register(service)?;
        }
        Ok(advertisement)
    }

    pub(crate) fn warnings(&self) -> impl Iterator<Item = String> + '_ {
        self.events.try_iter().filter_map(|event| match event {
            DaemonEvent::Error(error) => Some(format!(
                "LAN name discovery failed: {error}"
            )),
            DaemonEvent::NameChange(change) if self.hostnames.contains(&change.original) => Some(format!(
                "LAN name {} conflicts on {}; mDNS renamed it to {} (service port {}). Restart with another --name so the Caddy route and mDNS name agree",
                change.original.trim_end_matches('.'),
                change.intf_name,
                change.new_name.trim_end_matches('.'),
                self.port,
            )),
            _ => None,
        })
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        // shutdown sends goodbye records before acknowledging completion.
        if let Ok(status) = self.daemon.shutdown() {
            let _ = status.recv_timeout(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdns_sd::{DaemonStatus, HostnameResolutionEvent, ServiceEvent};
    use std::net::UdpSocket;
    use std::time::Instant;

    #[test]
    fn lan_names_preserve_project_labels() {
        assert_eq!(hostname("api.localhost"), "api.local");
        assert_eq!(hostname("api.project.localhost"), "api-project.local");
        assert_eq!(hostname("api.localhost.localhost"), "api-localhost.local");
        assert_eq!(hostname("api.local.localhost"), "api.local");
        let long = format!("{}.{}.localhost", "a".repeat(40), "b".repeat(40));
        let flattened = hostname(&long);
        let label = flattened.strip_suffix(".local").unwrap();
        assert_eq!(label.len(), MAX_LABEL);
        assert!(!label.contains('.'));
        assert_eq!(flattened, hostname(&long));
        assert_ne!(flattened, hostname(&long.replacen('b', "c", 1)));
    }

    #[test]
    fn multi_label_names_keep_a_dotted_alternate() {
        assert_eq!(alternate_hostname("api.localhost"), None);
        assert_eq!(alternate_hostname("api.local.localhost"), None);
        assert_eq!(
            hostnames("api.project.localhost"),
            ["api-project.local", "api.project.local"]
        );
        let mut route = serde_json::json!({"match": [{"host": ["api-project.local"]}]});
        add_alternate_host(&mut route, "api.project.localhost");
        assert_eq!(
            route["match"][0]["host"],
            serde_json::json!(["api-project.local", "api.project.local"])
        );
        let mut route = serde_json::json!({"match": [{"host": ["api.local"]}]});
        add_alternate_host(&mut route, "api.localhost");
        assert_eq!(route["match"][0]["host"], serde_json::json!(["api.local"]));
    }

    #[test]
    fn automatic_lan_filtering_targets_common_virtual_interfaces() {
        assert!(is_virtual_interface(
            "docker0",
            "172.18.0.1".parse().unwrap()
        ));
        assert!(is_virtual_interface(
            "br-1234",
            "192.168.16.1".parse().unwrap()
        ));
        for name in ["vmnet1", "podman0", "veth0", "cni0", "zt0", "tun0", "wg0"] {
            assert!(
                is_virtual_interface(name, "172.18.0.20".parse().unwrap()),
                "{name}"
            );
        }
        assert!(is_virtual_interface(
            "Tailscale",
            "192.168.1.20".parse().unwrap()
        ));
        assert!(is_virtual_interface(
            "wlan0",
            "100.83.185.25".parse().unwrap()
        ));
        assert!(is_virtual_interface(
            "eth0",
            "169.254.1.20".parse().unwrap()
        ));
        assert!(!is_virtual_interface(
            "wlan0",
            "192.168.1.20".parse().unwrap()
        ));
        assert!(!is_virtual_interface(
            "eth0",
            "172.18.0.20".parse().unwrap()
        ));
    }

    #[test]
    fn mdns_resolves_the_hostname_and_withdraws_the_service_on_drop() {
        // Exercise real multicast on loopback at an ephemeral UDP port; no LAN
        // connection or system mDNS responder is required for this test.
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = socket.local_addr().unwrap().port();
        drop(socket);
        let daemon = ServiceDaemon::new_with_port(port).unwrap();
        let status = daemon.clone();
        let owner = Uuid::new_v4();
        let local_name = format!("test-{owner}.wt.localhost");
        let expected_host = format!("{}.", hostname(&local_name));
        let alternate_host = format!("{}.", alternate_hostname(&local_name).unwrap());
        let expected_service = format!("nook-{owner}._http._tcp.local.");
        let advertisement = Advertisement::register(daemon, &local_name, 12345, owner).unwrap();
        advertisement.daemon.disable_interface(IfKind::All).unwrap();
        advertisement
            .daemon
            .enable_interface(IfKind::LoopbackV4)
            .unwrap();

        let client = ServiceDaemon::new_with_port(port).unwrap();
        client.disable_interface(IfKind::All).unwrap();
        client.enable_interface(IfKind::LoopbackV4).unwrap();
        let services = client.browse("_http._tcp.local.").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        for host in [&expected_host, &alternate_host] {
            let hosts = client.resolve_hostname(host, Some(5000)).unwrap();
            loop {
                let event = hosts
                    .recv_deadline(deadline)
                    .expect("mDNS hostname did not resolve");
                if let HostnameResolutionEvent::AddressesFound(name, addresses) = event {
                    assert_eq!(&name, host);
                    assert!(
                        addresses
                            .iter()
                            .all(|address| address.to_ip_addr().is_ipv4())
                    );
                    assert!(
                        addresses
                            .iter()
                            .any(|address| address.to_ip_addr().is_loopback())
                    );
                    break;
                }
            }
        }
        loop {
            let event = services
                .recv_deadline(deadline)
                .expect("HTTP service did not resolve");
            if let ServiceEvent::ServiceResolved(service) = event
                && service.fullname == expected_service
            {
                assert_eq!(service.host, expected_host);
                assert_eq!(service.port, 12345);
                break;
            }
        }

        drop(advertisement);
        assert_eq!(
            status
                .status()
                .unwrap()
                .recv_timeout(Duration::from_secs(1))
                .unwrap(),
            DaemonStatus::Shutdown
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let event = services
                .recv_deadline(deadline)
                .expect("mDNS goodbye was not received");
            if let ServiceEvent::ServiceRemoved(_, name) = event
                && name == expected_service
            {
                break;
            }
        }
        client
            .shutdown()
            .unwrap()
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
    }
}
