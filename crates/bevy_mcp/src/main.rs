//! An MCP server for inspecting and controlling a local Bevy app and its workspaces.

mod instances;
mod physics;
mod workspace;

use serde_json::{json, Value};
use std::{
    env,
    io::{self, BufRead, Write},
};

const LATEST_PROTOCOL_VERSION: &str = "2025-11-25";
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    "2024-11-05",
    "2025-03-26",
    "2025-06-18",
    LATEST_PROTOCOL_VERSION,
];
const DEFAULT_BRP_PORT: u16 = 15702;
const MAX_TYPE_PATHS: usize = 32;
const MAX_TYPE_PATH_LENGTH: usize = 256;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_RESULT_BYTES: usize = 64 * 1024;
const MAX_REQUEST_BYTES: usize = 512 * 1024;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let brp_url = brp_url()?;
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();

    for line in stdin.lock().lines() {
        let line = line?;
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(message) => handle_message(message, &brp_url),
            Err(_) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": "Parse error" }
            })),
        };

        if let Some(response) = response {
            serde_json::to_writer(&mut stdout, &response)?;
            stdout.write_all(b"\n")?;
            stdout.flush()?;
        }
    }

    Ok(())
}

fn brp_url() -> Result<String, Box<dyn std::error::Error>> {
    let port = match env::var("BEVY_BRP_PORT") {
        Ok(value) => {
            let port = value.parse::<u16>()?;
            if port == 0 {
                return Err("BEVY_BRP_PORT must be between 1 and 65535".into());
            }
            port
        }
        Err(env::VarError::NotPresent) => DEFAULT_BRP_PORT,
        Err(error) => return Err(error.into()),
    };

    Ok(format!("http://127.0.0.1:{port}/"))
}

fn handle_message(message: Value, brp_url: &str) -> Option<Value> {
    let id = message.get("id").cloned();
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return Some(rpc_error(id.unwrap_or_default(), -32600, "Invalid Request"));
    };

    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(rpc_error(id.unwrap_or_default(), -32600, "Invalid Request"));
    }

    let id = id?;
    let null_params = Value::Null;
    let params = message.get("params").unwrap_or(&null_params);
    match method {
        "initialize" => initialize(id, params),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tool_definitions() }
        })),
        "tools/call" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": call_tool(params, brp_url)
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        })),
        _ => Some(rpc_error(id, -32601, "Method not found")),
    }
}

fn initialize(id: Value, params: &Value) -> Option<Value> {
    let Some(requested_version) = params.get("protocolVersion").and_then(Value::as_str) else {
        return Some(rpc_error(id, -32602, "Missing protocolVersion"));
    };
    let protocol_version = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested_version) {
        requested_version
    } else {
        LATEST_PROTOCOL_VERSION
    };

    Some(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "protocolVersion": protocol_version,
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "bevy-mcp",
                "version": env!("CARGO_PKG_VERSION"),
                "description": "Runtime and workspace tools for a local Bevy app"
            }
        }
    }))
}

