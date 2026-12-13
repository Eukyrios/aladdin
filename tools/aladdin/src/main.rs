//! `aladdin`: the Aladdin engine's command-line tool.
//!
//! ```text
//! aladdin new <folder>          create a game project
//! aladdin run [cargo args]      build and play the project here
//! aladdin build [cargo args]    build it without playing
//! aladdin prepare               compile the engine once, for every project
//! aladdin rust-version          the Rust version games build with
//! ```
//!
//! Every project builds into one shared folder with the same Rust version and
//! settings, so the engine compiled once (by `aladdin prepare`, which the
//! installer runs) is reused, and a new project compiles only its own code.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool reports on the terminal"
)]

extern crate alloc;

use alloc::sync::Arc;
use std::{
    collections::{HashMap, HashSet},
    env,
    fmt::Write as _,
    fs,
    io::{BufRead, BufReader, Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// The Rust version every Aladdin game builds with. Projects share the
/// compiled engine only when they share the compiler that built it.
const RUST_VERSION: &str = "1.100.1";

/// Memory one compiler process may take building the engine: Bevy's largest
/// crates, optimised, peak near it. Most need far less.
const MEMORY_PER_JOB: u64 = 2 * 1024 * 1024 * 1024;
/// Memory left to everything else while a build runs.
const MEMORY_RESERVE: u64 = 2 * 1024 * 1024 * 1024;

/// The project `aladdin prepare` builds the engine through.
const WARMUP_NAME: &str = "aladdin-warmup";

const USAGE: &str = "\
Aladdin, a Rust game engine

Usage:
  aladdin new <folder>         create a game project (a platformer to start from)
  aladdin run [cargo args]     build and play the project in this folder
  aladdin build [cargo args]   build it without playing
  aladdin prepare              compile the engine once, for every project
  aladdin rust-version         the Rust version Aladdin games build with
";

const TEMPLATE_CARGO: &str = include_str!("../template/Cargo.toml");
const TEMPLATE_CONFIG: &str = include_str!("../template/config.toml");
const TEMPLATE_TOOLCHAIN: &str = include_str!("../template/rust-toolchain.toml");
const TEMPLATE_GITIGNORE: &str = include_str!("../template/gitignore");
const TEMPLATE_MAIN: &str = include_str!("../template/main.rs");
const TEMPLATE_PLATFORMER: &str = include_str!("../template/platformer.rs");
const TEMPLATE_LEVEL: &str = include_str!("../template/level.rs");

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    let result = match args.first().map(String::as_str) {
        Some("new") => new(rest),
        Some("run") => cargo("run", rest),
        Some("build") => cargo("build", rest),
        Some("prepare") => prepare(rest),
        Some("rust-version") => {
            println!("{RUST_VERSION}");
            Ok(ExitCode::SUCCESS)
        }
        Some("--version" | "-V") => {
            println!("aladdin {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        Some("help" | "--help" | "-h") | None => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    result.unwrap_or_else(|error| {
        eprintln!("error: {error}");
        ExitCode::FAILURE
    })
}

// --- Where things are ---------------------------------------------------

/// The engine: `ALADDIN_ENGINE` when set, else the source tree this program
/// sits in (an installed Aladdin keeps it in `<install>\engine\bin`).
fn engine_root() -> Result<PathBuf, String> {
    if let Some(engine) = env::var_os("ALADDIN_ENGINE").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(engine));
    }
    let exe = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|error| format!("cannot locate this program: {error}"))?;
    exe.ancestors()
        .skip(1)
        .find(|dir| is_engine(dir))
        .map(simplified)
        .ok_or_else(|| {
            "cannot find the Aladdin engine around this program; set ALADDIN_ENGINE to its folder"
                .to_string()
        })
}

/// Whether `dir` is the root of the engine's source.
fn is_engine(dir: &Path) -> bool {
    dir.join("crates/bevy_internal/Cargo.toml").is_file() && dir.join("Cargo.toml").is_file()
}

/// `path` without Windows' `\\?\` prefix, which `canonicalize` adds and
/// manifests should not carry.
fn simplified(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// Aladdin's per-user data folder: `%LOCALAPPDATA%\Aladdin` on Windows.
fn data_dir() -> Result<PathBuf, String> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    };
    base.map(|base| base.join("Aladdin"))
        .ok_or_else(|| "no per-user data folder (LOCALAPPDATA or HOME is not set)".to_string())
}

/// The build folder every project shares.
fn shared_target() -> Result<PathBuf, String> {
    Ok(data_dir()?.join("target"))
}

// --- Creating a project -------------------------------------------------

