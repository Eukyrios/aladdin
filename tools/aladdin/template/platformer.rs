//! Platformer controls: run left and right, jump, and a camera that follows.
//!
//! Put [`PlatformerPlayer`] on any entity and it becomes the player. It gets a
//! box collider and Rapier's kinematic character controller, which stops it at
//! walls and floors and reports when it stands on something.
//!
//! Keys: A / D or the arrow keys to run, Space, W or Up to jump. Holding
//! jump jumps higher; a tap gives a short hop.

use bevy::physics3d::prelude::*;
use bevy::prelude::*;

/// How long after running off a ledge a jump still counts, in seconds.
const COYOTE_TIME: f32 = 0.1;
/// How long a jump pressed just before landing is remembered, in seconds.
const JUMP_BUFFER: f32 = 0.12;
/// The fastest the player falls, in units per second.
const MAX_FALL_SPEED: f32 = 30.0;
/// How much harder gravity pulls once jump is released on the way up, which
/// is what makes a tap a short hop.
const SHORT_HOP_GRAVITY: f32 = 2.5;
/// Where the camera sits relative to the player.
const CAMERA_OFFSET: Vec3 = Vec3::new(0.0, 3.0, 12.0);
/// How quickly the camera catches up with the player (higher is snappier).
const CAMERA_FOLLOW: f32 = 6.0;

pub struct PlatformerPlugin;

impl Plugin for PlatformerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (make_players_physical, move_players, follow_player).chain(),
        );
    }
}

/// A player the keyboard controls. The numbers can be changed while the game
/// runs, through the remote protocol (the AI does this through MCP).
#[derive(Component, Reflect)]
#[reflect(Component, Default)]
pub struct PlatformerPlayer {
    /// Running speed, in units per second.
    pub speed: f32,
    /// How high a full jump goes, in units.
    pub jump_height: f32,
    /// Downward acceleration, in units per second squared.
    pub gravity: f32,
}

impl Default for PlatformerPlayer {
    fn default() -> Self {
        Self {
            speed: 7.0,
            jump_height: 3.0,
            gravity: 30.0,
        }
    }
}

/// The player's vertical speed and jump timers, kept between frames.
#[derive(Component, Default)]
struct Motion {
    vertical: f32,
    coyote: f32,
    jump_buffer: f32,
}

/// Give a new player what the controller needs, keeping anything it already
/// has (a collider authored in the editor, for example).
fn make_players_physical(mut commands: Commands, added: Query<Entity, Added<PlatformerPlayer>>) {
    for entity in &added {
        commands.entity(entity).insert_if_new((
            RigidBody::KinematicPositionBased,
            Collider::cuboid(0.5, 0.5, 0.5),
            KinematicCharacterController {
                // Stay on the ground going down small steps and slopes.
                snap_to_ground: Some(CharacterLength::Absolute(0.2)),
                offset: CharacterLength::Absolute(0.02),
                ..default()
            },
            Motion::default(),
        ));
    }
}

fn move_players(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut players: Query<(
        &PlatformerPlayer,
        &mut Motion,
        &mut KinematicCharacterController,
        Option<&KinematicCharacterControllerOutput>,
    )>,
) {
    let dt = time.delta_secs();
    let right = keys.any_pressed([KeyCode::KeyD, KeyCode::ArrowRight]);
    let left = keys.any_pressed([KeyCode::KeyA, KeyCode::ArrowLeft]);
    let direction = f32::from(i8::from(right) - i8::from(left));
    let jump_keys = [KeyCode::Space, KeyCode::KeyW, KeyCode::ArrowUp];
    let jump_pressed = keys.any_just_pressed(jump_keys);
    let jump_held = keys.any_pressed(jump_keys);

    for (player, mut motion, mut controller, output) in &mut players {
        // What the physics step reported for last frame's move.
        let grounded = output.is_some_and(|output| output.grounded);
        let hit_ceiling = output.is_some_and(|output| {
            output.desired_translation.y > 0.0
                && output.effective_translation.y < output.desired_translation.y - 1e-4
        });

        if grounded {
            motion.coyote = COYOTE_TIME;
            motion.vertical = motion.vertical.max(0.0);
        } else {
            motion.coyote -= dt;
        }
        if hit_ceiling {
            motion.vertical = motion.vertical.min(0.0);
        }
        if jump_pressed {
            motion.jump_buffer = JUMP_BUFFER;
        } else {
            motion.jump_buffer -= dt;
        }

        if motion.jump_buffer > 0.0 && motion.coyote > 0.0 {
            // The take-off speed that peaks exactly at `jump_height`.
            motion.vertical = (2.0 * player.gravity * player.jump_height).sqrt();
            motion.jump_buffer = 0.0;
            motion.coyote = 0.0;
        }

        let gravity = if motion.vertical > 0.0 && !jump_held {
            player.gravity * SHORT_HOP_GRAVITY
        } else {
            player.gravity
        };
        motion.vertical = (motion.vertical - gravity * dt).max(-MAX_FALL_SPEED);

        controller.translation = Some(Vec3::new(
            direction * player.speed * dt,
            motion.vertical * dt,
            0.0,
        ));
    }
}

/// Ease the camera after the player, keeping its distance and angle.
fn follow_player(
    time: Res<Time>,
    players: Query<&Transform, (With<PlatformerPlayer>, Without<Camera3d>)>,
    mut cameras: Query<&mut Transform, With<Camera3d>>,
) {
    let Some(player) = players.iter().next() else {
        return;
    };
    let target = player.translation + CAMERA_OFFSET;
    let blend = 1.0 - (-CAMERA_FOLLOW * time.delta_secs()).exp();
    for mut camera in &mut cameras {
        camera.translation = camera.translation.lerp(target, blend);
    }
}