fn tool_definitions() -> Value {
    let read_only = json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false
    });
    let destructive = json!({
        "readOnlyHint": false,
        "destructiveHint": true,
        "idempotentHint": false,
        "openWorldHint": false
    });
    let command = json!({
        "readOnlyHint": false,
        "destructiveHint": true,
        "idempotentHint": false,
        "openWorldHint": true
    });
    let root_schema = json!({ "type": "string", "enum": ["engine", "project"] });
    let relative_path_schema = json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 512,
        "description": "Path relative to the selected workspace root; absolute paths and '..' are rejected."
    });

    let mut tools = json!([
        {
            "name": "bevy_list_components",
            "description": "List reflected component type paths registered by the running Bevy app.",
            "inputSchema": { "type": "object", "additionalProperties": false },
            "annotations": read_only
        },
        {
            "name": "bevy_query_entities",
            "description": "Query entity IDs and explicitly selected reflected components. An empty components array returns entity IDs without component values.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "components": { "type": "array", "items": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH }, "maxItems": MAX_TYPE_PATHS },
                    "with": { "type": "array", "items": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH }, "maxItems": MAX_TYPE_PATHS },
                    "without": { "type": "array", "items": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH }, "maxItems": MAX_TYPE_PATHS }
                },
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "bevy_get_components",
            "description": "Read selected reflected components from one entity. Entity IDs may be supplied as decimal strings to preserve their full 64-bit value.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entity": {
                        "oneOf": [
                            { "type": "integer", "minimum": 0 },
                            { "type": "string", "pattern": "^[0-9]+$" }
                        ]
                    },
                    "components": { "type": "array", "items": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH }, "minItems": 1, "maxItems": MAX_TYPE_PATHS }
                },
                "required": ["entity", "components"],
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "bevy_list_resources",
            "description": "List reflected resource type paths registered by the running Bevy app.",
            "inputSchema": { "type": "object", "additionalProperties": false },
            "annotations": read_only
        },
        {
            "name": "bevy_get_resource",
            "description": "Read a reflected resource by its full type path.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resource": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH }
                },
                "required": ["resource"],
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "bevy_list_asset_types",
            "description": "List asset types registered for reflection in the running Bevy app.",
            "inputSchema": { "type": "object", "additionalProperties": false },
            "annotations": read_only
        },
        {
            "name": "bevy_list_assets",
            "description": "List runtime IDs for assets of a reflected asset type. Results are capped; check truncated before relying on completeness.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "asset": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH }
                },
                "required": ["asset"],
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "bevy_get_asset",
            "description": "Read a reflected asset by type path and runtime ID.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "asset": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "id": { "type": "string", "minLength": 1, "maxLength": 512 }
                },
                "required": ["asset", "id"],
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "bevy_mutate_asset",
            "description": "Set a field on a reflected runtime asset. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "asset": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "id": { "type": "string", "minLength": 1, "maxLength": 512 },
                    "path": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "value": {}
                },
                "required": ["asset", "id", "path", "value"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_spawn_entity",
            "description": "Create an entity with the supplied reflected component values. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "components": { "type": "object", "minProperties": 1, "maxProperties": MAX_TYPE_PATHS }
                },
                "required": ["components"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_despawn_entity",
            "description": "Despawn an entity from the running app. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entity": {
                        "oneOf": [
                            { "type": "integer", "minimum": 0 },
                            { "type": "string", "pattern": "^[0-9]+$" }
                        ]
                    }
                },
                "required": ["entity"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_insert_components",
            "description": "Insert or replace reflected components on an entity. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entity": {
                        "oneOf": [
                            { "type": "integer", "minimum": 0 },
                            { "type": "string", "pattern": "^[0-9]+$" }
                        ]
                    },
                    "components": { "type": "object", "minProperties": 1, "maxProperties": MAX_TYPE_PATHS }
                },
                "required": ["entity", "components"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_remove_components",
            "description": "Remove reflected components from an entity. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entity": {
                        "oneOf": [
                            { "type": "integer", "minimum": 0 },
                            { "type": "string", "pattern": "^[0-9]+$" }
                        ]
                    },
                    "components": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": MAX_TYPE_PATHS }
                },
                "required": ["entity", "components"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_mutate_component",
            "description": "Set a field on a reflected component. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entity": {
                        "oneOf": [
                            { "type": "integer", "minimum": 0 },
                            { "type": "string", "pattern": "^[0-9]+$" }
                        ]
                    },
                    "component": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "path": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "value": {}
                },
                "required": ["entity", "component", "path", "value"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_insert_resource",
            "description": "Insert or replace a reflected resource. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resource": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "value": {}
                },
                "required": ["resource", "value"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_remove_resource",
            "description": "Remove a reflected resource from the running app. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resource": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH }
                },
                "required": ["resource"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_mutate_resource",
            "description": "Set a field on a reflected resource. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "resource": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "path": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "value": {}
                },
                "required": ["resource", "path", "value"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_trigger_event",
            "description": "Trigger a reflected event in the running app. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "event": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "value": {}
                },
                "required": ["event"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_write_message",
            "description": "Write a reflected message to the running app. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "message": { "type": "string", "minLength": 1, "maxLength": MAX_TYPE_PATH_LENGTH },
                    "value": {}
                },
                "required": ["message"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_list_files",
            "description": "List one directory in the engine or project workspace. Paths are relative to that workspace and cannot escape it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": root_schema,
                    "path": { "type": "string", "maxLength": 512 }
                },
                "required": ["root"],
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "bevy_read_file",
            "description": "Read a UTF-8 file from the engine or project workspace.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": root_schema,
                    "path": relative_path_schema
                },
                "required": ["root", "path"],
                "additionalProperties": false
            },
            "annotations": read_only
        },
        {
            "name": "bevy_create_file",
            "description": "Create a new UTF-8 file without overwriting existing files. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": root_schema,
                    "path": relative_path_schema,
                    "content": { "type": "string", "maxLength": MAX_FILE_BYTES }
                },
                "required": ["root", "path", "content"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_edit_file",
            "description": "Replace one unique exact text match in a UTF-8 file. Requires write tools to be enabled and client approval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": root_schema,
                    "path": relative_path_schema,
                    "old_text": { "type": "string", "minLength": 1, "maxLength": MAX_FILE_BYTES },
                    "new_text": { "type": "string", "maxLength": MAX_FILE_BYTES }
                },
                "required": ["root", "path", "old_text", "new_text"],
                "additionalProperties": false
            },
            "annotations": destructive
        },
        {
            "name": "bevy_cargo_check",
            "description": "Run the fixed `cargo check` command for a selected workspace, optionally limited to one package.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": root_schema,
                    "package": { "type": "string", "maxLength": 128 }
                },
                "required": ["root"],
                "additionalProperties": false
            },
            "annotations": command
        },
        {
            "name": "bevy_cargo_build",
            "description": "Run the fixed `cargo build` command for a selected workspace, optionally limited to one package.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": root_schema,
                    "package": { "type": "string", "maxLength": 128 }
                },
                "required": ["root"],
                "additionalProperties": false
            },
            "annotations": command
        },
        {
            "name": "bevy_cargo_test",
            "description": "Run the fixed `cargo test` command for a selected workspace, optionally limited to one package.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": root_schema,
                    "package": { "type": "string", "maxLength": 128 }
                },
                "required": ["root"],
                "additionalProperties": false
            },
            "annotations": command
        }
    ]);
    if let Some(list) = tools.as_array_mut() {
        list.extend(physics::tool_definitions());
        list.extend(instances::tool_definitions());
    }
    tools
}

