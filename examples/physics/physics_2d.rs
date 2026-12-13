//! Built-in 2D physics: rigid bodies and soft bodies in the same world.
//!
//! Physics is part of `DefaultPlugins`. 2D games measure in pixels, so this example sets the
//! physics plugin to 100 pixels per meter, which keeps Rapier's tolerances and gravity sensible.
//!
//! Rigid boxes, soft disks, a jelly square and a rope holding a rigid ball fall and interact.
//! Press space to drop a rigid ball.

use bevy::{math::ops, physics2d::prelude::*, prelude::*};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(RapierPhysicsPlugin::<NoUserData>::pixels_per_meter(100.0)))
        .add_systems(Startup, setup)
        .add_systems(Update, drop_ball)
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    commands.spawn((Camera2d, Transform::from_xyz(0.0, 200.0, 0.0)));

    // Ground: a collider without a `RigidBody` is fixed.
    commands.spawn((
        Collider::cuboid(500.0, 20.0),
        Transform::from_xyz(0.0, -20.0, 0.0),
        Mesh2d(meshes.add(Rectangle::new(1000.0, 40.0))),
        MeshMaterial2d(materials.add(Color::srgb(0.3, 0.32, 0.36))),
    ));

    // Rigid bodies: a stack of boxes.
    let box_mesh = meshes.add(Rectangle::new(40.0, 40.0));
    let box_material = materials.add(Color::srgb(0.9, 0.6, 0.2));
    for i in 0..6 {
        commands.spawn((
            RigidBody::Dynamic,
            Collider::cuboid(20.0, 20.0),
            Transform::from_xyz(250.0, 20.0 + 41.0 * i as f32, 0.0),
            Mesh2d(box_mesh.clone()),
            MeshMaterial2d(box_material.clone()),
        ));
    }

    // Soft bodies: disks with an inflated area, rendered with synchronized meshes.
    for i in 0..3 {
        let radius = 30.0 + 10.0 * i as f32;
        commands.spawn((
            Transform::from_xyz(-300.0 + 90.0 * i as f32, 200.0 + 80.0 * i as f32, 0.0),
            SoftBody::disk(radius, 24).map(|b| b.particle_mass(0.05).self_contacts(true)),
            SoftBodyMaterial::uniform(20.0, 1.0),
            SoftBodyVolumeFactor(1.1),
            SoftBodyMeshSync::default(),
            MeshMaterial2d(materials.add(Color::srgb(0.2, 0.4, 0.85))),
        ));
    }

    // Soft body: a jelly square.
    commands.spawn((
        Transform::from_xyz(30.0, 250.0, 0.0).with_rotation(Quat::from_rotation_z(0.3)),
        SoftBody::grid(Vec2::splat(50.0), 6, 6).map(|b| {
            b.cell_model(SoftBodyCellModel::Corotational)
                .particle_mass(0.2)
        }),
        SoftBodyMaterial(RapierSoftBodyMaterial {
            young_modulus: 3.0e3,
            poisson_ratio: 0.35,
            elastic_damping_ratio: 0.5,
            ..default()
        }),
        SoftBodyMeshSync::default(),
        MeshMaterial2d(materials.add(Color::srgb(0.2, 0.7, 0.3))),
    ));

    // Soft body: a rope pinned at its first particle, its last particle holding a rigid ball.
    let ball = commands
        .spawn((
            RigidBody::Dynamic,
            Collider::ball(20.0),
            ColliderMassProperties::Density(0.002),
            Transform::from_xyz(-180.0, 420.0, 0.0),
            Mesh2d(meshes.add(Circle::new(20.0))),
            MeshMaterial2d(materials.add(Color::srgb(0.8, 0.2, 0.2))),
        ))
        .id();
    commands.spawn((
        Transform::from_xyz(-360.0, 420.0, 0.0),
        SoftBody::rope(Vec2::ZERO, Vec2::new(180.0, 0.0), 20)
            .map(|b| b.pinned_particles([0]).particle_mass(0.05)),
        SoftBodyAttachments(vec![SoftBodyAttachment {
            particle: 19,
            body: ball,
        }]),
    ));
}

/// Drops a rigid ball above the scene when space is pressed.
fn drop_ball(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    time: Res<Time>,
) {
    if !keys.just_pressed(KeyCode::Space) {
        return;
    }
    let x = ops::sin(time.elapsed_secs() * 7.0) * 300.0;
    commands.spawn((
        RigidBody::Dynamic,
        Collider::ball(15.0),
        Restitution::coefficient(0.6),
        Transform::from_xyz(x, 600.0, 0.0),
        Mesh2d(meshes.add(Circle::new(15.0))),
        MeshMaterial2d(materials.add(Color::srgb(0.95, 0.95, 0.95))),
    ));
}
