//! Several copies of a game can run at once. Each one lists itself in the registry written by
//! `bevy_remote` (see `bevy::remote::instances`); these tools list them, pick the one the
//! runtime tools talk to, and launch or stop copies for the assistant's own testing.

use serde_json::{json, Map, Value};
use std::{
    env, fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
    path::PathBuf,
    process::{Command, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::{ensure_allowed_keys, optional_string, workspace};

/// Port the runtime tools use, when one was picked with `bevy_select_instance`.
static SELECTED_PORT: Mutex<Option<u16>> = Mutex::new(None);
/// Copies started by `bevy_launch_instance`, by label: only these can be stopped.
static LAUNCHED: Mutex<Vec<Launched>> = Mutex::new(Vec::new());

const MAX_WAIT_SECONDS: u64 = 900;
const DEFAULT_WAIT_SECONDS: u64 = 120;

struct Launched {
    label: String,
    /// The `cargo run` process (its child is the game).
    cargo_pid: u32,
}

/// Same folder as `bevy_remote::instances::registry_dir`: keep the two in sync.
fn registry_dir() -> PathBuf {
    env::temp_dir().join("bevy_remote").join("instances")
}

struct Instance {
    info: Value,
    port: u16,
    pid: u64,
    label: Option<String>,
}

fn read_instances() -> Vec<Instance> {
    let Ok(entries) = fs::read_dir(registry_dir()) else {
        return Vec::new();
    };
    let mut instances: Vec<Instance> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| serde_json::from_slice::<Value>(&fs::read(p).ok()?).ok())
        .filter_map(|info| {
            let port = u16::try_from(info.get("port")?.as_u64()?).ok()?;
            let address: IpAddr = info.get("address")?.as_str()?.parse().ok()?;
            if !reachable(address, port) {
                return None;
            }
            Some(Instance {
                pid: info.get("pid").and_then(Value::as_u64).unwrap_or(0),
                label: info.get("label").and_then(Value::as_str).map(str::to_owned),
                port,
                info,
            })
        })
        .collect();
    instances.sort_by_key(|i| i.port);
    instances
}

fn reachable(address: IpAddr, port: u16) -> bool {
    let ip = match address {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_millis(200)).is_ok()
}

/// The Remote Protocol URL the runtime tools use: the selected copy, or `default_url`.
pub(crate) fn target_url(default_url: &str) -> String {
    match *SELECTED_PORT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        Some(port) => format!("http://127.0.0.1:{port}/"),
        None => default_url.to_owned(),
    }
}

fn selected_port() -> Option<u16> {
    *SELECTED_PORT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn select_port(port: Option<u16>) {
    *SELECTED_PORT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = port;
}

fn launched_labels() -> Vec<String> {
    LAUNCHED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|l| l.label.clone())
        .collect()
}

pub(crate) const TOOLS: &[&str] = &[
    "bevy_list_instances",
    "bevy_select_instance",
    "bevy_launch_instance",
    "bevy_stop_instance",
];

pub(crate) fn is_tool(name: &str) -> bool {
    TOOLS.contains(&name)
}

/// Launching and stopping run programs, so they need `BEVY_MCP_ENABLE_WRITES=true`.
pub(crate) fn is_mutating_tool(name: &str) -> bool {
    matches!(name, "bevy_launch_instance" | "bevy_stop_instance")
}

pub(crate) fn tool_definitions() -> Vec<Value> {
    let read_only = json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false });
    let selecting = json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false });
    let running = json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false });
    let label = json!({ "type": "string", "maxLength": 64, "description": "The copy's BEVY_INSTANCE_NAME." });
    vec![
        json!({
            "name": "bevy_list_instances",
            "description": "List the copies of the game running on this machine (each has its own Remote Protocol port), which one the runtime tools talk to, and which ones this server launched.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": read_only
        }),
        json!({
            "name": "bevy_select_instance",
            "description": "Choose which running copy every runtime tool (queries, live edits, physics) talks to, by port, process id or label. With no argument, go back to the default (BEVY_BRP_PORT or 15702).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
                    "pid": { "type": "integer", "minimum": 1 },
                    "label": label
                },
                "additionalProperties": false
            },
            "annotations": selecting
        }),
        json!({
            "name": "bevy_launch_instance",
            "description": "Start your own copy of the game with `cargo run` in a workspace, labelled so you can tell it from the user's. It builds into target/bevy_mcp, so it never overwrites or locks the user's build. Waits for the copy to come up (default 120 s) and selects it. The game must add RemotePlugin and RemoteHttpPlugin.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": { "type": "string", "enum": ["engine", "project"] },
                    "package": { "type": "string", "maxLength": 128 },
                    "bin": { "type": "string", "maxLength": 128 },
                    "example": { "type": "string", "maxLength": 128 },
                    "label": label,
                    "wait_seconds": { "type": "integer", "minimum": 0, "maximum": MAX_WAIT_SECONDS }
                },
                "required": ["root", "label"],
                "additionalProperties": false
            },
            "annotations": running
        }),
        json!({
            "name": "bevy_stop_instance",
            "description": "Stop a copy that bevy_launch_instance started, by label. Copies started by anyone else cannot be stopped from here.",
            "inputSchema": {
                "type": "object",
                "properties": { "label": label },
                "required": ["label"],
                "additionalProperties": false
            },
            "annotations": running
        }),
    ]
}