fn call_tool(params: &Value, brp_url: &str) -> Value {
    let empty_arguments = json!({});
    let result = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "tools/call requires a tool name".to_owned())
        .and_then(|name| {
            let arguments = params.get("arguments").unwrap_or(&empty_arguments);
            execute_tool(name, arguments, brp_url)
        });

    match result {
        Ok(value) => json!({
            "content": [{ "type": "text", "text": format_value(&value) }],
            "isError": false
        }),
        Err(error) => json!({
            "content": [{ "type": "text", "text": error }],
            "isError": true
        }),
    }
}

fn execute_tool(name: &str, arguments: &Value, brp_url: &str) -> Result<Value, String> {
    if is_mutating_tool(name) {
        ensure_writes_enabled()?;
    }

    if instances::is_tool(name) {
        let args = arguments
            .as_object()
            .ok_or_else(|| "Tool arguments must be a JSON object".to_owned())?;
        return instances::execute(name, args);
    }

    if is_brp_tool(name) {
        // The copy picked with bevy_select_instance, or the default port.
        let brp_url = instances::target_url(brp_url);
        return build_brp_request(name, arguments)
            .and_then(|request| send_brp_request(request, &brp_url));
    }

    let args = arguments
        .as_object()
        .ok_or_else(|| "Tool arguments must be a JSON object".to_owned())?;
    match name {
        "bevy_list_files" => {
            ensure_allowed_keys(args, &["root", "path"])?;
            let root = workspace_root(args)?;
            let path = optional_string(args, "path", 512)?;
            workspace::list_files(&root, path)
        }
        "bevy_read_file" => {
            ensure_allowed_keys(args, &["root", "path"])?;
            let root = workspace_root(args)?;
            let path = required_string(args, "path", 512)?;
            workspace::read_file(&root, path)
        }
        "bevy_create_file" => {
            ensure_allowed_keys(args, &["root", "path", "content"])?;
            let root = workspace_root(args)?;
            let path = required_string(args, "path", 512)?;
            let content = required_string(args, "content", MAX_FILE_BYTES)?;
            workspace::create_file(&root, path, content)
        }
        "bevy_edit_file" => {
            ensure_allowed_keys(args, &["root", "path", "old_text", "new_text"])?;
            let root = workspace_root(args)?;
            let path = required_string(args, "path", 512)?;
            let old_text = required_string(args, "old_text", MAX_FILE_BYTES)?;
            let new_text = required_string(args, "new_text", MAX_FILE_BYTES)?;
            workspace::edit_file(&root, path, old_text, new_text)
        }
        "bevy_cargo_check" | "bevy_cargo_build" | "bevy_cargo_test" => {
            ensure_allowed_keys(args, &["root", "package"])?;
            let root = workspace_root(args)?;
            let operation = name.trim_start_matches("bevy_cargo_");
            let package = optional_string(args, "package", 128)?;
            workspace::run_cargo(&root, operation, package)
        }
        _ => Err(format!("Unknown Bevy MCP tool: {name}")),
    }
}

