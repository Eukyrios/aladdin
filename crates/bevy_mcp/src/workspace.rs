use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
    process::Command,
};

const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_DIRECTORY_ENTRIES: usize = 200;

pub(super) fn root(root: &str) -> Result<PathBuf, String> {
    let (variable, fallback) = match root {
        "engine" => (
            "BEVY_ENGINE_ROOT",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".."),
        ),
        "project" => (
            "BEVY_PROJECT_ROOT",
            std::env::current_dir().map_err(|e| e.to_string())?,
        ),
        _ => return Err("root must be either 'engine' or 'project'".to_owned()),
    };

    let path = std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or(fallback);
    let path = path
        .canonicalize()
        .map_err(|error| format!("Could not resolve {root} workspace root: {error}"))?;
    if !path.is_dir() {
        return Err(format!("{root} workspace root is not a directory"));
    }
    Ok(path)
}

pub(super) fn list_files(root: &Path, relative: Option<&str>) -> Result<Value, String> {
    let root = canonical_root(root)?;
    let directory = match relative {
        Some(path) if !path.is_empty() => {
            let relative = safe_relative_path(path)?;
            canonical_inside(&root, &root.join(relative))?
        }
        _ => root.clone(),
    };
    if !directory.is_dir() {
        return Err("The requested path is not a directory".to_owned());
    }

    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in fs::read_dir(&directory).map_err(|error| error.to_string())? {
        if entries.len() == MAX_DIRECTORY_ENTRIES {
            truncated = true;
            break;
        }
        let entry = entry.map_err(|error| error.to_string())?;
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        let kind = if file_type.is_dir() {
            "directory"
        } else if file_type.is_file() {
            "file"
        } else if file_type.is_symlink() {
            "symlink"
        } else {
            "other"
        };
        entries.push(json!({
            "name": entry.file_name().to_string_lossy(),
            "kind": kind
        }));
    }
    entries.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));

    Ok(json!({
        "path": relative.unwrap_or(""),
        "entries": entries,
        "truncated": truncated
    }))
}

pub(super) fn read_file(root: &Path, relative: &str) -> Result<Value, String> {
    let root = canonical_root(root)?;
    let path = existing_file(&root, relative)?;
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(format!(
            "Files larger than {MAX_FILE_BYTES} bytes cannot be read"
        ));
    }
    let content =
        fs::read_to_string(&path).map_err(|error| format!("Could not read UTF-8 file: {error}"))?;
    Ok(json!({
        "path": relative,
        "content": content
    }))
}

pub(super) fn create_file(root: &Path, relative: &str, content: &str) -> Result<Value, String> {
    let root = canonical_root(root)?;
    check_content_size(content)?;
    let relative_path = safe_relative_path(relative)?;
    let file_name = relative_path
        .file_name()
        .ok_or_else(|| "path must identify a file".to_owned())?;
    let parent = relative_path.parent().unwrap_or_else(|| Path::new(""));
    let parent = canonical_inside(&root, &root.join(parent))?;
    if !parent.is_dir() {
        return Err("The parent path is not a directory".to_owned());
    }

    let path = parent.join(file_name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| format!("Could not create file: {error}"))?;
    file.write_all(content.as_bytes())
        .map_err(|error| format!("Could not write new file: {error}"))?;
    file.sync_all()
        .map_err(|error| format!("Could not flush new file: {error}"))?;
    Ok(json!({
        "path": relative,
        "bytes_written": content.len()
    }))
}

pub(super) fn edit_file(
    root: &Path,
    relative: &str,
    old_text: &str,
    new_text: &str,
) -> Result<Value, String> {
    if old_text.is_empty() {
        return Err("old_text must not be empty".to_owned());
    }
    check_content_size(new_text)?;
    let root = canonical_root(root)?;
    let path = existing_file(&root, relative)?;
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(format!(
            "Files larger than {MAX_FILE_BYTES} bytes cannot be edited"
        ));
    }
    let mut content =
        fs::read_to_string(&path).map_err(|error| format!("Could not read UTF-8 file: {error}"))?;
    let mut matches = content.match_indices(old_text);
    let Some((start, _)) = matches.next() else {
        return Err("old_text was not found; no changes were made".to_owned());
    };
    if matches.next().is_some() {
        return Err("old_text must match exactly once; no changes were made".to_owned());
    }
    let end = start + old_text.len();
    if content.len() - old_text.len() + new_text.len() > MAX_FILE_BYTES {
        return Err(format!("Edited files cannot exceed {MAX_FILE_BYTES} bytes"));
    }
    content.replace_range(start..end, new_text);
    fs::write(&path, content.as_bytes())
        .map_err(|error| format!("Could not write edited file: {error}"))?;
    Ok(json!({
        "path": relative,
        "bytes_written": content.len()
    }))
}

