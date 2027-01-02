#![cfg(unix)]

mod support;

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use support::caddy::CaddyHarness;

#[test]
fn real_nook_routes_alias_and_run_through_caddy_https() {
    if std::env::var_os("NOOK_E2E_DIRECT").is_none() && std::env::var_os("NOOK_E2E_NETNS").is_none()
    {
        let output = Command::new("unshare")
            .args(["--user", "--map-root-user", "--net"])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "real_nook_routes_alias_and_run_through_caddy_https",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("NOOK_E2E_NETNS", "1")
            .output()
            .expect("unshare is required for isolated standard-port integration tests");
        assert!(
            output.status.success(),
            "network namespace test failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    if std::env::var_os("NOOK_E2E_NETNS").is_some() {
        assert_success(
            &Command::new("ip")
                .args(["link", "set", "lo", "up"])
                .output()
                .unwrap(),
        );
    }
    let harness = CaddyHarness::start_on_standard_ports();
    let directory = harness.root().join("nook-e2e");
    let config_home = directory.join("config");
    let state_home = directory.join("state");
    fs::create_dir_all(config_home.join("nook")).unwrap();
    fs::write(
        config_home.join("nook/config.toml"),
        format!(
            "format_version = 1\ncaddy_admin = \"{}\"\n",
            harness.admin_url()
        ),
    )
    .unwrap();
    let unique = format!("nooke2e{}", std::process::id());
    let alias_host = format!("alias-{unique}.localhost");
    let run_host = format!("run-{unique}.localhost");
    let http_alias_host = format!("http-alias-{unique}.localhost");
    let tls_alias_host = format!("tls-alias-{unique}.localhost");
    let http_run_host = format!("http-run-{unique}.localhost");
    let http_only_run_host = format!("http-only-run-{unique}.localhost");
    let foreign_host = format!("foreign-{unique}.localhost");
    harness.reload_sites(&format!(
        "http://localhost:80 {{
	respond \"http-ok\"
}}

https://localhost:443 {{
	bind 127.0.0.1
	tls internal
	@foreign host {foreign_host}
	handle @foreign {{
		respond \"foreign\"
	}}
	respond \"https-ok\"
}}"
    ));
    let invalid_override = nook(
        &config_home,
        &state_home,
        &["--caddy-socket", "/does/not/exist/admin.socket", "status"],
    );
    assert!(!invalid_override.status.success());
    assert!(
        String::from_utf8_lossy(&invalid_override.stderr).contains("/does/not/exist/admin.socket")
    );
    let admin_address = harness.admin_url();
    let admin_socket = admin_address
        .strip_prefix("unix/")
        .expect("standard-port harness must use a Unix admin socket");
    let status = nook(
        &config_home,
        &state_home,
        &["status", "--caddy-socket", admin_socket],
    );
    assert_success(&status);
    assert_eq!(
        fs::metadata(harness.admin_socket().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o660
    );
    assert!(String::from_utf8_lossy(&status.stdout).contains("caddy\tok"));
    assert!(
        String::from_utf8_lossy(&status.stderr)
            .contains(&format!("caddy trust --address {}", admin_address))
    );
    let foreign_config = fetch_config(&harness);
    let rejected = nook(
        &config_home,
        &state_home,
        &["alias", "set", &foreign_host, "39999", "--force"],
    );
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("foreign Caddy route"));
    assert_eq!(fetch_config(&harness), foreign_config);

    let concurrent_hosts = [
        format!("one-{unique}.localhost"),
        format!("two-{unique}.localhost"),
    ];
    let creations: Vec<_> = concurrent_hosts
        .iter()
        .enumerate()
        .map(|(index, hostname)| {
            let config_home = config_home.clone();
            let state_home = state_home.clone();
            let hostname = hostname.clone();
            thread::spawn(move || {
                nook(
                    &config_home,
                    &state_home,
                    &["alias", "set", &hostname, &format!("31{}01", index)],
                )
            })
        })
        .collect();
    for creation in creations {
        assert_success(&creation.join().unwrap());
    }
    let removals: Vec<_> = concurrent_hosts
        .iter()
        .map(|hostname| {
            let config_home = config_home.clone();
            let state_home = state_home.clone();
            let hostname = hostname.clone();
            thread::spawn(move || nook(&config_home, &state_home, &["alias", "remove", &hostname]))
        })
        .collect();
    for removal in removals {
        assert_success(&removal.join().unwrap());
    }

    let upstream = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let upstream_port = upstream.local_addr().unwrap().port();
    let upstream_server = thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = upstream.accept().unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nalias-via-nook",
                )
                .unwrap();
        }
    });
    let set_alias = nook(
        &config_home,
        &state_home,
        &["alias", "set", &alias_host, &upstream_port.to_string()],
    );
    assert!(
        set_alias.status.success(),
        "stderr: {}\nCaddy log:\n{}",
        String::from_utf8_lossy(&set_alias.stderr),
        fs::read_to_string(harness.root().join("stderr.log")).unwrap_or_default()
    );
    assert_eq!(https_body(&alias_host), "alias-via-nook");
    harness.reload();
    let before_doctor = fetch_config(&harness);
    let before_state = fs::read(state_home.join("nook/state.json")).unwrap();
    let diagnosis = nook(&config_home, &state_home, &["doctor", "--json"]);
    assert_eq!(diagnosis.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&diagnosis.stdout).unwrap();
    assert!(
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["reason_code"] == "expected_route_absent")
    );
    assert_eq!(fetch_config(&harness), before_doctor);
    assert_eq!(
        fs::read(state_home.join("nook/state.json")).unwrap(),
        before_state
    );
    let list = nook(&config_home, &state_home, &["list"]);
    assert_success(&list);
    assert!(
        String::from_utf8(list.stdout)
            .unwrap()
            .contains(&alias_host)
    );
    assert_eq!(https_body(&alias_host), "alias-via-nook");
    upstream_server.join().unwrap();
    assert_success(&nook(&config_home, &state_home, &["doctor", "--json"]));
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "remove", &alias_host],
    ));

    let http_upstream = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let http_upstream_port = http_upstream.local_addr().unwrap().port();
    let http_upstream_server = thread::spawn(move || {
        let (mut stream, _) = http_upstream.accept().unwrap();
        let mut request = [0_u8; 2048];
        let _ = stream.read(&mut request).unwrap();
        stream
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhttp-via-nook!",
            )
            .unwrap();
    });
    let http_target = format!("http://127.0.0.1:{http_upstream_port}");
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "set", &http_alias_host, &http_target, "--no-tls"],
    ));
    assert_eq!(http_body(&http_alias_host), "http-via-nook!");
    http_upstream_server.join().unwrap();
    assert_not_exposed_over_https(&http_alias_host, "http-via-nook!");
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "remove", &http_alias_host],
    ));

    let tls_reservation = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let tls_upstream_port = tls_reservation.local_addr().unwrap().port();
    drop(tls_reservation);
    let mut tls_upstream = Command::new("openssl")
        .args(["s_server", "-quiet", "-www", "-accept"])
        .arg(format!("127.0.0.1:{tls_upstream_port}"))
        .arg("-cert")
        .arg(harness.root().join("test-upstream.crt"))
        .arg("-key")
        .arg(harness.root().join("test-upstream.key"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for_port(tls_upstream_port);
    let tls_target = format!("https://localhost:{tls_upstream_port}");
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "set", &tls_alias_host, &tls_target],
    ));
    assert!(https_body(&tls_alias_host).contains("s_server"));
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "remove", &tls_alias_host],
    ));
    let _ = tls_upstream.kill();
    let _ = tls_upstream.wait();

    let script = "import os,http.server;http.server.ThreadingHTTPServer((os.environ['HOST'],int(os.environ['PORT'])),http.server.SimpleHTTPRequestHandler).serve_forever()";
    let mut running = Command::new(env!("CARGO_BIN_EXE_nook"))
        .env("NOOK_DISABLE_UPDATE_CHECK", "1")
        .args([
            "run",
            "--name",
            &run_host,
            "--",
            "/usr/bin/python3",
            "-c",
            script,
        ])
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_STATE_HOME", &state_home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for_state(&state_home, &run_host, "ready");
    assert!(https_body(&run_host).contains("Directory listing"));
    assert!(
        TcpStream::connect((
            Ipv4Addr::new(127, 0, 0, 2),
            application_port(&state_home, &run_host)
        ))
        .is_err()
    );
    assert_success(
        &Command::new("kill")
            .args(["-INT", &running.id().to_string()])
            .output()
            .unwrap(),
    );
    assert_eq!(running.wait().unwrap().code(), Some(130));

    // An alias set with --follow moves to the run's new port when it restarts.
    let follow_host = format!("follow-{unique}.localhost");
    for (round, port) in [(0, "39101"), (1, "39102")] {
        let mut running = Command::new(env!("CARGO_BIN_EXE_nook"))
            .env("NOOK_DISABLE_UPDATE_CHECK", "1")
            .args([
                "run",
                "--name",
                &run_host,
                "--app-port",
                port,
                "--",
                "/usr/bin/python3",
                "-c",
                script,
            ])
            .env("XDG_CONFIG_HOME", &config_home)
            .env("XDG_STATE_HOME", &state_home)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        wait_for_state(&state_home, &run_host, "ready");
        if round == 0 {
            assert_success(&nook(
                &config_home,
                &state_home,
                &["alias", "set", &follow_host, &run_host, "--follow"],
            ));
        }
        let list = nook(&config_home, &state_home, &["alias", "list"]);
        let list = String::from_utf8(list.stdout).unwrap();
        assert!(
            list.contains(&format!(
                "{follow_host} -> http://127.0.0.1:{port}/ (follows {run_host})"
            )),
            "{list}"
        );
        assert!(https_body(&follow_host).contains("Directory listing"));
        assert_success(
            &Command::new("kill")
                .args(["-INT", &running.id().to_string()])
                .output()
                .unwrap(),
        );
        assert_eq!(running.wait().unwrap().code(), Some(130));
    }
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "remove", &follow_host],
    ));

    let lan_host = http_run_host.replace(".localhost", ".local");
    let lan_config = directory.join("nook.toml");
    fs::write(&lan_config, "format_version = 1\nlan = false\n").unwrap();
    fs::write(
        directory.join("nook.local.toml"),
        "format_version = 1\nlan = true\n",
    )
    .unwrap();
    for (bind, tls) in [
        ("127.0.0.1", false),
        ("0.0.0.0", false),
        ("127.0.0.1", true),
        ("0.0.0.0", true),
    ] {
        let lan_script = format!(
            "import os;assert os.environ['HOST']=='{bind}';assert os.environ['NOOK_LAN_URL']=='http://{lan_host}';assert os.environ['__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS']=='{lan_host}';{script}"
        );
        let mut command = Command::new(env!("CARGO_BIN_EXE_nook"));
        command.env("NOOK_DISABLE_UPDATE_CHECK", "1").args([
            "run",
            "--name",
            &http_run_host,
            "--config",
            lan_config.to_str().unwrap(),
            "--local",
            "--run-bind-address",
            bind,
        ]);
        if !tls {
            command.arg("--no-tls");
        }
        let mut running = command
            .args(["--", "/usr/bin/python3", "-c", &lan_script])
            .env("XDG_CONFIG_HOME", &config_home)
            .env("XDG_STATE_HOME", &state_home)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        wait_for_state(&state_home, &http_run_host, "ready");
        assert!(http_body(&lan_host).contains("Directory listing"));
        let lan_port = application_port(&state_home, &http_run_host);
        assert_eq!(
            TcpStream::connect((Ipv4Addr::new(127, 0, 0, 2), lan_port)).is_ok(),
            bind == "0.0.0.0"
        );
        if tls {
            assert!(https_body(&http_run_host).contains("Directory listing"));
        } else {
            assert!(http_body(&http_run_host).contains("Directory listing"));
            assert_not_exposed_over_https(&http_run_host, "Directory listing");
        }
        // Reconciliation must retain both routes for a live LAN process.
        assert_success(&nook(&config_home, &state_home, &["prune"]));
        assert!(http_body(&lan_host).contains("Directory listing"));
        let status = nook(&config_home, &state_home, &["status"]);
        assert_success(&status);
        assert!(String::from_utf8_lossy(&status.stdout).contains("drift\tclean"));
        if tls && bind == "127.0.0.1" {
            let failed = nook(
                &config_home,
                &state_home,
                &[
                    "run",
                    "--name",
                    &http_run_host,
                    "--lan",
                    "--force",
                    "--",
                    "/does/not/exist",
                ],
            );
            assert!(!failed.status.success());
            assert!(http_body(&lan_host).contains("Directory listing"));
            assert!(https_body(&http_run_host).contains("Directory listing"));
            // Replacing a LAN run with a local-only run must withdraw its HTTP companion.
            assert_success(&nook(
                &config_home,
                &state_home,
                &[
                    "run",
                    "--name",
                    &http_run_host,
                    "--no-lan",
                    "--force",
                    "--",
                    "/bin/true",
                ],
            ));
            assert!(!fetch_config(&harness).contains(&lan_host));
        }
        assert_success(
            &Command::new("kill")
                .args(["-TERM", &running.id().to_string()])
                .output()
                .unwrap(),
        );
        assert_eq!(running.wait().unwrap().code(), Some(143));
        let mut output = String::new();
        running
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        assert!(
            output.contains(&format!("  lan        http://{lan_host}\n")),
            "{output}"
        );
        assert!(!fetch_config(&harness).contains(&lan_host));
        assert!(TcpStream::connect((Ipv4Addr::new(127, 0, 0, 2), lan_port)).is_err());
    }
    assert!(!fetch_config(&harness).contains(&alias_host));
    assert!(!fetch_config(&harness).contains(&run_host));
    assert!(!fetch_config(&harness).contains(&http_alias_host));
    assert!(!fetch_config(&harness).contains(&tls_alias_host));
    assert!(!fetch_config(&harness).contains(&http_run_host));

    harness.reload_sites(
        "http://localhost:80 {
\trespond \"http-only-caddy\"
}",
    );
    let tls_without_https_server = nook(
        &config_home,
        &state_home,
        &["run", "--name", "needs-https", "--", "/usr/bin/true"],
    );
    assert!(!tls_without_https_server.status.success());
    assert!(
        String::from_utf8_lossy(&tls_without_https_server.stderr)
            .contains("listening explicitly on :443")
    );

    let mut http_only_running = Command::new(env!("CARGO_BIN_EXE_nook"))
        .env("NOOK_DISABLE_UPDATE_CHECK", "1")
        .args([
            "run",
            "--name",
            &http_only_run_host,
            "--no-tls",
            "--",
            "/usr/bin/python3",
            "-c",
            script,
        ])
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_STATE_HOME", &state_home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for_state(&state_home, &http_only_run_host, "ready");
    assert!(http_body(&http_only_run_host).contains("Directory listing"));
    assert_not_exposed_over_https(&http_only_run_host, "Directory listing");
    assert_success(
        &Command::new("kill")
            .args(["-TERM", &http_only_running.id().to_string()])
            .output()
            .unwrap(),
    );
    assert_eq!(http_only_running.wait().unwrap().code(), Some(143));
    assert!(!fetch_config(&harness).contains(&http_only_run_host));
    harness.reload_sites(
        "http://one.localhost:80 {\n bind 127.0.0.1\n respond 404\n}\n\
         http://two.localhost:80 {\n bind 127.0.0.2\n respond 404\n}\n\
         https://localhost:443 {\n bind 127.0.0.1\n tls internal\n respond 404\n}",
    );
    assert_success(&nook(
        &config_home,
        &state_home,
        &["run", "--name", "https-only", "--", "/bin/true"],
    ));
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "https-only", "3000"],
    ));
    assert_success(&nook(
        &config_home,
        &state_home,
        &["alias", "remove", "https-only"],
    ));
    let ambiguous_lan = nook(
        &config_home,
        &state_home,
        &["run", "--name", "lan", "--lan", "--", "/bin/true"],
    );
    assert!(!ambiguous_lan.status.success());
    assert!(String::from_utf8_lossy(&ambiguous_lan.stderr).contains("exactly one HTTP server"));
    assert_eq!(
        fs::metadata(harness.admin_socket().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o660,
        "Caddy must preserve group access to its admin socket after Nook route cleanup"
    );
}