fn is_brp_tool(name: &str) -> bool {
    physics::is_tool(name)
        || matches!(
            name,
            "bevy_list_components"
                | "bevy_query_entities"
                | "bevy_get_components"
                | "bevy_list_resources"
                | "bevy_get_resource"
                | "bevy_spawn_entity"
                | "bevy_despawn_entity"
                | "bevy_insert_components"
                | "bevy_remove_components"
                | "bevy_mutate_component"
                | "bevy_insert_resource"
                | "bevy_remove_resource"
                | "bevy_mutate_resource"
                | "bevy_list_asset_types"
                | "bevy_list_assets"
                | "bevy_get_asset"
                | "bevy_mutate_asset"
                | "bevy_trigger_event"
                | "bevy_write_message"
        )
}

fn is_mutating_tool(name: &str) -> bool {
    instances::is_mutating_tool(name)
        || physics::is_mutating_tool(name)
        || matches!(
            name,
            "bevy_spawn_entity"
                | "bevy_despawn_entity"
                | "bevy_insert_components"
                | "bevy_remove_components"
                | "bevy_mutate_component"
                | "bevy_insert_resource"
                | "bevy_remove_resource"
                | "bevy_mutate_resource"
                | "bevy_mutate_asset"
                | "bevy_trigger_event"
                | "bevy_write_message"
                | "bevy_create_file"
                | "bevy_edit_file"
                | "bevy_cargo_check"
                | "bevy_cargo_build"
                | "bevy_cargo_test"
        )
}

fn ensure_writes_enabled() -> Result<(), String> {
    match env::var("BEVY_MCP_ENABLE_WRITES") {
        Ok(value) if value.eq_ignore_ascii_case("true") => Ok(()),
        Ok(value) if value.eq_ignore_ascii_case("false") => Err(
            "Write tools are disabled; set BEVY_MCP_ENABLE_WRITES=true to enable them".to_owned(),
        ),
        Ok(_) => Err("BEVY_MCP_ENABLE_WRITES must be 'true' or 'false'".to_owned()),
        Err(env::VarError::NotPresent) => Err(
            "Write tools are disabled by default; set BEVY_MCP_ENABLE_WRITES=true to enable them"
                .to_owned(),
        ),
        Err(error) => Err(format!("Could not read BEVY_MCP_ENABLE_WRITES: {error}")),
    }
}

fn workspace_root(args: &serde_json::Map<String, Value>) -> Result<std::path::PathBuf, String> {
    let root = required_type_path(args.get("root"), "root")?;
    workspace::root(&root)
}

fn required_string<'a>(
    args: &'a serde_json::Map<String, Value>,
    name: &str,
    max_length: usize,
) -> Result<&'a str, String> {
    let value = args
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{name} must be a string"))?;
    if value.len() > max_length {
        return Err(format!("{name} cannot exceed {max_length} bytes"));
    }
    Ok(value)
}

fn optional_string<'a>(
    args: &'a serde_json::Map<String, Value>,
    name: &str,
    max_length: usize,
) -> Result<Option<&'a str>, String> {
    args.get(name)
        .map(|value| {
            value
                .as_str()
                .filter(|text| text.len() <= max_length)
                .ok_or_else(|| format!("{name} must be a string of at most {max_length} bytes"))
        })
        .transpose()
}