pub(super) fn run_cargo(
    root: &Path,
    operation: &str,
    package: Option<&str>,
) -> Result<Value, String> {
    if !matches!(operation, "check" | "build" | "test") {
        return Err("Only Cargo check, build, and test are supported".to_owned());
    }
    if let Some(package) = package
        && (package.is_empty()
            || package.len() > 128
            || !package
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')))
    {
        return Err("package must be a Cargo package name".to_owned());
    }

    let root = canonical_root(root)?;
    let manifest = root.join("Cargo.toml");
    if !manifest.is_file() {
        return Err("The selected workspace has no Cargo.toml".to_owned());
    }

    let mut command = Command::new("cargo");
    command
        .arg(operation)
        .arg("--manifest-path")
        .arg(&manifest)
        .current_dir(&root);
    if let Some(package) = package {
        command.args(["-p", package]);
    }
    let output = command
        .output()
        .map_err(|error| format!("Could not run Cargo: {error}"))?;
    Ok(json!({
        "command": format!("cargo {operation}{}", package.map_or(String::new(), |package| format!(" -p {package}"))),
        "success": output.status.success(),
        "exit_code": output.status.code(),
        "stdout": String::from_utf8_lossy(&output.stdout),
        "stderr": String::from_utf8_lossy(&output.stderr)
    }))
}

pub(crate) fn canonical_root(root: &Path) -> Result<PathBuf, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("Could not resolve workspace root: {error}"))?;
    if !root.is_dir() {
        return Err("Workspace root is not a directory".to_owned());
    }
    Ok(root)
}

fn existing_file(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = safe_relative_path(relative)?;
    let path = canonical_inside(root, &root.join(relative))?;
    if !path.is_file() {
        return Err("The requested path is not a file".to_owned());
    }
    Ok(path)
}

fn canonical_inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("Could not resolve workspace path: {error}"))?;
    if !path.starts_with(root) {
        return Err("The requested path resolves outside the selected workspace".to_owned());
    }
    Ok(path)
}

fn safe_relative_path(path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path
            .to_string_lossy()
            .split(['/', '\\'])
            .any(|segment| matches!(segment, "." | ".."))
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(
            "path must be a non-empty relative path without '.' or '..' segments".to_owned(),
        );
    }
    Ok(path.to_path_buf())
}

fn check_content_size(content: &str) -> Result<(), String> {
    if content.len() > MAX_FILE_BYTES {
        return Err(format!("File content cannot exceed {MAX_FILE_BYTES} bytes"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("bevy-mcp-workspace-{}-{nonce}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn file_tools_stay_relative_and_edits_require_a_unique_match() {
        let directory = TestDirectory::new();
        let root = &directory.0;
        assert!(safe_relative_path("../outside").is_err());
        assert!(safe_relative_path(r"..\outside").is_err());
        assert!(safe_relative_path("folder/./file.rs").is_err());
        assert!(safe_relative_path(r"folder\.\file.rs").is_err());

        create_file(root, "app.rs", "let value = 1;\nlet value = 3;\n").unwrap();
        assert!(create_file(root, "app.rs", "overwrite").is_err());
        edit_file(root, "app.rs", "value = 1", "value = 2").unwrap();
        assert!(edit_file(root, "app.rs", "let", "const").is_err());
        assert_eq!(
            read_file(root, "app.rs").unwrap()["content"],
            "let value = 2;\nlet value = 3;\n"
        );
        assert!(read_file(root, "../outside").is_err());
    }
}
