//! Tests for the built-in physics (`bevy::physics2d` and `bevy::physics3d`).
//!
//! They run headless: physics needs no window or renderer.
#![cfg(all(feature = "bevy_physics2d", feature = "bevy_physics3d"))]

use bevy::{
    physics2d::{self, plugin::RapierPhysicsPlugin as Physics2dPlugin},
    physics3d::{self, plugin::RapierPhysicsPlugin as Physics3dPlugin},
    prelude::*,
    time::TimeUpdateStrategy,
};
use core::time::Duration;

/// A headless app with both physics plugins, stepped by a fixed 1/60 s per update.
fn physics_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin));
    // With the renderer enabled, the physics plugins also build colliders from meshes.
    #[cfg(feature = "bevy_render")]
    app.add_plugins((AssetPlugin::default(), bevy::mesh::MeshPlugin));
    app.add_plugins((
        Physics2dPlugin::<()>::default(),
        Physics3dPlugin::<()>::default(),
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )));
    app
}

fn run_seconds(app: &mut App, seconds: f32) {
    for _ in 0..(seconds * 60.0) as usize {
        app.update();
    }
}

#[test]
fn default_plugins_include_physics() {
    let plugins = DefaultPlugins.build();
    assert!(plugins.contains::<Physics2dPlugin>());
    assert!(plugins.contains::<Physics3dPlugin>());
}

#[test]
fn rigid_bodies_fall_and_land_in_2d_and_3d_together() {
    use physics2d::prelude as p2;
    use physics3d::prelude as p3;

    let mut app = physics_app();
    let world = app.world_mut();
    world.spawn((p3::Collider::cuboid(10.0, 0.5, 10.0), Transform::default()));
    let ball3 = world
        .spawn((
            p3::RigidBody::Dynamic,
            p3::Collider::ball(0.5),
            Transform::from_xyz(0.0, 5.0, 0.0),
        ))
        .id();
    world.spawn((p2::Collider::cuboid(10.0, 0.5), Transform::default()));
    let ball2 = world
        .spawn((
            p2::RigidBody::Dynamic,
            p2::Collider::ball(0.5),
            Transform::from_xyz(0.0, 5.0, 0.0),
        ))
        .id();

    run_seconds(&mut app, 3.0);

    // Both balls fell, and both rest on their own ground (top at y = 0.5, radius 0.5).
    for ball in [ball2, ball3] {
        let y = app.world().get::<Transform>(ball).unwrap().translation.y;
        assert!((y - 1.0).abs() < 0.05, "ball should rest at y = 1, got {y}");
    }
}

#[test]
fn soft_body_falls_and_rests_on_a_rigid_ground() {
    use physics3d::prelude::*;

    let mut app = physics_app();
    let world = app.world_mut();
    world.spawn((Collider::cuboid(10.0, 0.5, 10.0), Transform::default()));
    let jelly = world
        .spawn((
            SoftBody::cuboid(Vec3::splat(0.5), 4, 4, 4),
            SoftBodyMaterial::uniform(20.0, 1.0),
            Transform::from_xyz(0.0, 4.0, 0.0),
        ))
        .id();

    run_seconds(&mut app, 4.0);

    let state = app.world().get::<SoftBodyState>(jelly).unwrap();
    assert!(state.is_enabled);
    assert!(state.num_particles > 0);
    let y = state.center_of_mass.y;
    // The ground's top is at 0.5 and the cube's half-height is 0.5: it fell from 4.0, did not
    // go through the ground, and squashes at most a little.
    assert!(
        y > 0.6 && y < 1.3,
        "soft cube should rest on the ground, center at {y}"
    );
}

#[test]
fn soft_and_rigid_bodies_collide() {
    use physics3d::prelude::*;

    let mut app = physics_app();
    let world = app.world_mut();
    world.spawn((Collider::cuboid(10.0, 0.5, 10.0), Transform::default()));
    world.spawn((
        SoftBody::cuboid(Vec3::splat(0.6), 4, 4, 4),
        SoftBodyMaterial::uniform(40.0, 1.0),
        Transform::from_xyz(0.0, 1.1, 0.0),
    ));
    let ball = world
        .spawn((
            RigidBody::Dynamic,
            Collider::ball(0.3),
            Transform::from_xyz(0.0, 4.0, 0.0),
        ))
        .id();

    run_seconds(&mut app, 4.0);

    // The ball lands on the soft cube (top near y = 1.7), not on the ground (y = 0.8).
    let y = app.world().get::<Transform>(ball).unwrap().translation.y;
    assert!(y > 1.4, "ball should rest on the soft cube, got y = {y}");
}