fn build_brp_request(name: &str, arguments: &Value) -> Result<Value, String> {
    let args = arguments
        .as_object()
        .ok_or_else(|| "Tool arguments must be a JSON object".to_owned())?;

    if physics::is_tool(name) {
        return physics::build_request(name, args);
    }

    match name {
        "bevy_list_components" => {
            ensure_allowed_keys(args, &[])?;
            Ok(brp_request("world.list_components", None))
        }
        "bevy_list_resources" => {
            ensure_allowed_keys(args, &[])?;
            Ok(brp_request("world.list_resources", None))
        }
        "bevy_list_asset_types" => {
            ensure_allowed_keys(args, &[])?;
            Ok(brp_request("asset.list_types", None))
        }
        "bevy_list_assets" => {
            ensure_allowed_keys(args, &["asset"])?;
            let asset = required_type_path(args.get("asset"), "asset")?;
            Ok(brp_request("asset.list", Some(json!({ "asset": asset }))))
        }
        "bevy_get_asset" => {
            ensure_allowed_keys(args, &["asset", "id"])?;
            let asset = required_type_path(args.get("asset"), "asset")?;
            let id = required_string(args, "id", 512)?;
            Ok(brp_request(
                "asset.get",
                Some(json!({ "asset": asset, "id": id })),
            ))
        }
        "bevy_mutate_asset" => {
            ensure_allowed_keys(args, &["asset", "id", "path", "value"])?;
            let asset = required_type_path(args.get("asset"), "asset")?;
            let id = required_string(args, "id", 512)?;
            let path = required_type_path(args.get("path"), "path")?;
            let value = required_value(args, "value")?;
            Ok(brp_request(
                "asset.mutate",
                Some(json!({
                    "asset": asset,
                    "id": id,
                    "path": path,
                    "value": value
                })),
            ))
        }
        "bevy_query_entities" => {
            ensure_allowed_keys(args, &["components", "with", "without"])?;
            let components = type_paths(args.get("components"), "components")?;
            let with = type_paths(args.get("with"), "with")?;
            let without = type_paths(args.get("without"), "without")?;
            Ok(brp_request(
                "world.query",
                Some(json!({
                    "data": {
                        "components": components,
                        "has": []
                    },
                    "filter": {
                        "with": with,
                        "without": without
                    },
                    "strict": false
                })),
            ))
        }
        "bevy_get_components" => {
            ensure_allowed_keys(args, &["entity", "components"])?;
            let entity = parse_entity_id(args.get("entity"))?;
            let components = type_paths(args.get("components"), "components")?;
            if components.is_empty() {
                return Err("components must contain at least one type path".to_owned());
            }
            Ok(brp_request(
                "world.get_components",
                Some(json!({
                    "entity": entity,
                    "components": components,
                    "strict": false
                })),
            ))
        }
        "bevy_get_resource" => {
            ensure_allowed_keys(args, &["resource"])?;
            let resource = required_type_path(args.get("resource"), "resource")?;
            Ok(brp_request(
                "world.get_resources",
                Some(json!({ "resource": resource })),
            ))
        }
        "bevy_spawn_entity" => {
            ensure_allowed_keys(args, &["components"])?;
            let components = component_values(args.get("components"))?;
            Ok(brp_request(
                "world.spawn_entity",
                Some(json!({ "components": components })),
            ))
        }
        "bevy_despawn_entity" => {
            ensure_allowed_keys(args, &["entity"])?;
            let entity = parse_entity_id(args.get("entity"))?;
            Ok(brp_request(
                "world.despawn_entity",
                Some(json!({ "entity": entity })),
            ))
        }
        "bevy_insert_components" => {
            ensure_allowed_keys(args, &["entity", "components"])?;
            let entity = parse_entity_id(args.get("entity"))?;
            let components = component_values(args.get("components"))?;
            Ok(brp_request(
                "world.insert_components",
                Some(json!({ "entity": entity, "components": components })),
            ))
        }
        "bevy_remove_components" => {
            ensure_allowed_keys(args, &["entity", "components"])?;
            let entity = parse_entity_id(args.get("entity"))?;
            let components = required_type_paths(args.get("components"), "components")?;
            Ok(brp_request(
                "world.remove_components",
                Some(json!({ "entity": entity, "components": components })),
            ))
        }
        "bevy_mutate_component" => {
            ensure_allowed_keys(args, &["entity", "component", "path", "value"])?;
            let entity = parse_entity_id(args.get("entity"))?;
            let component = required_type_path(args.get("component"), "component")?;
            let path = required_type_path(args.get("path"), "path")?;
            let value = required_value(args, "value")?;
            Ok(brp_request(
                "world.mutate_components",
                Some(json!({
                    "entity": entity,
                    "component": component,
                    "path": path,
                    "value": value
                })),
            ))
        }
        "bevy_insert_resource" => {
            ensure_allowed_keys(args, &["resource", "value"])?;
            let resource = required_type_path(args.get("resource"), "resource")?;
            let value = required_value(args, "value")?;
            Ok(brp_request(
                "world.insert_resources",
                Some(json!({ "resource": resource, "value": value })),
            ))
        }
        "bevy_remove_resource" => {
            ensure_allowed_keys(args, &["resource"])?;
            let resource = required_type_path(args.get("resource"), "resource")?;
            Ok(brp_request(
                "world.remove_resources",
                Some(json!({ "resource": resource })),
            ))
        }
        "bevy_mutate_resource" => {
            ensure_allowed_keys(args, &["resource", "path", "value"])?;
            let resource = required_type_path(args.get("resource"), "resource")?;
            let path = required_type_path(args.get("path"), "path")?;
            let value = required_value(args, "value")?;
            Ok(brp_request(
                "world.mutate_resources",
                Some(json!({
                    "resource": resource,
                    "path": path,
                    "value": value
                })),
            ))
        }
        "bevy_trigger_event" => {
            ensure_allowed_keys(args, &["event", "value"])?;
            let event = required_type_path(args.get("event"), "event")?;
            let mut params = json!({ "event": event });
            if let Some(value) = args.get("value") {
                params["value"] = value.clone();
            }
            Ok(brp_request("world.trigger_event", Some(params)))
        }
        "bevy_write_message" => {
            ensure_allowed_keys(args, &["message", "value"])?;
            let message = required_type_path(args.get("message"), "message")?;
            let mut params = json!({ "message": message });
            if let Some(value) = args.get("value") {
                params["value"] = value.clone();
            }
            Ok(brp_request("world.write_message", Some(params)))
        }
        _ => Err(format!("Unknown Bevy Remote Protocol tool: {name}")),
    }
}

