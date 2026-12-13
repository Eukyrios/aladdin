//! MCP tools for the built-in physics. Each calls a `physics2d.*` or `physics3d.*` Remote
//! Protocol method registered by `bevy_physics_remote` (part of `DefaultPlugins` when the app is
//! built with the `bevy_remote` feature).

use serde_json::{json, Map, Value};

use crate::{brp_request, ensure_allowed_keys, parse_entity_id};

const MAX_LIMIT: u64 = 10_000;
const MAX_STEP_FRAMES: u64 = 10_000;

/// Tools that only read physics state.
const READ_TOOLS: &[&str] = &[
    "bevy_physics_world",
    "bevy_physics_body",
    "bevy_physics_collider",
    "bevy_physics_contacts",
    "bevy_physics_joints",
    "bevy_physics_soft_body",
    "bevy_physics_raycast",
];

/// Tools that change the simulation. They need `BEVY_MCP_ENABLE_WRITES=true`.
const WRITE_TOOLS: &[&str] = &[
    "bevy_physics_configure",
    "bevy_physics_step",
    "bevy_physics_apply_impulse",
    "bevy_physics_cut_soft_body",
];

pub(crate) fn is_tool(name: &str) -> bool {
    READ_TOOLS.contains(&name) || WRITE_TOOLS.contains(&name)
}

pub(crate) fn is_mutating_tool(name: &str) -> bool {
    WRITE_TOOLS.contains(&name)
}

pub(crate) fn tool_definitions() -> Vec<Value> {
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
    let dimension = json!({
        "type": "string",
        "enum": ["2d", "3d"],
        "description": "Which physics world: \"2d\" (bevy::physics2d) or \"3d\" (bevy::physics3d). Defaults to \"3d\"."
    });
    let entity = json!({
        "type": ["integer", "string"],
        "description": "Entity id (Entity::to_bits), as returned by bevy_query_entities."
    });
    let vector = json!({
        "type": "array",
        "items": { "type": "number" },
        "minItems": 2,
        "maxItems": 3,
        "description": "[x, y] in 2D, [x, y, z] in 3D."
    });
    let limit = json!({ "type": "integer", "minimum": 1, "maximum": MAX_LIMIT });
    let tool = |name: &str,
                description: &str,
                properties: Value,
                required: &[&str],
                annotations: &Value| {
        let mut properties = properties;
        properties["dimension"] = dimension.clone();
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false
            },
            "annotations": annotations
        })
    };

    vec![
        tool(
            "bevy_physics_world",
            "Physics world overview: paused or running, gravity, timestep, counts (rigid bodies, colliders, soft bodies, joints, awake bodies, touching pairs), and timings of the last update.",
            json!({}),
            &[],
            &read_only,
        ),
        tool(
            "bevy_physics_body",
            "Full physics-engine state of a rigid body: type, pose, velocities, mass, center of mass, sleeping, damping, gravity scale, forces, its colliders, and a dump of the engine's rigid body. A soft body entity returns its whole-body proxy (soft_body_proxy: true).",
            json!({ "entity": entity }),
            &["entity"],
            &read_only,
        ),
        tool(
            "bevy_physics_collider",
            "Physics-engine state of a collider: shape type and data, pose, sensor, friction, restitution, density, mass, collision and solver groups, bounding box and parent body.",
            json!({ "entity": entity }),
            &["entity"],
            &read_only,
        ),
        tool(
            "bevy_physics_contacts",
            "Touching contact pairs, optionally only those involving one collider entity, with each manifold's normal and contact points (distance, impulse) and the pair's total impulse.",
            json!({ "entity": entity, "limit": limit }),
            &[],
            &read_only,
        ),
        tool(
            "bevy_physics_joints",
            "All impulse and multibody joints: entity, parent body, joint data and (impulse joints) the impulses applied in the last step.",
            json!({ "limit": limit }),
            &[],
            &read_only,
        ),
        tool(
            "bevy_physics_soft_body",
            "Soft body state: particle count, mass, volume, center of mass, sleeping, and the positions and velocities of its particles (first `particles`, default 200).",
            json!({ "entity": entity, "particles": limit }),
            &["entity"],
            &read_only,
        ),
        tool(
            "bevy_physics_raycast",
            "Cast a ray into the physics world and return the first collider hit: entity, distance, point and normal.",
            json!({
                "origin": vector,
                "direction": vector,
                "max_distance": { "type": "number", "exclusiveMinimum": 0 },
                "solid": { "type": "boolean", "description": "Whether a ray starting inside a shape hits it at distance 0. Defaults to true." }
            }),
            &["origin", "direction"],
            &read_only,
        ),
        tool(
            "bevy_physics_configure",
            "Pause or resume the physics simulation and/or change gravity. Returns the new state.",
            json!({ "paused": { "type": "boolean" }, "gravity": vector }),
            &[],
            &destructive,
        ),
        tool(
            "bevy_physics_step",
            "Advance a paused physics simulation by a number of frames (default 1), then stay paused. Fails if physics is running.",
            json!({ "frames": { "type": "integer", "minimum": 1, "maximum": MAX_STEP_FRAMES } }),
            &[],
            &destructive,
        ),
        tool(
            "bevy_physics_apply_impulse",
            "Apply an impulse (optionally at a world point) and/or an angular impulse to a rigid body, waking it up. torque_impulse is a number in 2D and a vector in 3D.",
            json!({
                "entity": entity,
                "impulse": vector,
                "torque_impulse": { "type": ["number", "array"], "items": { "type": "number" } },
                "point": vector
            }),
            &["entity"],
            &destructive,
        ),
        tool(
            "bevy_physics_cut_soft_body",
            "Cut a soft body along a blade: a world-space segment (2 points) in 2D, a triangle (3 points) in 3D. The pieces become new entities.",
            json!({
                "entity": entity,
                "blade": { "type": "array", "items": vector, "minItems": 2, "maxItems": 3 }
            }),
            &["entity", "blade"],
            &destructive,
        ),
    ]
}

