//! Calls every physics BRP method through the `RemoteMethods` registry, as a remote client would.
#![cfg(feature = "dim3")]

use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::prelude::*;
use bevy_physics3d::prelude::*;
use bevy_physics_remote::PhysicsRemotePlugin;
use bevy_remote::{RemoteMethodSystemId, RemoteMethods, RemotePlugin};
use bevy_time::{TimePlugin, TimeUpdateStrategy};
use bevy_transform::{components::Transform, TransformPlugin};
use core::time::Duration;
use serde_json::{json, Value};

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        TimePlugin,
        TransformPlugin,
        RemotePlugin::default(),
        RapierPhysicsPlugin::<NoUserData>::default(),
        PhysicsRemotePlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )));
    app.finish();
    app.cleanup();
    app
}

fn call(app: &mut App, method: &str, params: Value) -> Result<Value, String> {
    let id = match app.world().resource::<RemoteMethods>().get(method) {
        Some(RemoteMethodSystemId::Instant(id)) => *id,
        _ => panic!("method `{method}` is not registered"),
    };
    app.world_mut()
        .run_system_with(id, Some(params))
        .expect("method system failed to run")
        .map_err(|e| e.message)
}

fn run(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

fn scene(app: &mut App) -> (Entity, Entity, Entity) {
    let world = app.world_mut();
    let ground = world
        .spawn((Collider::cuboid(10.0, 0.5, 10.0), Transform::default()))
        .id();
    let ball = world
        .spawn((
            RigidBody::Dynamic,
            Collider::ball(0.5),
            Transform::from_xyz(-3.0, 3.0, 0.0),
        ))
        .id();
    let jelly = world
        .spawn((
            SoftBody::cuboid(Vec3::splat(0.5), 3, 3, 3),
            SoftBodyMaterial::uniform(20.0, 1.0),
            Transform::from_xyz(3.0, 3.0, 0.0),
        ))
        .id();
    (ground, ball, jelly)
}

use bevy_math::Vec3;

#[test]
fn reads_world_bodies_colliders_contacts_soft_bodies_and_raycasts() {
    let mut app = app();
    let (ground, ball, jelly) = scene(&mut app);
    run(&mut app, 180);

    let world = call(&mut app, "physics3d.world", json!({})).unwrap();
    assert_eq!(world["dimension"], 3);
    assert_eq!(world["paused"], false);
    assert_eq!(world["counts"]["soft_bodies"], 1);
    assert!(world["counts"]["rigid_bodies"].as_u64().unwrap() >= 1);

    let body = call(
        &mut app,
        "physics3d.body",
        json!({ "entity": ball.to_bits() }),
    )
    .unwrap();
    let y = body["pose"]["translation"][1].as_f64().unwrap();
    assert!((y - 1.0).abs() < 0.05, "ball rests on the ground, y = {y}");
    assert_eq!(body["body_type"], "Dynamic");
    assert!(body["mass"].as_f64().unwrap() > 0.0);
    assert!(body["engine"].as_str().unwrap().contains("RigidBody"));

    let collider = call(
        &mut app,
        "physics3d.collider",
        json!({ "entity": ground.to_bits() }),
    )
    .unwrap();
    assert_eq!(collider["shape_type"], "Cuboid");
    assert_eq!(collider["aabb"]["max"][1], 0.5);

    let contacts = call(
        &mut app,
        "physics3d.contacts",
        json!({ "entity": ball.to_bits() }),
    )
    .unwrap();
    assert!(
        contacts["total"].as_u64().unwrap() >= 1,
        "ball touches the ground: {contacts}"
    );

    let soft = call(
        &mut app,
        "physics3d.soft_body",
        json!({ "entity": jelly.to_bits(), "particles": 5 }),
    )
    .unwrap();
    assert!(soft["num_particles"].as_u64().unwrap() > 5);
    assert_eq!(soft["particles"].as_array().unwrap().len(), 5);
    assert_eq!(soft["particles_truncated"], true);

    let hit = call(
        &mut app,
        "physics3d.raycast",
        json!({ "origin": [-3.0, 10.0, 0.0], "direction": [0.0, -1.0, 0.0] }),
    )
    .unwrap();
    assert_eq!(hit["hit"], true);
    assert_eq!(hit["entity"], ball.to_bits());

    let miss = call(
        &mut app,
        "physics3d.raycast",
        json!({ "origin": [0.0, 10.0, 0.0], "direction": [0.0, 1.0, 0.0] }),
    )
    .unwrap();
    assert_eq!(miss["hit"], false);

    let joints = call(&mut app, "physics3d.joints", json!({})).unwrap();
    assert_eq!(joints["impulse_joints"].as_array().unwrap().len(), 0);
}

#[test]
fn pauses_steps_and_applies_impulses() {
    let mut app = app();
    let (_, ball, _) = scene(&mut app);
    run(&mut app, 2);

    let y = |app: &mut App| {
        call(app, "physics3d.body", json!({ "entity": ball.to_bits() })).unwrap()["pose"]
            ["translation"][1]
            .as_f64()
            .unwrap()
    };

    // Paused: nothing moves.
    call(&mut app, "physics3d.configure", json!({ "paused": true })).unwrap();
    let before = y(&mut app);
    run(&mut app, 30);
    assert_eq!(y(&mut app), before);

    // Stepping 10 frames moves it, then it stays paused.
    call(&mut app, "physics3d.step", json!({ "frames": 10 })).unwrap();
    run(&mut app, 10);
    let stepped = y(&mut app);
    assert!(stepped < before, "the ball fell while stepping");
    run(&mut app, 30);
    assert_eq!(y(&mut app), stepped, "paused again after the steps");
    let world = call(&mut app, "physics3d.world", json!({})).unwrap();
    assert_eq!(world["paused"], true);

    // Stepping while running is refused.
    call(&mut app, "physics3d.configure", json!({ "paused": false })).unwrap();
    assert!(call(&mut app, "physics3d.step", json!({})).is_err());

    // An upward impulse launches it.
    let kicked = call(
        &mut app,
        "physics3d.apply_impulse",
        json!({ "entity": ball.to_bits(), "impulse": [0.0, 50.0, 0.0] }),
    )
    .unwrap();
    assert!(kicked["linear_velocity"][1].as_f64().unwrap() > 5.0);

    // Gravity can be changed.
    let configured = call(
        &mut app,
        "physics3d.configure",
        json!({ "gravity": [0.0, -1.0, 0.0] }),
    )
    .unwrap();
    assert_eq!(configured["gravity"], json!([0.0, -1.0, 0.0]));
}

#[test]
fn cuts_soft_bodies_and_reports_bad_params() {
    let mut app = app();
    let (_, ball, jelly) = scene(&mut app);
    run(&mut app, 5);

    let cut = call(
        &mut app,
        "physics3d.cut_soft_body",
        json!({
            "entity": jelly.to_bits(),
            "blade": [[3.0, -10.0, -10.0], [3.0, 20.0, -10.0], [3.0, -10.0, 20.0]],
        }),
    )
    .unwrap();
    assert_eq!(cut["cut"], true, "{cut}");

    assert!(call(&mut app, "physics3d.body", json!({})).is_err());
    let proxy = call(
        &mut app,
        "physics3d.body",
        json!({ "entity": jelly.to_bits() }),
    )
    .unwrap();
    assert_eq!(proxy["soft_body_proxy"], true);
    let rigid = call(
        &mut app,
        "physics3d.body",
        json!({ "entity": ball.to_bits() }),
    )
    .unwrap();
    assert_eq!(rigid["soft_body_proxy"], false);
    assert!(call(
        &mut app,
        "physics3d.soft_body",
        json!({ "entity": ball.to_bits() })
    )
    .is_err());
    assert!(call(&mut app, "physics3d.raycast", json!({ "origin": [0, 0] })).is_err());
    assert!(call(
        &mut app,
        "physics3d.cut_soft_body",
        json!({ "entity": jelly.to_bits(), "blade": [[0, 0, 0]] })
    )
    .is_err());
}

#[test]
fn registers_nothing_without_a_remote_plugin() {
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TimePlugin, PhysicsRemotePlugin));
    app.finish();
    assert!(!app.world().contains_resource::<RemoteMethods>());
}
