//! Running several copies of an app at once with the HTTP transport.
//!
//! Each copy needs its own ports. Unless [`RemoteHttpPlugin::with_port`] fixed them, the plugin
//! takes the first free pair among `DEFAULT_PORT + 2k` (main app) and `DEFAULT_RENDER_PORT + 2k`
//! (render app): 15702/15703, then 15704/15705, and so on. The sockets are bound while the app is
//! being built and handed to the server, so copies started at the same moment cannot race for a
//! port.
//!
//! Each copy also writes a small JSON file describing itself ([`InstanceInfo`]) to
//! [`registry_dir`], and removes it when the app is dropped. Tools such as the `bevy_mcp` bridge
//! read that folder to list the running copies and pick the one to talk to. Entries left behind by
//! a crash are removed by the next copy that starts, once their port no longer answers.
//!
//! Set the `BEVY_INSTANCE_NAME` environment variable to label a copy (for example `player-1`).
//!
//! [`RemoteHttpPlugin::with_port`]: crate::http::RemoteHttpPlugin::with_port

use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// How many port pairs the plugin tries before giving up.
pub const MAX_PORT_ATTEMPTS: u16 = 50;

/// The environment variable that labels this copy in the instance registry.
pub const INSTANCE_NAME_VAR: &str = "BEVY_INSTANCE_NAME";

/// The folder holding one JSON file ([`InstanceInfo`]) per running copy:
/// `<temp dir>/bevy_remote/instances`.
pub fn registry_dir() -> PathBuf {
    env::temp_dir().join("bevy_remote").join("instances")
}

/// What a running copy writes about itself to [`registry_dir`], as `<pid>.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstanceInfo {
    /// Process id.
    pub pid: u32,
    /// Address the Remote Protocol listens on.
    pub address: IpAddr,
    /// Port of the main app's Remote Protocol server.
    pub port: u16,
    /// Port of the render app's Remote Protocol server, if it has one.
    pub render_port: Option<u16>,
    /// File name of the executable, without its extension.
    pub name: String,
    /// The value of `BEVY_INSTANCE_NAME`, if set.
    pub label: Option<String>,
    /// When the copy started, in seconds since the Unix epoch.
    pub started_unix: u64,
}

/// Ports and sockets reserved for one copy.
pub(crate) struct Reserved {
    pub port: u16,
    pub listener: TcpListener,
    pub render: Option<(u16, TcpListener)>,
    /// Why the render port could not be bound, when the main port was kept without it.
    pub render_error: Option<String>,
}

/// Binds the main (and, if given, render) port. With `auto`, tries successive pairs.
pub(crate) fn reserve(
    address: IpAddr,
    port: u16,
    render_port: Option<u16>,
    auto: bool,
) -> Result<Reserved, String> {
    let attempts = if auto { MAX_PORT_ATTEMPTS } else { 1 };
    let mut last_error = None;
    for k in 0..attempts {
        let Some(port) = port.checked_add(2 * k) else {
            break;
        };
        let listener = match TcpListener::bind((address, port)) {
            Ok(listener) => listener,
            Err(error) => {
                last_error = Some(format!("port {port}: {error}"));
                continue;
            }
        };
        let render = match render_port {
            None => None,
            Some(render_port) => {
                let Some(render_port) = render_port.checked_add(2 * k) else {
                    break;
                };
                match TcpListener::bind((address, render_port)) {
                    Ok(render_listener) => Some((render_port, render_listener)),
                    // With auto ports, the next pair may have both free.
                    Err(error) if auto => {
                        last_error = Some(format!("port {render_port}: {error}"));
                        continue;
                    }
                    // A fixed port stays fixed: serve the main app without the render app
                    // rather than nothing at all.
                    Err(error) => {
                        return Ok(Reserved {
                            port,
                            listener,
                            render: None,
                            render_error: Some(format!("port {render_port}: {error}")),
                        });
                    }
                }
            }
        };
        return Ok(Reserved {
            port,
            listener,
            render,
            render_error: None,
        });
    }
    Err(match (auto, last_error) {
        (true, Some(error)) => format!(
            "no free port pair among the {attempts} tried from {address}:{port} (last error: {error})"
        ),
        (_, Some(error)) => format!("could not listen on {address}:{error}"),
        (_, None) => format!("no usable port from {port}"),
    })
}

/// A socket bound while building the app, waiting for the server task to take it.
#[derive(Resource)]
pub(crate) struct ReservedListener(pub Mutex<Option<TcpListener>>);

/// This copy's entry in the instance registry. Dropping it (when the app is dropped) removes the
/// entry.
#[derive(Resource, Debug)]
pub struct InstanceRegistration {
    path: PathBuf,
    info: InstanceInfo,
}

impl InstanceRegistration {
    /// What this copy wrote about itself.
    pub fn info(&self) -> &InstanceInfo {
        &self.info
    }
}