pub(crate) fn execute(name: &str, args: &Map<String, Value>) -> Result<Value, String> {
    match name {
        "bevy_list_instances" => {
            ensure_allowed_keys(args, &[])?;
            Ok(list())
        }
        "bevy_select_instance" => {
            ensure_allowed_keys(args, &["port", "pid", "label"])?;
            select(args)
        }
        "bevy_launch_instance" => {
            ensure_allowed_keys(
                args,
                &["root", "package", "bin", "example", "label", "wait_seconds"],
            )?;
            launch(args)
        }
        "bevy_stop_instance" => {
            ensure_allowed_keys(args, &["label"])?;
            stop(args)
        }
        _ => Err(format!("Unknown instance tool: {name}")),
    }
}

fn list() -> Value {
    let selected = selected_port();
    let launched = launched_labels();
    let instances: Vec<Value> = read_instances()
        .into_iter()
        .map(|i| {
            let mut info = i.info;
            info["selected"] = json!(selected == Some(i.port));
            info["launched_by_assistant"] =
                json!(i.label.as_ref().is_some_and(|l| launched.contains(l)));
            info
        })
        .collect();
    json!({
        "instances": instances,
        "selected_port": selected,
        "note": if selected.is_none() { "No copy selected: runtime tools use the default port (BEVY_BRP_PORT or 15702)." } else { "" },
    })
}

fn select(args: &Map<String, Value>) -> Result<Value, String> {
    let port = args.get("port").map(|v| {
        v.as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
            .ok_or_else(|| "port must be from 1 to 65535".to_owned())
    });
    let pid = args
        .get("pid")
        .map(|v| v.as_u64().ok_or_else(|| "pid must be a number".to_owned()));
    let label = optional_string(args, "label", 64)?;

    if port.is_none() && pid.is_none() && label.is_none() {
        select_port(None);
        return Ok(json!({ "selected_port": null, "note": "Back to the default port." }));
    }
    let port = port.transpose()?;
    let pid = pid.transpose()?;
    let matches: Vec<Instance> = read_instances()
        .into_iter()
        .filter(|i| port.is_none_or(|p| i.port == p))
        .filter(|i| pid.is_none_or(|p| i.pid == p))
        .filter(|i| label.is_none_or(|l| i.label.as_deref() == Some(l)))
        .collect();
    match matches.as_slice() {
        [instance] => {
            select_port(Some(instance.port));
            Ok(json!({ "selected": instance.info }))
        }
        [] => Err("No running copy matches; see bevy_list_instances".to_owned()),
        _ => Err(format!(
            "{} running copies match; add port, pid or label to pick one",
            matches.len()
        )),
    }
}

fn cargo_target_name(value: Option<&str>, name: &str) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(v)
            if !v.is_empty()
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) =>
        {
            Ok(Some(v.to_owned()))
        }
        Some(_) => Err(format!("{name} must be a Cargo target name")),
    }
}