fn new(args: &[String]) -> Result<ExitCode, String> {
    let [folder] = args else {
        return Err("usage: aladdin new <folder>".to_string());
    };
    let dest = PathBuf::from(folder);
    let name = dest
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .ok_or_else(|| format!("`{folder}` does not name a folder"))?;
    write_project(&dest, &name, &engine_root()?, &shared_target()?)?;
    println!("Created {name} in {}.", dest.display());
    println!();
    println!("  cd {folder}");
    println!("  aladdin run");
    println!();
    println!("A / D or the arrow keys run, Space jumps.");
    Ok(ExitCode::SUCCESS)
}

/// Whether `name` can be a cargo package: letters, digits, `-` and `_`,
/// starting with a letter.
fn valid_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Write a new project into `dest`, which must not exist or be empty.
fn write_project(dest: &Path, name: &str, engine: &Path, target: &Path) -> Result<(), String> {
    if !valid_name(name) {
        return Err(format!(
            "`{name}` cannot be a project name: use letters, digits, `-` and `_`, starting with a letter"
        ));
    }
    if fs::read_dir(dest).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(format!(
            "{} already exists and is not empty",
            dest.display()
        ));
    }
    let fill = |template: &str| {
        template
            .replace("{{name}}", name)
            .replace("{{engine}}", &engine.display().to_string())
            .replace("{{target}}", &target.display().to_string())
            .replace("{{rust}}", RUST_VERSION)
    };
    let files = [
        ("Cargo.toml", fill(TEMPLATE_CARGO)),
        (".cargo/config.toml", fill(TEMPLATE_CONFIG)),
        ("rust-toolchain.toml", fill(TEMPLATE_TOOLCHAIN)),
        (".gitignore", TEMPLATE_GITIGNORE.to_string()),
        ("src/main.rs", fill(TEMPLATE_MAIN)),
        ("src/platformer.rs", TEMPLATE_PLATFORMER.to_string()),
        ("src/level.rs", TEMPLATE_LEVEL.to_string()),
    ];
    for (path, contents) in files {
        let path = dest.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        fs::write(&path, contents).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

// --- Building -----------------------------------------------------------

/// How many crates compile at once: as many as the free memory holds, never
/// more than the cores, and never above a `CARGO_BUILD_JOBS` already set.
fn jobs() -> (usize, u64) {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    let available = system.available_memory();
    let ambient = env::var("CARGO_BUILD_JOBS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|&jobs| jobs > 0);
    (jobs_for(cores, available, ambient), available)
}

fn jobs_for(cores: usize, available: u64, ambient: Option<usize>) -> usize {
    let by_memory = match available {
        // Unknown: leave it to the cores.
        0 => cores,
        bytes => usize::try_from(bytes.saturating_sub(MEMORY_RESERVE) / MEMORY_PER_JOB)
            .unwrap_or(usize::MAX),
    };
    ambient
        .unwrap_or(usize::MAX)
        .min(cores)
        .min(by_memory)
        .max(1)
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

/// `cargo <command> <args>` with the memory-aware job count.
fn cargo(command: &str, args: &[String]) -> Result<ExitCode, String> {
    let (jobs, available) = jobs();
    eprintln!(
        "aladdin: {jobs} compile jobs ({} of memory free)",
        gigabytes(available)
    );
    let status = Command::new("cargo")
        .arg(command)
        .args(args)
        .env("CARGO_BUILD_JOBS", jobs.to_string())
        .status()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    Ok(status
        .code()
        .and_then(|code| u8::try_from(code).ok())
        .map_or(ExitCode::FAILURE, ExitCode::from))
}

// --- The one-time engine build -----------------------------------------

fn prepare(args: &[String]) -> Result<ExitCode, String> {
    let progress = match args {
        [] => None,
        [flag, file] if flag == "--progress" => Some(PathBuf::from(file)),
        _ => return Err("usage: aladdin prepare [--progress <file>]".to_string()),
    };
    let engine = engine_root()?;
    let data = data_dir()?;
    let project = data.join("warmup").join(WARMUP_NAME);
    // A warm-up project from another install points at that engine.
    if project.exists() && !points_at(&project, &engine) {
        fs::remove_dir_all(&project).map_err(|error| format!("{}: {error}", project.display()))?;
    }
    if !project.join("Cargo.toml").is_file() {
        write_project(&project, WARMUP_NAME, &engine, &shared_target()?)?;
    }
    match progress {
        // In a terminal, cargo's own progress bar says how far it is.
        None => {
            eprintln!("Compiling the Aladdin engine once; every project reuses it afterwards.");
            let code = in_dir(&project, || cargo("build", &[]))?;
            Ok(code)
        }
        Some(file) => Ok(prepare_reporting(&project, &data, &file)),
    }
}

/// Run `body` with `dir` as the working folder.
fn in_dir<T>(dir: &Path, body: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let previous = env::current_dir().map_err(|error| error.to_string())?;
    env::set_current_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let result = body();
    let _ = env::set_current_dir(previous);
    result
}

/// Whether the project's manifest names `engine`.
fn points_at(project: &Path, engine: &Path) -> bool {
    fs::read_to_string(project.join("Cargo.toml"))
        .is_ok_and(|manifest| manifest.contains(&format!("'{}'", engine.display())))
}

/// What the progress file says. Rewritten whole on every change as
/// `key=value` lines, so a reader never sees half of it.
#[derive(Default)]
struct Progress {
    state: &'static str,
    done: u32,
    total: u32,
    exact: bool,
    current: String,
    message: String,
}

impl Progress {
    fn render(&self, elapsed: Duration) -> String {
        let mut text = String::new();
        let _ = writeln!(text, "state={}", self.state);
        let _ = writeln!(text, "done={}", self.done);
        let _ = writeln!(text, "total={}", self.total);
        let _ = writeln!(text, "exact={}", u8::from(self.exact));
        let _ = writeln!(text, "crate={}", self.current);
        let _ = writeln!(text, "elapsed={}", elapsed.as_secs());
        let _ = writeln!(text, "message={}", self.message.replace(['\r', '\n'], " "));
        text
    }

    fn write(&self, file: &Path, started: Instant) {
        let partial = with_suffix(file, ".partial");
        if fs::write(&partial, self.render(started.elapsed())).is_ok() {
            let _ = fs::rename(&partial, file);
        }
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The engine build for the installer: progress in `file`, the build output
/// in `<file>.log`, and stopped by creating `<file>.stop`.
fn prepare_reporting(project: &Path, data: &Path, file: &Path) -> ExitCode {
    let started = Instant::now();
    let mut progress = Progress {
        state: "building",
        ..Progress::default()
    };
    let count_file = data.join("engine-units");
    match fs::read_to_string(&count_file)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
    {
        Some(count) => {
            progress.total = count;
            progress.exact = true;
        }
        None => progress.total = estimate_units(project, WARMUP_NAME).unwrap_or(0),
    }
    progress.write(file, started);

    let outcome = run_reporting(project, file, &mut progress, started);
    match outcome {
        Ok(()) => {
            let _ = fs::write(&count_file, progress.done.to_string());
            let seconds = started.elapsed().as_secs();
            progress.state = "done";
            progress.message = format!(
                "The engine is ready ({}m {:02}s).",
                seconds / 60,
                seconds % 60
            );
        }
        Err(Stop::Stopped) => {
            progress.state = "stopped";
            progress.message = "Stopped. Run it again to continue where it stopped.".to_string();
        }
        Err(Stop::Failed(message)) => {
            progress.state = "failed";
            progress.message = message;
        }
    }
    progress.write(file, started);
    if progress.state == "done" {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

enum Stop {
    Stopped,
    Failed(String),
}

fn run_reporting(
    project: &Path,
    file: &Path,
    progress: &mut Progress,
    started: Instant,
) -> Result<(), Stop> {
    let log_path = with_suffix(file, ".log");
    let stop_path = with_suffix(file, ".stop");
    let _ = fs::remove_file(&stop_path);
    let (jobs, available) = jobs();
    let mut log = fs::File::create(&log_path).ok();
    if let Some(log) = &mut log {
        let _ = writeln!(
            log,
            "{jobs} compile jobs ({} of memory free)",
            gigabytes(available)
        );
    }

    let mut child = Command::new("cargo")
        .args(["build", "--message-format", "json-render-diagnostics"])
        .current_dir(project)
        .env("CARGO_BUILD_JOBS", jobs.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Stop::Failed(format!("cannot run cargo: {error}")))?;

    // Cargo's own messages and rendered errors, kept for the log.
    let mut stderr = child.stderr.take().expect("piped stderr");
    let stderr_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if stop_path.exists() {
                    stop.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        });
    }

    let stdout = child.stdout.take().expect("piped stdout");
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            break;
        }
        if let Some((name, fresh)) = compiled_unit(&line) {
            progress.done += 1;
            if !fresh {
                progress.current = name;
            }
            if progress.done > progress.total {
                progress.total = 0;
            }
            progress.write(file, started);
        }
    }
    let status = child.wait();
    let stopped = stop.swap(true, Ordering::Relaxed);
    let stderr = stderr_thread.join().unwrap_or_default();
    if let Some(log) = &mut log {
        let _ = log.write_all(stderr.as_bytes());
    }
    if stopped && !status.as_ref().is_ok_and(std::process::ExitStatus::success) {
        return Err(Stop::Stopped);
    }
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(Stop::Failed(last_error(&stderr))),
        Err(error) => Err(Stop::Failed(format!("cargo did not finish: {error}"))),
    }
}

/// The crate a `compiler-artifact` message reports, and whether it was
/// already compiled.
fn compiled_unit(line: &str) -> Option<(String, bool)> {
    let message: serde_json::Value = serde_json::from_str(line).ok()?;
    if message.get("reason")?.as_str()? != "compiler-artifact" {
        return None;
    }
    let name = message.get("target")?.get("name")?.as_str()?.to_string();
    let fresh = message.get("fresh").and_then(serde_json::Value::as_bool) == Some(true);
    Some((name, fresh))
}

/// The first error line cargo printed, for a one-line failure message.
fn last_error(stderr: &str) -> String {
    stderr
        .lines()
        .find(|line| line.trim_start().starts_with("error"))
        .map_or_else(
            || "the engine build failed; see the log".to_string(),
            |line| format!("the engine build failed: {}", line.trim()),
        )
}

/// Estimate a first build's compile units from the resolved dependency graph
/// for this machine, the way the bar fills before a build has a real count.
fn estimate_units(project: &Path, package: &str) -> Option<u32> {
    let version = Command::new("rustc")
        .arg("-vV")
        .current_dir(project)
        .output()
        .ok()?;
    let host = String::from_utf8_lossy(&version.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_string))?;
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--filter-platform",
            &host,
        ])
        .current_dir(project)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    count_units(&serde_json::from_slice(&output.stdout).ok()?, package)
}

