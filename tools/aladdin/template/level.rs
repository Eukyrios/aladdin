//! The starter level: a floor, platforms to climb, a wall, a light, a camera
//! and the player. Replace it with your own.

use bevy::physics3d::prelude::*;
use bevy::prelude::*;

use crate::platformer::PlatformerPlayer;

pub struct LevelPlugin;

impl Plugin for LevelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_level);
    }
}

/// Platforms as (centre, size).
const PLATFORMS: [(Vec3, Vec3); 5] = [
    // The floor.
    (Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 1.0, 4.0)),
    (Vec3::new(4.0, 1.5, 0.0), Vec3::new(3.0, 0.5, 3.0)),
    (Vec3::new(8.5, 3.0, 0.0), Vec3::new(3.0, 0.5, 3.0)),
    (Vec3::new(13.0, 4.5, 0.0), Vec3::new(3.0, 0.5, 3.0)),
    // A wall to run into.
    (Vec3::new(-8.0, 1.5, 0.0), Vec3::new(1.0, 3.0, 3.0)),
];

fn spawn_level(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Name::new("Camera"),
        Camera3d::default(),
        Transform::from_xyz(0.0, 5.0, 12.0).looking_at(Vec3::new(0.0, 2.0, 0.0), Vec3::Y),
    ));
    commands.spawn((
        Name::new("Sun"),
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(4.0, 10.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let stone = materials.add(Color::srgb(0.45, 0.47, 0.5));
    for (centre, size) in PLATFORMS {
        commands.spawn((
            Name::new("Platform"),
            Mesh3d(meshes.add(Cuboid::from_size(size))),
            MeshMaterial3d(stone.clone()),
            Transform::from_translation(centre),
            RigidBody::Fixed,
            Collider::cuboid(size.x / 2.0, size.y / 2.0, size.z / 2.0),
        ));
    }

    commands.spawn((
        Name::new("Player"),
        PlatformerPlayer::default(),
        Mesh3d(meshes.add(Cuboid::from_size(Vec3::ONE))),
        MeshMaterial3d(materials.add(Color::srgb(0.2, 0.45, 0.95))),
        Transform::from_xyz(0.0, 2.0, 0.0),
    ));
}