fn launch(args: &Map<String, Value>) -> Result<Value, String> {
    let root = workspace::root(
        args.get("root")
            .and_then(Value::as_str)
            .ok_or("root must be \"engine\" or \"project\"")?,
    )?;
    let root = workspace::canonical_root(&root)?;
    let label = optional_string(args, "label", 64)?.ok_or("label is required")?;
    if label.is_empty()
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("label must use letters, digits, '-' or '_'".to_owned());
    }
    if read_instances()
        .iter()
        .any(|i| i.label.as_deref() == Some(label))
    {
        return Err(format!("A copy labelled {label} is already running"));
    }
    let package = cargo_target_name(optional_string(args, "package", 128)?, "package")?;
    let bin = cargo_target_name(optional_string(args, "bin", 128)?, "bin")?;
    let example = cargo_target_name(optional_string(args, "example", 128)?, "example")?;
    if bin.is_some() && example.is_some() {
        return Err("give bin or example, not both".to_owned());
    }
    let wait = args
        .get("wait_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_WAIT_SECONDS)
        .min(MAX_WAIT_SECONDS);

    let target_dir = root.join("target").join("bevy_mcp");
    let log_dir = target_dir.join("logs");
    fs::create_dir_all(&log_dir)
        .map_err(|e| format!("Could not create {}: {e}", log_dir.display()))?;
    let log_path = log_dir.join(format!("{label}.log"));
    let log = fs::File::create(&log_path)
        .map_err(|e| format!("Could not create {}: {e}", log_path.display()))?;
    let log_err = log.try_clone().map_err(|e| e.to_string())?;

    let mut command = Command::new("cargo");
    command
        .arg("run")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", &target_dir)
        .env("BEVY_INSTANCE_NAME", label)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err);
    if let Some(package) = &package {
        command.args(["-p", package]);
    }
    if let Some(bin) = &bin {
        command.args(["--bin", bin]);
    }
    if let Some(example) = &example {
        command.args(["--example", example]);
    }
    let child = command
        .spawn()
        .map_err(|e| format!("Could not run Cargo: {e}"))?;
    LAUNCHED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(Launched {
            label: label.to_owned(),
            cargo_pid: child.id(),
        });

    let started = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let deadline = Instant::now() + Duration::from_secs(wait);
    loop {
        if let Some(instance) = read_instances().into_iter().find(|i| {
            i.label.as_deref() == Some(label)
                && i.info
                    .get("started_unix")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    + 5
                    >= started
        }) {
            select_port(Some(instance.port));
            return Ok(json!({
                "launched": instance.info,
                "selected": true,
                "log": log_path.display().to_string(),
            }));
        }
        if Instant::now() >= deadline {
            return Ok(json!({
                "launched": false,
                "label": label,
                "log": log_path.display().to_string(),
                "note": "Still building or starting (or the game has no RemoteHttpPlugin). Check the log, then bevy_list_instances; bevy_select_instance picks it once it is up.",
            }));
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn stop(args: &Map<String, Value>) -> Result<Value, String> {
    let label = optional_string(args, "label", 64)?.ok_or("label is required")?;
    let mut launched = LAUNCHED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(index) = launched.iter().position(|l| l.label == label) else {
        return Err(format!(
            "No copy labelled {label} was launched by this server; copies started by someone else cannot be stopped from here"
        ));
    };
    // Stop the game itself (cargo's child), then cargo.
    let mut pids: Vec<u64> = read_instances()
        .into_iter()
        .filter(|i| i.label.as_deref() == Some(label))
        .map(|i| i.pid)
        .collect();
    pids.push(u64::from(launched[index].cargo_pid));
    for pid in &pids {
        kill(*pid);
    }
    let port = read_instances()
        .into_iter()
        .find(|i| i.label.as_deref() == Some(label))
        .map(|i| i.port);
    if selected_port().is_some() && selected_port() == port {
        select_port(None);
    }
    launched.remove(index);
    Ok(json!({ "stopped": label, "pids": pids }))
}

fn kill(pid: u64) {
    let pid = pid.to_string();
    let _ = if cfg!(windows) {
        Command::new("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .output()
    } else {
        Command::new("kill").arg(&pid).output()
    };
}

/// Builds the registry path for tests.
#[cfg(test)]
fn write_entry(dir: &std::path::Path, port: u16, label: &str) -> PathBuf {
    let path = dir.join(format!("test-{port}.json"));
    fs::write(
        &path,
        serde_json::to_vec(&json!({
            "pid": 4_000_000_000u64 + u64::from(port), "address": "127.0.0.1", "port": port,
            "render_port": null, "name": "game", "label": label, "started_unix": 0
        }))
        .unwrap(),
    )
    .unwrap();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn lists_live_copies_and_selects_one_by_label() {
        let dir = registry_dir();
        fs::create_dir_all(&dir).unwrap();
        let a = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let b = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let dead = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let (pa, pb) = (
            a.local_addr().unwrap().port(),
            b.local_addr().unwrap().port(),
        );
        let files = [
            write_entry(&dir, pa, "mcp-test-player"),
            write_entry(&dir, pb, "mcp-test-ai"),
            write_entry(&dir, dead, "mcp-test-crashed"),
        ];

        let listed = list();
        let labels: Vec<&str> = listed["instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["label"].as_str())
            .collect();
        assert!(labels.contains(&"mcp-test-player") && labels.contains(&"mcp-test-ai"));
        assert!(
            !labels.contains(&"mcp-test-crashed"),
            "copies that do not answer are hidden"
        );

        select(&args(json!({ "label": "mcp-test-ai" }))).unwrap();
        assert_eq!(
            target_url("http://127.0.0.1:15702/"),
            format!("http://127.0.0.1:{pb}/")
        );
        assert!(select(&args(json!({ "label": "mcp-test-crashed" }))).is_err());
        select(&args(json!({}))).unwrap();
        assert_eq!(
            target_url("http://127.0.0.1:15702/"),
            "http://127.0.0.1:15702/"
        );

        for f in files {
            let _ = fs::remove_file(f);
        }
    }

    #[test]
    fn launch_validates_before_running_anything() {
        assert!(launch(&args(json!({ "root": "engine", "label": "bad label!" }))).is_err());
        assert!(launch(&args(
            json!({ "root": "engine", "label": "x", "bin": "a", "example": "b" })
        ))
        .is_err());
        assert!(launch(&args(
            json!({ "root": "engine", "label": "x", "package": "../evil" })
        ))
        .is_err());
    }

    #[test]
    fn only_launched_copies_can_be_stopped() {
        let error = stop(&args(json!({ "label": "someone-elses-game" }))).unwrap_err();
        assert!(error.contains("cannot be stopped"));
    }
}