fn component_values(value: Option<&Value>) -> Result<Value, String> {
    let components = value.and_then(Value::as_object).ok_or_else(|| {
        "components must be an object keyed by full component type paths".to_owned()
    })?;
    if components.is_empty() || components.len() > MAX_TYPE_PATHS {
        return Err(format!(
            "components must contain between 1 and {MAX_TYPE_PATHS} entries"
        ));
    }
    for path in components.keys() {
        validate_type_path(path, "component")?;
    }
    Ok(Value::Object(components.clone()))
}

fn required_type_paths(value: Option<&Value>, argument: &str) -> Result<Vec<String>, String> {
    let paths = type_paths(value, argument)?;
    if paths.is_empty() {
        return Err(format!("{argument} must contain at least one type path"));
    }
    Ok(paths)
}

fn required_value(args: &serde_json::Map<String, Value>, name: &str) -> Result<Value, String> {
    args.get(name)
        .cloned()
        .ok_or_else(|| format!("{name} is required"))
}

pub(crate) fn ensure_allowed_keys(
    args: &serde_json::Map<String, Value>,
    allowed: &[&str],
) -> Result<(), String> {
    if let Some(key) = args.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("Unexpected tool argument: {key}"));
    }
    Ok(())
}

pub(crate) fn brp_request(method: &str, params: Option<Value>) -> Value {
    let mut request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method
    });
    if let Some(params) = params {
        request["params"] = params;
    }
    request
}

fn type_paths(value: Option<&Value>, argument: &str) -> Result<Vec<String>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let paths = value
        .as_array()
        .ok_or_else(|| format!("{argument} must be an array of type paths"))?;
    if paths.len() > MAX_TYPE_PATHS {
        return Err(format!(
            "{argument} may contain at most {MAX_TYPE_PATHS} type paths"
        ));
    }

    paths
        .iter()
        .map(|path| required_type_path(Some(path), argument))
        .collect()
}

fn required_type_path(value: Option<&Value>, argument: &str) -> Result<String, String> {
    let path = value
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{argument} entries must be strings"))?;
    validate_type_path(path, argument)?;
    Ok(path.to_owned())
}

fn validate_type_path(path: &str, argument: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_TYPE_PATH_LENGTH {
        return Err(format!(
            "{argument} entries must contain between 1 and {MAX_TYPE_PATH_LENGTH} bytes"
        ));
    }
    Ok(())
}

pub(crate) fn parse_entity_id(value: Option<&Value>) -> Result<u64, String> {
    match value {
        Some(Value::Number(number)) => number
            .as_u64()
            .ok_or_else(|| "entity must be a non-negative integer".to_owned()),
        Some(Value::String(entity)) => entity
            .parse::<u64>()
            .map_err(|_| "entity must be a decimal u64 string".to_owned()),
        _ => Err("entity must be a non-negative integer or decimal u64 string".to_owned()),
    }
}