impl Drop for InstanceRegistration {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Writes this copy's entry, after removing entries whose server no longer answers.
pub(crate) fn register(
    address: IpAddr,
    port: u16,
    render_port: Option<u16>,
) -> std::io::Result<InstanceRegistration> {
    register_in(&registry_dir(), address, port, render_port)
}

pub(crate) fn register_in(
    dir: &Path,
    address: IpAddr,
    port: u16,
    render_port: Option<u16>,
) -> std::io::Result<InstanceRegistration> {
    fs::create_dir_all(dir)?;
    prune_stale(dir);

    let info = InstanceInfo {
        pid: process::id(),
        address,
        port,
        render_port,
        name: env::current_exe()
            .ok()
            .and_then(|exe| exe.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "bevy".to_owned()),
        label: env::var(INSTANCE_NAME_VAR).ok().filter(|l| !l.is_empty()),
        started_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    };
    // One file per port: a process may run several apps (tests do), each with its own port.
    let path = dir.join(format!("{}-{}.json", info.pid, info.port));
    let json = serde_json::to_vec_pretty(&info).map_err(std::io::Error::other)?;
    // Write then rename, so readers never see a half-written file.
    let partial = path.with_extension("json.partial");
    fs::write(&partial, json)?;
    fs::rename(&partial, &path)?;
    Ok(InstanceRegistration { path, info })
}

/// Reads every entry of the registry, without checking that the copies are still running.
pub fn read_registry(dir: &Path) -> Vec<(PathBuf, InstanceInfo)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| {
            let info = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            Some((path, info))
        })
        .collect()
}

/// Whether something accepts connections on the copy's port.
pub fn is_reachable(info: &InstanceInfo) -> bool {
    let ip = match info.address {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    TcpStream::connect_timeout(&SocketAddr::new(ip, info.port), Duration::from_millis(200)).is_ok()
}

fn prune_stale(dir: &Path) {
    for (path, info) in read_registry(dir) {
        if !is_reachable(&info) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCALHOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn temp_registry(name: &str) -> PathBuf {
        let dir = env::temp_dir()
            .join("bevy_remote_tests")
            .join(format!("{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn auto_ports_skip_taken_pairs_and_keep_main_and_render_apart() {
        // Find a free base pair, then take its main port and the next pair's render port.
        let base = reserve(LOCALHOST, 20000, Some(20001), true).unwrap();
        let (base_port, base_render) = (base.port, base.render.as_ref().unwrap().0);
        assert_eq!(base_render, base_port + 1);
        drop(base);
        let _taken_main = TcpListener::bind((LOCALHOST, base_port)).unwrap();
        let _taken_render = TcpListener::bind((LOCALHOST, base_port + 3)).unwrap();

        let reserved = reserve(LOCALHOST, base_port, Some(base_port + 1), true).unwrap();
        // Pair 0's main is taken, pair 1's render is taken: pair 2 (or later) is used.
        assert!(reserved.port >= base_port + 4);
        assert_eq!(reserved.render.as_ref().unwrap().0, reserved.port + 1);
    }

    #[test]
    fn a_fixed_port_keeps_serving_when_only_the_render_port_is_taken() {
        let blocker = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let taken = blocker.local_addr().unwrap().port();
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let reserved = reserve(Ipv4Addr::LOCALHOST.into(), port, Some(taken), false)
            .expect("the main port is free");
        assert_eq!(reserved.port, port);
        assert!(reserved.render.is_none());
        assert!(reserved.render_error.is_some());
    }

    #[test]
    fn a_fixed_port_fails_instead_of_moving() {
        let taken = TcpListener::bind((LOCALHOST, 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(reserve(LOCALHOST, port, None, false).is_err());
    }

    #[test]
    fn copies_register_and_stale_entries_are_pruned() {
        let dir = temp_registry("register");
        let live = TcpListener::bind((LOCALHOST, 0)).unwrap();
        let live_port = live.local_addr().unwrap().port();
        let dead_port = TcpListener::bind((LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port(); // released at the end of the statement: nothing listens there now

        let dead = register_in(&dir, LOCALHOST, dead_port, None).unwrap();
        let dead_path = dead.path.clone();
        core::mem::forget(dead); // as if that copy had crashed
        assert!(dead_path.exists());

        let registration = register_in(&dir, LOCALHOST, live_port, Some(live_port + 1)).unwrap();
        assert!(!dead_path.exists(), "the crashed copy's entry is pruned");
        let entries = read_registry(&dir);
        assert_eq!(entries.len(), 1);
        assert_eq!(&entries[0].1, registration.info());
        assert!(is_reachable(registration.info()));

        drop(registration);
        assert!(
            read_registry(&dir).is_empty(),
            "the entry is removed on drop"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
