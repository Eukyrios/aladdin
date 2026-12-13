//! Bevy Remote Protocol (BRP) methods that give tools, such as the `bevy_mcp` bridge, deep access
//! to the built-in physics.
//!
//! Reflection already exposes the physics *components* (velocity, damping, materials…). These
//! methods reach what reflection cannot: the live state of the physics engine, contacts, joints,
//! soft-body particles and scene queries, and the operations that only the engine can do (pausing
//! and single-stepping, impulses, cutting soft bodies).
//!
//! [`PhysicsRemotePlugin`] is part of `DefaultPlugins` when the `bevy_remote` feature is enabled.
//! It registers its methods only if the app also has a `RemotePlugin`, so it costs nothing
//! otherwise. Each enabled dimension gets its own methods, prefixed `physics2d.` or `physics3d.`:
//!
//! | Method | Params | Does |
//! |---|---|---|
//! | `world` | | Configuration, counts, pause state and the last step's statistics |
//! | `body` | `entity` | Full engine state of a rigid body |
//! | `collider` | `entity` | Shape, material, groups and bounds of a collider |
//! | `contacts` | `entity`?, `limit`? | Contact pairs, with manifolds, points and impulses |
//! | `joints` | | Impulse and multibody joints, with their engine data |
//! | `soft_body` | `entity`, `particles`? | Soft-body state and its particles |
//! | `raycast` | `origin`, `direction`, `max_distance`?, `solid`? | First hit |
//! | `configure` | `paused`?, `gravity`? | Pause or resume, change gravity |
//! | `step` | `frames`? | Advance a paused simulation by that many frames |
//! | `apply_impulse` | `entity`, `impulse`?, `torque_impulse`?, `point`? | Kick a rigid body |
//! | `cut_soft_body` | `entity`, `blade` | Cut a soft body along a segment (2D) or triangle (3D) |
//!
//! Vectors are JSON arrays (`[x, y]` or `[x, y, z]`); entities use their BRP id (`Entity::to_bits`).

use bevy_app::{App, Plugin};
use bevy_ecs::{entity::Entity, resource::Resource};
use bevy_remote::{error_codes, BrpError, BrpResult};
use serde_json::{json, Map, Value};

/// Adds the physics BRP methods to an app that has a `RemotePlugin`. See the [crate] docs.
#[derive(Default)]
pub struct PhysicsRemotePlugin;

impl Plugin for PhysicsRemotePlugin {
    fn build(&self, _app: &mut App) {}

    fn finish(&self, app: &mut App) {
        if !app
            .world()
            .contains_resource::<bevy_remote::RemoteMethods>()
        {
            return;
        }
        #[cfg(feature = "dim2")]
        dim2::register(app);
        #[cfg(feature = "dim3")]
        dim3::register(app);
        let _ = app;
    }
}

/// Frames of physics still to run while the simulation is paused (see the `step` method).
#[derive(Resource, Default)]
struct PendingSteps<const D: u8> {
    remaining: u32,
    stepping: bool,
}

/// Most entries a list result returns unless the caller passes a larger `limit`.
const DEFAULT_LIMIT: usize = 200;
/// Longest `Debug` dump of engine data included in a result.
const MAX_DEBUG_LEN: usize = 4000;

// --- JSON helpers -------------------------------------------------------------------------------

trait ToJson {
    fn to_json(&self) -> Value;
}
impl ToJson for f32 {
    fn to_json(&self) -> Value {
        json!(self)
    }
}
impl ToJson for bevy_math::Vec2 {
    fn to_json(&self) -> Value {
        json!(self.to_array())
    }
}
impl ToJson for bevy_math::Vec3 {
    fn to_json(&self) -> Value {
        json!(self.to_array())
    }
}

trait FromJson: Sized {
    fn from_json(value: &Value) -> Option<Self>;
}
impl FromJson for f32 {
    fn from_json(value: &Value) -> Option<Self> {
        value.as_f64().map(|v| v as f32)
    }
}
fn floats<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let array = value.as_array()?;
    if array.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (o, v) in out.iter_mut().zip(array) {
        *o = v.as_f64()? as f32;
    }
    Some(out)
}
impl FromJson for bevy_math::Vec2 {
    fn from_json(value: &Value) -> Option<Self> {
        floats::<2>(value).map(Self::from_array)
    }
}
impl FromJson for bevy_math::Vec3 {
    fn from_json(value: &Value) -> Option<Self> {
        floats::<3>(value).map(Self::from_array)
    }
}

