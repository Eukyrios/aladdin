//! Built-in 3D physics: rigid bodies and soft bodies in the same world.
//!
//! Physics is part of `DefaultPlugins`, so there is no plugin to add. A stack of rigid boxes,
//! a soft cube, a soft ball and a cloth pinned at two corners all fall onto the ground and
//! interact with each other. Soft bodies are rendered with meshes kept in sync with their
//! particles by `SoftBodyMeshSync`.
//!
//! Press space to drop a rigid ball.

use bevy::{math::ops, physics3d::prelude::*, prelude::*};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_systems(Startup, setup)
        .add_systems(Update, drop_ball)
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(-5.0, 6.0, 11.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(5.0, 10.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // Ground: a collider without a `RigidBody` is fixed.
    commands.spawn((
        Collider::cuboid(8.0, 0.1, 8.0),
        Transform::from_xyz(0.0, -0.1, 0.0),
        Mesh3d(meshes.add(Cuboid::new(16.0, 0.2, 16.0))),
        MeshMaterial3d(materials.add(Color::srgb(0.3, 0.32, 0.36))),
    ));

    // Rigid bodies: a stack of boxes.
    let box_mesh = meshes.add(Cuboid::new(0.8, 0.8, 0.8));
    let box_material = materials.add(Color::srgb(0.9, 0.6, 0.2));
    for i in 0..5 {
        commands.spawn((
            RigidBody::Dynamic,
            Collider::cuboid(0.4, 0.4, 0.4),
            Transform::from_xyz(3.0, 0.4 + 0.82 * i as f32, 0.0),
            Mesh3d(box_mesh.clone()),
            MeshMaterial3d(box_material.clone()),
        ));
    }

    // A fixed block for the cloth to drape over.
    commands.spawn((
        Collider::cuboid(0.75, 0.75, 0.75),
        Transform::from_xyz(-1.0, 0.75, 0.0),
        Mesh3d(meshes.add(Cuboid::new(1.5, 1.5, 1.5))),
        MeshMaterial3d(materials.add(Color::srgb(0.45, 0.45, 0.5))),
    ));

    // Soft body: a cloth, pinned at the two corners of its back edge. Particle `(i, j)` has
    // the index `i * n + j`.
    let n: u32 = 24;
    commands.spawn((
        Transform::from_xyz(-1.0, 2.2, 0.0),
        SoftBody::cloth(
            Vec3::new(-1.2, 0.0, -1.2),
            Vec3::X * 0.1,
            Vec3::Z * 0.1,
            n as usize,
            n as usize,
        )
        .map(|b| b.particle_mass(0.02).pinned_particles([0, (n - 1) * n])),
        SoftBodyMaterial::uniform(30.0, 1.0),
        Friction::coefficient(0.8),
        SoftBodyMeshSync::default(),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.8, 0.2, 0.2),
            double_sided: true,
            cull_mode: None,
            ..default()
        })),
    ));

    // Soft bodies: a jelly cube and an inflated ball.
    commands.spawn((
        Transform::from_xyz(1.0, 3.0, 2.0).with_rotation(Quat::from_rotation_z(0.4)),
        SoftBody::cuboid(Vec3::splat(0.5), 5, 5, 5).map(|b| b.particle_mass(0.05)),
        SoftBodyMaterial::uniform(20.0, 1.0),
        SoftBodyMeshSync::default(),
        MeshMaterial3d(materials.add(Color::srgb(0.2, 0.7, 0.3))),
    ));
    commands.spawn((
        Transform::from_xyz(-3.5, 3.0, 1.0),
        SoftBody::sphere(0.6, 2).map(|b| b.particle_mass(0.05)),
        SoftBodyVolumeFactor(1.1),
        SoftBodyMeshSync::default(),
        MeshMaterial3d(materials.add(Color::srgb(0.2, 0.4, 0.85))),
    ));
}

/// Drops a rigid ball above the scene when space is pressed.
fn drop_ball(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    time: Res<Time>,
) {
    if !keys.just_pressed(KeyCode::Space) {
        return;
    }
    let x = ops::sin(time.elapsed_secs() * 7.0) * 3.0;
    commands.spawn((
        RigidBody::Dynamic,
        Collider::ball(0.35),
        Restitution::coefficient(0.6),
        Transform::from_xyz(x, 6.0, 0.5),
        Mesh3d(meshes.add(Sphere::new(0.35))),
        MeshMaterial3d(materials.add(Color::srgb(0.95, 0.95, 0.95))),
    ));
}