fn send_brp_request(request: Value, brp_url: &str) -> Result<Value, String> {
    let request_size = serde_json::to_vec(&request)
        .map_err(|error| format!("Could not encode the Bevy request: {error}"))?
        .len();
    if request_size > MAX_REQUEST_BYTES {
        return Err(format!(
            "Bevy request exceeds the {MAX_REQUEST_BYTES}-byte limit"
        ));
    }

    let response = ureq::post(brp_url).send_json(request).map_err(|error| {
        format!(
            "Could not reach the Bevy Remote Protocol server at {brp_url}: {error}. \
             If several copies of the game are running, list them with bevy_list_instances \
             and pick one with bevy_select_instance."
        )
    })?;
    let response = response.into_body().read_json::<Value>().map_err(|error| {
        format!("The Bevy Remote Protocol response was not valid JSON: {error}")
    })?;

    if let Some(error) = response.get("error") {
        return Err(format!("Bevy Remote Protocol error: {error}"));
    }
    response
        .get("result")
        .cloned()
        .ok_or_else(|| "The Bevy Remote Protocol response did not contain a result".to_owned())
}

fn format_value(value: &Value) -> String {
    let formatted = serde_json::to_string_pretty(value)
        .unwrap_or_else(|error| format!("Could not format result: {error}"));
    if formatted.len() <= MAX_RESULT_BYTES {
        return formatted;
    }

    let mut end = MAX_RESULT_BYTES;
    while !formatted.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}...\n[result truncated at {MAX_RESULT_BYTES} bytes]",
        &formatted[..end]
    )
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn advertised_read_tools_map_only_to_read_methods() {
        let allowed_methods = [
            "world.list_components",
            "world.query",
            "world.get_components",
            "world.list_resources",
            "world.get_resources",
            "asset.list_types",
            "asset.list",
            "asset.get",
        ];
        let tools = tool_definitions();
        let tools = tools.as_array().unwrap();
        assert!(tools.len() > allowed_methods.len());

        let requests = [
            build_brp_request("bevy_list_components", &json!({})).unwrap(),
            build_brp_request("bevy_query_entities", &json!({})).unwrap(),
            build_brp_request(
                "bevy_get_components",
                &json!({ "entity": "42", "components": ["bevy_transform::components::Transform"] }),
            )
            .unwrap(),
            build_brp_request("bevy_list_resources", &json!({})).unwrap(),
            build_brp_request(
                "bevy_get_resource",
                &json!({ "resource": "bevy_time::Time" }),
            )
            .unwrap(),
            build_brp_request("bevy_list_asset_types", &json!({})).unwrap(),
            build_brp_request(
                "bevy_list_assets",
                &json!({ "asset": "bevy_pbr::StandardMaterial" }),
            )
            .unwrap(),
            build_brp_request(
                "bevy_get_asset",
                &json!({ "asset": "bevy_pbr::StandardMaterial", "id": "runtime-id" }),
            )
            .unwrap(),
        ];

        for (request, allowed_method) in requests.iter().zip(allowed_methods) {
            assert_eq!(request["method"], allowed_method);
        }
        assert!(build_brp_request("world.insert_components", &json!({})).is_err());
    }

    #[test]
    fn runtime_mutation_tools_map_to_explicit_brp_methods() {
        let requests = [
            (
                "bevy_spawn_entity",
                json!({ "components": { "bevy_transform::components::Transform": {} } }),
                "world.spawn_entity",
            ),
            (
                "bevy_despawn_entity",
                json!({ "entity": "42" }),
                "world.despawn_entity",
            ),
            (
                "bevy_insert_components",
                json!({ "entity": 42, "components": { "bevy_transform::components::Transform": {} } }),
                "world.insert_components",
            ),
            (
                "bevy_remove_components",
                json!({ "entity": 42, "components": ["bevy_transform::components::Transform"] }),
                "world.remove_components",
            ),
            (
                "bevy_mutate_component",
                json!({ "entity": 42, "component": "bevy_transform::components::Transform", "path": "translation.x", "value": 2.0 }),
                "world.mutate_components",
            ),
            (
                "bevy_insert_resource",
                json!({ "resource": "bevy_time::Time", "value": {} }),
                "world.insert_resources",
            ),
            (
                "bevy_remove_resource",
                json!({ "resource": "bevy_time::Time" }),
                "world.remove_resources",
            ),
            (
                "bevy_mutate_resource",
                json!({ "resource": "bevy_time::Time", "path": "delta_secs", "value": 0.1 }),
                "world.mutate_resources",
            ),
            (
                "bevy_mutate_asset",
                json!({ "asset": "bevy_pbr::StandardMaterial", "id": "runtime-id", "path": "perceptual_roughness", "value": 0.4 }),
                "asset.mutate",
            ),
            (
                "bevy_trigger_event",
                json!({ "event": "example::Reset" }),
                "world.trigger_event",
            ),
            (
                "bevy_write_message",
                json!({ "message": "example::SetScore", "value": { "score": 5 } }),
                "world.write_message",
            ),
        ];

        for (tool, arguments, method) in requests {
            assert!(is_mutating_tool(tool));
            assert_eq!(
                build_brp_request(tool, &arguments).unwrap()["method"],
                method
            );
        }
    }

    #[test]
    fn write_capability_detection_covers_workspace_and_cargo_tools() {
        for name in [
            "bevy_create_file",
            "bevy_edit_file",
            "bevy_cargo_check",
            "bevy_cargo_build",
            "bevy_cargo_test",
        ] {
            assert!(is_mutating_tool(name), "{name} must require opt-in");
        }
        for name in [
            "bevy_list_files",
            "bevy_read_file",
            "bevy_get_resource",
            "bevy_list_asset_types",
            "bevy_list_assets",
            "bevy_get_asset",
        ] {
            assert!(!is_mutating_tool(name), "{name} should stay read-only");
        }
        assert!(build_brp_request(
            "bevy_mutate_asset",
            &json!({ "asset": "bevy_pbr::StandardMaterial", "id": "runtime-id", "path": "base_color", "value": [1.0, 0.0, 0.0, 1.0] })
        )
        .is_ok());
        assert!(build_brp_request(
            "bevy_get_asset",
            &json!({ "asset": "bevy_pbr::StandardMaterial", "id": "x".repeat(513) })
        )
        .is_err());
    }

    #[test]
    fn query_requests_never_select_every_component_implicitly() {
        let request = build_brp_request(
            "bevy_query_entities",
            &json!({ "components": ["bevy_transform::components::Transform"] }),
        )
        .unwrap();

        assert_eq!(request["method"], "world.query");
        assert_eq!(
            request["params"]["data"]["components"][0],
            "bevy_transform::components::Transform"
        );
        assert!(request["params"]["data"].get("option").is_none());
    }

    #[test]
    fn type_paths_and_entity_ids_are_bounded_and_validated() {
        assert!(type_paths(
            Some(&json!(["", "bevy_transform::components::Transform"])),
            "components"
        )
        .is_err());
        assert!(parse_entity_id(Some(&json!(-1))).is_err());
        assert_eq!(
            parse_entity_id(Some(&json!("18446744073709551615"))).unwrap(),
            u64::MAX
        );
    }

    #[test]
    fn rejects_oversized_brp_requests_before_connecting() {
        let request = brp_request(
            "world.spawn_entity",
            Some(json!({ "data": "x".repeat(MAX_REQUEST_BYTES) })),
        );
        let error = send_brp_request(request, "http://127.0.0.1:0/").unwrap_err();
        assert!(error.contains("exceeds the"));
    }

    #[test]
    fn forwards_read_requests_to_the_brp_endpoint() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST / "));

            let mut content_length = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    content_length = value.trim().parse::<usize>().unwrap();
                }
            }

            let mut body = vec![0; content_length];
            reader.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(request["method"], "world.list_resources");

            let response = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": ["bevy_time::Time"]
            })
            .to_string();
            let mut stream = reader.into_inner();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        });

        let result = send_brp_request(
            brp_request("world.list_resources", None),
            &format!("http://{address}/"),
        )
        .unwrap();
        assert_eq!(result, json!(["bevy_time::Time"]));
        server.join().unwrap();
    }

    #[test]
    fn rejects_unexpected_tool_arguments_and_truncates_large_results() {
        assert!(build_brp_request(
            "bevy_list_components",
            &json!({ "method": "world.spawn_entity" })
        )
        .is_err());

        let value = Value::String(format!("{}é", "x".repeat(MAX_RESULT_BYTES - 1)));
        let formatted = format_value(&value);
        assert!(formatted.contains("[result truncated"));
    }

    #[test]
    fn responds_to_invalid_json_rpc_requests() {
        let response = handle_message(json!({ "jsonrpc": "2.0" }), "").unwrap();
        assert_eq!(response["error"]["code"], -32600);
        assert!(handle_message(
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            ""
        )
        .is_none());
    }

    #[test]
    fn initialization_negotiates_supported_protocol_versions() {
        let response = handle_message(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-06-18" }
            }),
            "http://127.0.0.1:15702/",
        )
        .unwrap();

        assert_eq!(response["result"]["protocolVersion"], "2025-06-18");
        assert!(response["result"]["capabilities"]["tools"].is_object());
    }
}