fn invalid(message: impl Into<String>) -> BrpError {
    BrpError {
        code: error_codes::INVALID_PARAMS,
        message: message.into(),
        data: None,
    }
}

fn internal(message: impl Into<String>) -> BrpError {
    BrpError {
        code: error_codes::INTERNAL_ERROR,
        message: message.into(),
        data: None,
    }
}

fn params(params: Option<Value>) -> Map<String, Value> {
    match params {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

fn entity_param(params: &Map<String, Value>, key: &str) -> BrpResult<Entity> {
    let bits = params
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid(format!("`{key}` must be an entity id (a number)")))?;
    Entity::try_from_bits(bits).ok_or_else(|| invalid(format!("`{key}` is not a valid entity id")))
}

fn opt_entity_param(params: &Map<String, Value>, key: &str) -> BrpResult<Option<Entity>> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => entity_param(params, key).map(Some),
    }
}

fn value_param<T: FromJson>(params: &Map<String, Value>, key: &str, what: &str) -> BrpResult<T> {
    params
        .get(key)
        .and_then(T::from_json)
        .ok_or_else(|| invalid(format!("`{key}` must be {what}")))
}

fn opt_value_param<T: FromJson>(
    params: &Map<String, Value>,
    key: &str,
    what: &str,
) -> BrpResult<Option<T>> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => value_param(params, key, what).map(Some),
    }
}

fn limit_param(params: &Map<String, Value>) -> usize {
    params
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(DEFAULT_LIMIT, |l| l as usize)
}

fn debug_dump(value: &impl core::fmt::Debug) -> Value {
    let mut s = format!("{value:?}");
    if s.len() > MAX_DEBUG_LEN {
        let mut cut = MAX_DEBUG_LEN;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str("… (truncated)");
    }
    Value::String(s)
}

fn entity_json(entity: Option<Entity>) -> Value {
    entity.map_or(Value::Null, |e| json!(e.to_bits()))
}

// --- The methods, written once and compiled per dimension ---------------------------------------