/// Builds the Remote Protocol request of a physics tool.
pub(crate) fn build_request(name: &str, args: &Map<String, Value>) -> Result<Value, String> {
    let (method, allowed): (&str, &[&str]) = match name {
        "bevy_physics_world" => ("world", &[]),
        "bevy_physics_body" => ("body", &["entity"]),
        "bevy_physics_collider" => ("collider", &["entity"]),
        "bevy_physics_contacts" => ("contacts", &["entity", "limit"]),
        "bevy_physics_joints" => ("joints", &["limit"]),
        "bevy_physics_soft_body" => ("soft_body", &["entity", "particles"]),
        "bevy_physics_raycast" => ("raycast", &["origin", "direction", "max_distance", "solid"]),
        "bevy_physics_configure" => ("configure", &["paused", "gravity"]),
        "bevy_physics_step" => ("step", &["frames"]),
        "bevy_physics_apply_impulse" => (
            "apply_impulse",
            &["entity", "impulse", "torque_impulse", "point"],
        ),
        "bevy_physics_cut_soft_body" => ("cut_soft_body", &["entity", "blade"]),
        _ => return Err(format!("Unknown physics tool: {name}")),
    };
    let mut keys = allowed.to_vec();
    keys.push("dimension");
    ensure_allowed_keys(args, &keys)?;

    let prefix = match args.get("dimension").map(Value::as_str) {
        None | Some(Some("3d")) => "physics3d",
        Some(Some("2d")) => "physics2d",
        _ => return Err("dimension must be \"2d\" or \"3d\"".to_owned()),
    };

    let mut params = Map::new();
    for (key, value) in args {
        match key.as_str() {
            "dimension" => {}
            "entity" => {
                params.insert(key.clone(), json!(parse_entity_id(Some(value))?));
            }
            "limit" | "particles" | "frames" => {
                let max = if key == "frames" {
                    MAX_STEP_FRAMES
                } else {
                    MAX_LIMIT
                };
                let n = value
                    .as_u64()
                    .filter(|n| (1..=max).contains(n))
                    .ok_or_else(|| format!("{key} must be an integer from 1 to {max}"))?;
                params.insert(key.clone(), json!(n));
            }
            _ => {
                params.insert(key.clone(), value.clone());
            }
        }
    }
    if name == "bevy_physics_configure" && params.is_empty() {
        return Err("give `paused`, `gravity` or both".to_owned());
    }

    Ok(brp_request(
        &format!("{prefix}.{method}"),
        Some(Value::Object(params)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn every_tool_has_a_definition_and_a_request() {
        let definitions = tool_definitions();
        let names: Vec<&str> = definitions
            .iter()
            .map(|d| d["name"].as_str().unwrap())
            .collect();
        for name in READ_TOOLS.iter().chain(WRITE_TOOLS) {
            assert!(names.contains(name), "{name} has no definition");
        }
        assert_eq!(names.len(), READ_TOOLS.len() + WRITE_TOOLS.len());
    }

    #[test]
    fn writes_are_flagged_and_reads_are_not() {
        for definition in tool_definitions() {
            let name = definition["name"].as_str().unwrap();
            let read_only = definition["annotations"]["readOnlyHint"].as_bool().unwrap();
            assert_eq!(read_only, !is_mutating_tool(name), "{name}");
        }
    }

    #[test]
    fn builds_requests_with_the_right_method_and_params() {
        let request = build_request("bevy_physics_body", &args(json!({ "entity": "42" }))).unwrap();
        assert_eq!(request["method"], "physics3d.body");
        assert_eq!(request["params"], json!({ "entity": 42 }));

        let request = build_request(
            "bevy_physics_raycast",
            &args(json!({ "dimension": "2d", "origin": [0, 1], "direction": [0, -1] })),
        )
        .unwrap();
        assert_eq!(request["method"], "physics2d.raycast");
        assert_eq!(request["params"]["origin"], json!([0, 1]));
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(build_request(
            "bevy_physics_body",
            &args(json!({ "entity": 1, "extra": 2 }))
        )
        .is_err());
        assert!(build_request("bevy_physics_world", &args(json!({ "dimension": "4d" }))).is_err());
        assert!(build_request("bevy_physics_step", &args(json!({ "frames": 0 }))).is_err());
        assert!(build_request("bevy_physics_configure", &args(json!({}))).is_err());
        assert!(build_request("bevy_physics_body", &args(json!({ "entity": -1 }))).is_err());
    }
}