/// One unit per library a package depends on (normal and build dependencies,
/// transitively), one per build script, and the package's own library and
/// binaries.
fn count_units(metadata: &serde_json::Value, package: &str) -> Option<u32> {
    let packages: HashMap<&str, &serde_json::Value> = metadata
        .get("packages")?
        .as_array()?
        .iter()
        .filter_map(|package| Some((package.get("id")?.as_str()?, package)))
        .collect();
    let root = metadata
        .get("workspace_members")?
        .as_array()?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .find(|id| {
            packages
                .get(id)
                .and_then(|package| package.get("name"))
                .and_then(serde_json::Value::as_str)
                == Some(package)
        })?;
    let nodes: HashMap<&str, &serde_json::Value> = metadata
        .get("resolve")?
        .get("nodes")?
        .as_array()?
        .iter()
        .filter_map(|node| Some((node.get("id")?.as_str()?, node)))
        .collect();

    let mut seen = HashSet::from([root]);
    let mut queue = vec![root];
    while let Some(id) = queue.pop() {
        let deps = nodes
            .get(id)
            .and_then(|node| node.get("deps"))
            .and_then(serde_json::Value::as_array);
        for dep in deps.into_iter().flatten() {
            let built = dep
                .get("dep_kinds")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|kinds| {
                    kinds.iter().any(|kind| {
                        matches!(
                            kind.get("kind").and_then(serde_json::Value::as_str),
                            None | Some("build")
                        )
                    })
                });
            if let Some(dep_id) = dep.get("pkg").and_then(serde_json::Value::as_str)
                && built
                && seen.insert(dep_id)
            {
                queue.push(dep_id);
            }
        }
    }

    let units: usize = seen
        .iter()
        .filter_map(|id| packages.get(id))
        .map(|package| {
            let kinds: Vec<&str> = package
                .get("targets")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .flat_map(|target| {
                    target
                        .get("kind")
                        .and_then(serde_json::Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(serde_json::Value::as_str)
                })
                .collect();
            let library = kinds.iter().any(|kind| {
                matches!(
                    *kind,
                    "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" | "proc-macro"
                )
            });
            let build_script = kinds.contains(&"custom-build");
            let binaries = if package.get("id").and_then(serde_json::Value::as_str) == Some(root) {
                kinds.iter().filter(|kind| **kind == "bin").count()
            } else {
                0
            };
            usize::from(library) + usize::from(build_script) + binaries
        })
        .sum();
    u32::try_from(units).ok().filter(|&units| units > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn free_memory_sets_the_job_count() {
        assert_eq!(jobs_for(20, 10 * GIB, None), 4);
        assert_eq!(jobs_for(20, 64 * GIB, None), 20);
        assert_eq!(jobs_for(20, GIB, None), 1);
        assert_eq!(jobs_for(20, 64 * GIB, Some(3)), 3);
        assert_eq!(jobs_for(8, 0, None), 8);
    }

    #[test]
    fn a_new_project_points_at_the_engine_and_the_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("space-game");
        let engine = Path::new("/opt/aladdin/engine");
        let target = Path::new("/home/me/.local/share/Aladdin/target");
        write_project(&dest, "space-game", engine, target).unwrap();

        let manifest = fs::read_to_string(dest.join("Cargo.toml")).unwrap();
        assert!(manifest.contains("name = \"space-game\""));
        assert!(manifest
            .contains("bevy = { path = '/opt/aladdin/engine', features = [\"bevy_remote\"] }"));
        let config = fs::read_to_string(dest.join(".cargo/config.toml")).unwrap();
        assert!(config.contains("target-dir = '/home/me/.local/share/Aladdin/target'"));
        let toolchain = fs::read_to_string(dest.join("rust-toolchain.toml")).unwrap();
        assert!(toolchain.contains(&format!("channel = \"{RUST_VERSION}\"")));
        for file in [
            "src/main.rs",
            "src/platformer.rs",
            "src/level.rs",
            ".gitignore",
        ] {
            assert!(dest.join(file).is_file(), "{file}");
        }
        assert!(points_at(&dest, engine));
        assert!(!points_at(&dest, Path::new("/opt/aladdin")));

        // Not over an existing project, and not with a name cargo refuses.
        assert!(write_project(&dest, "space-game", engine, target).is_err());
        assert!(write_project(&dir.path().join("x"), "9lives", engine, target).is_err());
        assert!(write_project(&dir.path().join("y"), "my game", engine, target).is_err());
    }

    #[test]
    fn windows_paths_stay_literal_in_the_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("game");
        let engine = Path::new(r"C:\Users\Ali\AppData\Local\Programs\Aladdin\engine");
        write_project(&dest, "game", engine, Path::new(r"C:\t")).unwrap();
        let manifest = fs::read_to_string(dest.join("Cargo.toml")).unwrap();
        assert!(manifest.contains(r"path = 'C:\Users\Ali\AppData\Local\Programs\Aladdin\engine'"));
    }

    #[test]
    fn compiler_artifacts_are_counted() {
        let line = r#"{"reason":"compiler-artifact","target":{"name":"bevy_ecs"},"fresh":false}"#;
        assert_eq!(compiled_unit(line), Some(("bevy_ecs".to_string(), false)));
        assert_eq!(
            compiled_unit(r#"{"reason":"build-finished","success":true}"#),
            None
        );
        assert_eq!(compiled_unit("Compiling foo"), None);
    }

    #[test]
    fn progress_is_plain_key_value_lines() {
        let progress = Progress {
            state: "building",
            done: 312,
            total: 523,
            exact: false,
            current: "bevy_render".to_string(),
            message: "two\nlines".to_string(),
        };
        assert_eq!(
            progress.render(Duration::from_secs(485)),
            "state=building\ndone=312\ntotal=523\nexact=0\ncrate=bevy_render\nelapsed=485\n\
             message=two lines\n"
        );
    }

    #[test]
    fn units_are_counted_from_the_dependency_graph() {
        let metadata = serde_json::json!({
            "workspace_members": ["game"],
            "packages": [
                {"id": "game", "name": "my-game", "targets": [{"kind": ["bin"]}]},
                {"id": "bevy", "name": "bevy", "targets": [{"kind": ["lib"]}]},
                {"id": "sys", "name": "sys", "targets": [{"kind": ["lib"]}, {"kind": ["custom-build"]}]},
                {"id": "cc", "name": "cc", "targets": [{"kind": ["lib"]}]},
                {"id": "dev", "name": "dev", "targets": [{"kind": ["lib"]}]}
            ],
            "resolve": {"nodes": [
                {"id": "game", "deps": [
                    {"pkg": "bevy", "dep_kinds": [{"kind": null}]},
                    {"pkg": "dev", "dep_kinds": [{"kind": "dev"}]}
                ]},
                {"id": "bevy", "deps": [{"pkg": "sys", "dep_kinds": [{"kind": null}]}]},
                {"id": "sys", "deps": [{"pkg": "cc", "dep_kinds": [{"kind": "build"}]}]},
                {"id": "cc", "deps": []},
                {"id": "dev", "deps": []}
            ]}
        });
        // game bin, bevy, sys + build script, cc; not the dev-dependency.
        assert_eq!(count_units(&metadata, "my-game"), Some(5));
    }
}