fn nook(config_home: &Path, state_home: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nook"))
        .args(arguments)
        .env("XDG_CONFIG_HOME", config_home)
        .env("XDG_STATE_HOME", state_home)
        .env("NOOK_DISABLE_UPDATE_CHECK", "1")
        .output()
        .unwrap()
}

fn https_body(hostname: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let output = curl("https", 443, hostname);
        if output.status.success() {
            return String::from_utf8(output.stdout).unwrap();
        }
        if Instant::now() >= deadline {
            assert_success(&output);
        }
        // Caddy acknowledges a dynamic configuration before its internal CA
        // has necessarily finished issuing the first certificate for a host.
        thread::sleep(Duration::from_millis(50));
    }
}

fn http_body(hostname: &str) -> String {
    let output = curl("http", 80, hostname);
    assert_success(&output);
    String::from_utf8(output.stdout).unwrap()
}

fn assert_not_exposed_over_https(hostname: &str, forbidden_body: &str) {
    let output = curl("https", 443, hostname);
    assert!(
        !output.status.success()
            || !String::from_utf8_lossy(&output.stdout).contains(forbidden_body),
        "HTTP-only route unexpectedly exposed over HTTPS"
    );
}

fn curl(scheme: &str, port: u16, hostname: &str) -> Output {
    Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--insecure",
            "--resolve",
        ])
        .arg(format!("{hostname}:{port}:127.0.0.1"))
        .arg(format!("{scheme}://{hostname}/"))
        .output()
        .unwrap()
}

fn fetch_config(harness: &CaddyHarness) -> String {
    harness.config_json()
}

fn wait_for_state(state_home: &Path, hostname: &str, expected: &str) {
    let state_path = state_home.join("nook/state.json");
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if fs::read(&state_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|registry| {
                registry["leases"].as_object().is_some_and(|leases| {
                    leases
                        .values()
                        .any(|lease| lease["hostname"] == hostname && lease["state"] == expected)
                })
            })
        {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("{hostname} did not become {expected}");
}

fn application_port(state_home: &Path, hostname: &str) -> u16 {
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(state_home.join("nook/state.json")).unwrap()).unwrap();
    let lease = state["leases"]
        .as_object()
        .unwrap()
        .values()
        .find(|lease| lease["hostname"] == hostname)
        .unwrap();
    url::Url::parse(lease["target"].as_str().unwrap())
        .unwrap()
        .port()
        .unwrap()
}

fn wait_for_port(port: u16) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("TLS upstream did not listen on {port}");
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