macro_rules! physics_methods {
    ($module:ident, $krate:ident, $prefix:literal, $dim:literal, $vector_desc:literal) => {
        mod $module {
            use super::*;
            use bevy_ecs::{
                prelude::*,
                system::In,
            };
            use bevy_remote::{RemoteMethodSystemId, RemoteMethods};
            use bevy_transform::components::Transform;
            use $krate::{
                math::{AngVector, Vect},
                plugin::{
                    context::{
                        systemparams::{ReadRapierContext, WriteRapierContext},
                        DefaultRapierContext,
                    },
                    RapierConfiguration,
                },
                prelude::{Collider, ImpulseJoint, MultibodyJoint, QueryFilter},
                rapier::math::DIM,
                utils::iso_to_transform,
            };

            type Pending = PendingSteps<$dim>;
            const VECTOR: &str = $vector_desc;

            pub(super) fn register(app: &mut App) {
                app.init_resource::<Pending>().add_systems(
                    bevy_app::First,
                    start_pending_step,
                ).add_systems(bevy_app::Last, end_pending_step);

                let world = app.world_mut();
                macro_rules! method {
                    ($name:literal, $handler:expr) => {{
                        let id = world.register_system($handler);
                        world
                            .resource_mut::<RemoteMethods>()
                            .insert(concat!($prefix, ".", $name), RemoteMethodSystemId::Instant(id));
                    }};
                }
                method!("world", world_state);
                method!("body", body);
                method!("collider", collider);
                method!("contacts", contacts);
                method!("joints", joints);
                method!("soft_body", soft_body);
                method!("raycast", raycast);
                method!("configure", configure);
                method!("step", step);
                method!("apply_impulse", apply_impulse);
                method!("cut_soft_body", cut_soft_body);
            }

            fn transform_json(transform: &Transform) -> Value {
                let mut out = json!({
                    "translation": transform.translation.to_array(),
                    "rotation": transform.rotation.to_array(),
                });
                if $dim == 2 {
                    out["angle"] = json!(transform.rotation.to_euler(bevy_math::EulerRot::XYZ).2);
                }
                out
            }

            fn angvel_json(angvel: AngVector) -> Value {
                angvel.to_json()
            }

            fn no_context() -> BrpError {
                internal("no default physics context in the app")
            }

            // ---- reads ----

            fn world_state(
                In(_): In<Option<Value>>,
                context: ReadRapierContext,
                config: Query<&RapierConfiguration, With<DefaultRapierContext>>,
                pending: Res<Pending>,
            ) -> BrpResult {
                let ctx = context.single().map_err(|_| no_context())?;
                let config = config.single().map_err(|_| no_context())?;
                let stats = ctx.simulation.step_stats();
                let active_contacts = ctx
                    .simulation
                    .contact_pairs(ctx.colliders, ctx.rigidbody_set)
                    .filter(|pair| pair.has_any_active_contact())
                    .count();
                Ok(json!({
                    "dimension": $dim,
                    "paused": !config.physics_pipeline_active,
                    "pending_steps": pending.remaining,
                    "gravity": config.gravity.to_json(),
                    "simulation_mode": format!("{:?}", config.simulation_mode),
                    "timestep": ctx.simulation.integration_parameters.dt,
                    "counts": {
                        "rigid_bodies": ctx.rigidbody_set.bodies.len(),
                        "colliders": ctx.colliders.colliders.len(),
                        "soft_bodies": ctx.rigidbody_set.soft_bodies.len(),
                        "impulse_joints": ctx.joints.impulse_joints.len(),
                        "multibody_joints": ctx.joints.multibody_joints.iter().count(),
                        "active_dynamic_bodies": ctx.simulation.islands.active_bodies().count(),
                        "active_contact_pairs": active_contacts,
                    },
                    "last_update": {
                        "steps": stats.num_steps,
                        "step_time_ms": stats.step_time_ms,
                        "broad_phase_time_ms": stats.broad_phase_time_ms,
                        "narrow_phase_time_ms": stats.narrow_phase_time_ms,
                        "solver_time_ms": stats.solver_time_ms,
                        "ccd_time_ms": stats.ccd_time_ms,
                        "contact_pairs": stats.num_contact_pairs,
                        "solver_contacts": stats.num_solver_contacts,
                    },
                    "integration_parameters": debug_dump(&ctx.simulation.integration_parameters),
                }))
            }

            fn body(In(params): In<Option<Value>>, context: ReadRapierContext) -> BrpResult {
                let params = super::params(params);
                let entity = entity_param(&params, "entity")?;
                let ctx = context.single().map_err(|_| no_context())?;
                let handle = ctx
                    .entity2body()
                    .get(&entity)
                    .ok_or_else(|| invalid("this entity has no rigid body"))?;
                let rb = ctx
                    .rigidbody_set
                    .bodies
                    .get(*handle)
                    .ok_or_else(|| internal("rigid body missing from the engine"))?;
                let colliders: Vec<Value> = rb
                    .colliders()
                    .iter()
                    .map(|h| {
                        let e = ctx.colliders.colliders.get(*h).and_then(|c| {
                            Entity::try_from_bits(c.user_data as u64)
                        });
                        entity_json(e)
                    })
                    .collect();
                Ok(json!({
                    "entity": entity.to_bits(),
                    "body_type": format!("{:?}", rb.body_type()),
                    // A soft body's entity maps to the hidden rigid body that tracks the whole soft
                    // body (its "whole-body proxy"); use `soft_body` for its particles.
                    "soft_body_proxy": ctx.entity2soft_body().contains_key(&entity),
                    "pose": transform_json(&iso_to_transform(rb.position())),
                    "linear_velocity": rb.linvel().to_json(),
                    "angular_velocity": angvel_json(rb.angvel()),
                    "mass": rb.mass(),
                    "center_of_mass": rb.center_of_mass().to_json(),
                    "sleeping": rb.is_sleeping(),
                    "enabled": rb.is_enabled(),
                    "ccd_enabled": rb.is_ccd_enabled(),
                    "linear_damping": rb.linear_damping(),
                    "angular_damping": rb.angular_damping(),
                    "gravity_scale": rb.gravity_scale(),
                    "dominance_group": rb.dominance_group(),
                    "user_force": rb.user_force().to_json(),
                    "colliders": colliders,
                    "engine": debug_dump(rb),
                }))
            }

            fn collider(
                In(params): In<Option<Value>>,
                context: ReadRapierContext,
                colliders: Query<&Collider>,
            ) -> BrpResult {
                let params = super::params(params);
                let entity = entity_param(&params, "entity")?;
                let ctx = context.single().map_err(|_| no_context())?;
                let raw = ctx
                    .colliders
                    .colliders
                    .iter()
                    .find(|(_, c)| c.user_data as u64 == entity.to_bits())
                    .map(|(_, c)| c)
                    .ok_or_else(|| invalid("this entity has no collider in the engine"))?;
                let aabb = raw.compute_aabb();
                Ok(json!({
                    "entity": entity.to_bits(),
                    "shape_type": format!("{:?}", raw.shape().shape_type()),
                    "shape": colliders.get(entity).map_or(Value::Null, |c| debug_dump(&c.raw)),
                    "pose": transform_json(&iso_to_transform(raw.position())),
                    "sensor": raw.is_sensor(),
                    "enabled": raw.is_enabled(),
                    "friction": raw.friction(),
                    "restitution": raw.restitution(),
                    "density": raw.density(),
                    "mass": raw.mass(),
                    "collision_groups": debug_dump(&raw.collision_groups()),
                    "solver_groups": debug_dump(&raw.solver_groups()),
                    "aabb": { "min": aabb.mins.to_json(), "max": aabb.maxs.to_json() },
                    "parent_body": entity_json(raw.parent().and_then(|h| ctx.rigid_body_entity(h))),
                }))
            }

            fn contacts(In(params): In<Option<Value>>, context: ReadRapierContext) -> BrpResult {
                let params = super::params(params);
                let filter = opt_entity_param(&params, "entity")?;
                let limit = limit_param(&params);
                let ctx = context.single().map_err(|_| no_context())?;
                let mut pairs = Vec::new();
                let mut total = 0;
                for pair in ctx.simulation.contact_pairs(ctx.colliders, ctx.rigidbody_set) {
                    if !pair.has_any_active_contact() {
                        continue;
                    }
                    let (c1, c2) = (pair.collider1(), pair.collider2());
                    if let Some(e) = filter && c1 != Some(e) && c2 != Some(e) {
                        continue;
                    }
                    total += 1;
                    if pairs.len() >= limit {
                        continue;
                    }
                    let manifolds: Vec<Value> = pair
                        .manifolds()
                        .map(|m| {
                            let points: Vec<Value> = m
                                .points()
                                .map(|p| json!({ "distance": p.dist(), "impulse": p.impulse() }))
                                .collect();
                            json!({ "normal": m.normal().to_json(), "points": points })
                        })
                        .collect();
                    pairs.push(json!({
                        "collider1": entity_json(c1),
                        "collider2": entity_json(c2),
                        "soft": pair.is_soft(),
                        "total_impulse": pair.total_impulse().to_json(),
                        "manifolds": manifolds,
                    }));
                }
                Ok(json!({ "total": total, "truncated": total > pairs.len(), "pairs": pairs }))
            }

            fn joints(
                In(params): In<Option<Value>>,
                context: ReadRapierContext,
                impulse: Query<(Entity, &ImpulseJoint)>,
                multibody: Query<(Entity, &MultibodyJoint)>,
            ) -> BrpResult {
                let params = super::params(params);
                let limit = limit_param(&params);
                let ctx = context.single().map_err(|_| no_context())?;
                let impulse_joints: Vec<Value> = impulse
                    .iter()
                    .take(limit)
                    .map(|(entity, joint)| {
                        json!({
                            "entity": entity.to_bits(),
                            "parent": joint.parent.to_bits(),
                            "impulses": ctx.impulse_joint_impulses(entity).map_or(Value::Null, |i| debug_dump(&i)),
                            "data": debug_dump(&joint.data),
                        })
                    })
                    .collect();
                let multibody_joints: Vec<Value> = multibody
                    .iter()
                    .take(limit)
                    .map(|(entity, joint)| {
                        json!({
                            "entity": entity.to_bits(),
                            "parent": joint.parent.to_bits(),
                            "data": debug_dump(&joint.data),
                        })
                    })
                    .collect();
                Ok(json!({
                    "impulse_joints": impulse_joints,
                    "multibody_joints": multibody_joints,
                    "truncated": impulse.iter().count() > limit || multibody.iter().count() > limit,
                }))
            }

            fn soft_body(In(params): In<Option<Value>>, context: ReadRapierContext) -> BrpResult {
                let params = super::params(params);
                let entity = entity_param(&params, "entity")?;
                let max_particles = params
                    .get("particles")
                    .and_then(Value::as_u64)
                    .map_or(DEFAULT_LIMIT, |n| n as usize);
                let ctx = context.single().map_err(|_| no_context())?;
                let positions: Vec<Vect> = ctx
                    .soft_body_particle_positions(entity)
                    .ok_or_else(|| invalid("this entity has no soft body"))?
                    .collect();
                let velocities: Vec<Vect> = ctx
                    .soft_body_particle_velocities(entity)
                    .map(|v| v.collect())
                    .unwrap_or_default();
                let particles: Vec<Value> = positions
                    .iter()
                    .zip(velocities.iter().map(Some).chain(core::iter::repeat(None)))
                    .take(max_particles)
                    .map(|(p, v)| json!({ "position": p.to_json(), "velocity": v.map_or(Value::Null, |v| v.to_json()) }))
                    .collect();
                Ok(json!({
                    "entity": entity.to_bits(),
                    "num_particles": positions.len(),
                    "particles_truncated": positions.len() > particles.len(),
                    "mass": ctx.soft_body_mass(entity),
                    "volume": ctx.soft_body_volume(entity),
                    "center_of_mass": ctx.soft_body_center_of_mass(entity).map(|c| c.to_json()),
                    "sleeping": ctx.is_soft_body_sleeping(entity),
                    "particles": particles,
                }))
            }

            fn raycast(In(params): In<Option<Value>>, context: ReadRapierContext) -> BrpResult {
                let params = super::params(params);
                let origin: Vect = value_param(&params, "origin", VECTOR)?;
                let direction: Vect = value_param(&params, "direction", VECTOR)?;
                let max_distance: f32 =
                    opt_value_param(&params, "max_distance", "a number")?.unwrap_or(f32::MAX);
                let solid = params.get("solid").and_then(Value::as_bool).unwrap_or(true);
                if direction.length_squared() == 0.0 {
                    return Err(invalid("`direction` must not be zero"));
                }
                let ctx = context.single().map_err(|_| no_context())?;
                let hit = ctx.cast_ray_and_get_normal(
                    origin,
                    direction.normalize(),
                    max_distance,
                    solid,
                    QueryFilter::default(),
                );
                Ok(match hit {
                    None => json!({ "hit": false }),
                    Some((entity, intersection)) => {
                        let distance = intersection.time_of_impact;
                        json!({
                            "hit": true,
                            "entity": entity.to_bits(),
                            "distance": distance,
                            "point": (origin + direction.normalize() * distance).to_json(),
                            "normal": intersection.normal.to_json(),
                        })
                    }
                })
            }

            // ---- writes ----

            fn configure(
                In(params): In<Option<Value>>,
                mut config: Query<&mut RapierConfiguration, With<DefaultRapierContext>>,
                mut pending: ResMut<Pending>,
            ) -> BrpResult {
                let params = super::params(params);
                let mut config = config.single_mut().map_err(|_| no_context())?;
                if let Some(paused) = params.get("paused") {
                    let paused = paused.as_bool().ok_or_else(|| invalid("`paused` must be a boolean"))?;
                    config.physics_pipeline_active = !paused;
                    *pending = Pending::default();
                }
                if let Some(gravity) = opt_value_param::<Vect>(&params, "gravity", VECTOR)? {
                    config.gravity = gravity;
                }
                Ok(json!({
                    "paused": !config.physics_pipeline_active,
                    "gravity": config.gravity.to_json(),
                }))
            }

            fn step(
                In(params): In<Option<Value>>,
                config: Query<&RapierConfiguration, With<DefaultRapierContext>>,
                mut pending: ResMut<Pending>,
            ) -> BrpResult {
                let params = super::params(params);
                let frames = params.get("frames").and_then(Value::as_u64).unwrap_or(1).min(10_000) as u32;
                let config = config.single().map_err(|_| no_context())?;
                if config.physics_pipeline_active && !pending.stepping {
                    return Err(invalid("physics is running: pause it first with `configure`"));
                }
                pending.remaining += frames;
                Ok(json!({ "pending_steps": pending.remaining }))
            }

            /// Turns physics on for one frame when steps are pending.
            fn start_pending_step(
                mut pending: ResMut<Pending>,
                mut config: Query<&mut RapierConfiguration, With<DefaultRapierContext>>,
            ) {
                if pending.remaining == 0 {
                    return;
                }
                if let Ok(mut config) = config.single_mut() {
                    pending.remaining -= 1;
                    pending.stepping = true;
                    config.physics_pipeline_active = true;
                }
            }

            /// Pauses physics again at the end of a stepped frame.
            fn end_pending_step(
                mut pending: ResMut<Pending>,
                mut config: Query<&mut RapierConfiguration, With<DefaultRapierContext>>,
            ) {
                if !pending.stepping {
                    return;
                }
                pending.stepping = false;
                if let Ok(mut config) = config.single_mut() {
                    config.physics_pipeline_active = false;
                }
            }

            fn apply_impulse(In(params): In<Option<Value>>, mut context: WriteRapierContext) -> BrpResult {
                let params = super::params(params);
                let entity = entity_param(&params, "entity")?;
                let impulse: Option<Vect> = opt_value_param(&params, "impulse", VECTOR)?;
                let torque: Option<AngVector> =
                    opt_value_param(&params, "torque_impulse", if $dim == 2 { "a number" } else { VECTOR })?;
                let point: Option<Vect> = opt_value_param(&params, "point", VECTOR)?;
                if impulse.is_none() && torque.is_none() {
                    return Err(invalid("give `impulse`, `torque_impulse` or both"));
                }
                let mut ctx = context.single_mut().map_err(|_| no_context())?;
                let handle = *ctx
                    .rigidbody_set
                    .entity2body()
                    .get(&entity)
                    .ok_or_else(|| invalid("this entity has no rigid body"))?;
                let rb = ctx
                    .rigidbody_set
                    .bodies
                    .get_mut(handle)
                    .ok_or_else(|| internal("rigid body missing from the engine"))?;
                match (impulse, point) {
                    (Some(i), Some(p)) => rb.apply_impulse_at_point(i, p, true),
                    (Some(i), None) => rb.apply_impulse(i, true),
                    _ => {}
                }
                if let Some(t) = torque {
                    rb.apply_torque_impulse(t, true);
                }
                Ok(json!({
                    "linear_velocity": rb.linvel().to_json(),
                    "angular_velocity": angvel_json(rb.angvel()),
                }))
            }

            fn cut_soft_body(
                In(params): In<Option<Value>>,
                mut context: WriteRapierContext,
                mut commands: Commands,
            ) -> BrpResult {
                let params = super::params(params);
                let entity = entity_param(&params, "entity")?;
                let blade_desc = if $dim == 2 { "a segment: 2 points" } else { "a triangle: 3 points" };
                let points: Vec<Vect> = params
                    .get("blade")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Vect::from_json).collect())
                    .unwrap_or_default();
                let blade: [Vect; DIM] = points
                    .try_into()
                    .map_err(|_| invalid(format!("`blade` must be {blade_desc}, each {VECTOR}")))?;
                let mut ctx = context.single_mut().map_err(|_| no_context())?;
                let result = ctx.cut_soft_body(&mut commands, entity, &blade);
                Ok(match result {
                    None => json!({ "cut": false }),
                    Some(tear) => json!({ "cut": true, "result": debug_dump(&tear) }),
                })
            }
        }
    };
}

#[cfg(feature = "dim2")]
physics_methods!(
    dim2,
    bevy_physics2d,
    "physics2d",
    2,
    "an array of 2 numbers"
);
#[cfg(feature = "dim3")]
physics_methods!(
    dim3,
    bevy_physics3d,
    "physics3d",
    3,
    "an array of 3 numbers"
);
