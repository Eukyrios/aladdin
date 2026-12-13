# Physics

This fork of Bevy has rigid-body and soft-body physics built in, powered by
[Rapier](https://rapier.rs) 0.36. There is nothing to add to `Cargo.toml` and no plugin to
register: the `2d` and `3d` profiles (both part of Bevy's default features) include physics, and
`DefaultPlugins` runs it.

```rust
use bevy::{physics3d::prelude::*, prelude::*};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins) // physics included
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands) {
    // A collider without a `RigidBody` is fixed.
    commands.spawn((Collider::cuboid(10.0, 0.1, 10.0), Transform::default()));
    // A rigid body.
    commands.spawn((
        RigidBody::Dynamic,
        Collider::ball(0.5),
        Transform::from_xyz(0.0, 4.0, 0.0),
    ));
    // A soft body.
    commands.spawn((
        SoftBody::cuboid(Vec3::splat(0.5), 4, 4, 4),
        SoftBodyMaterial::uniform(20.0, 1.0),
        Transform::from_xyz(2.0, 4.0, 0.0),
    ));
}
```

For 2D, use `bevy::physics2d::prelude::*`.

Run the examples:

```sh
cargo run --example physics_3d
cargo run --example physics_2d
```

## Modules and features

| | 2D | 3D |
|---|---|---|
| Module | `bevy::physics2d` | `bevy::physics3d` |
| Cargo feature | `bevy_physics2d` (in the `physics_2d` collection, part of the `2d` profile) | `bevy_physics3d` (in `physics_3d`, part of `3d`) |
| Plugin in `DefaultPlugins` | `bevy::physics2d::plugin::RapierPhysicsPlugin` | `bevy::physics3d::plugin::RapierPhysicsPlugin` |

The physics types are not in `bevy::prelude`. With default features both dimensions are compiled
and both define `RigidBody`, `Collider`, `SoftBody` and so on, so a single prelude would make those
names ambiguous. Import the prelude of the dimension you use.

Extras are switched on by the Bevy features they depend on, so a headless build (a dedicated
server, a test) gets physics without the renderer:

| Bevy feature | Physics extra |
|---|---|
| `bevy_render` | colliders from meshes (`Collider::from_bevy_mesh`, `AsyncCollider`, `AsyncSceneCollider`), `SoftBodyMeshSync` |
| `bevy_gizmos_render` | `RapierDebugRenderPlugin` (not added by default) |
| `bevy_picking` | `RapierPickingPlugin` (not added by default) |
| `serialize` | serde support for the physics components |

Rapier's own options are features of the physics crates. Enable them from your game's
`Cargo.toml` by adding `bevy_physics3d` (or `bevy_physics2d`) as a dependency from the same source
as `bevy`, with only the feature you need, for example `features = ["parallel"]`,
`["enhanced-determinism"]`, `["simd8"]` or `["fem"]`.

## Configuring the plugin

Replace the default plugin settings with `DefaultPlugins.set`:

```rust
// 2D games measure in pixels: tell physics how many pixels make one meter.
App::new().add_plugins(
    DefaultPlugins.set(RapierPhysicsPlugin::<NoUserData>::pixels_per_meter(100.0)),
);

// Run physics in `FixedUpdate` instead of `PostUpdate`.
App::new().add_plugins(DefaultPlugins.set(RapierPhysicsPlugin::<NoUserData>::default().in_fixed_schedule()));
```

To use custom physics hooks (a `RapierPhysicsPlugin<MyHooks>`), disable the default one and add
yours:

```rust
App::new()
    .add_plugins(DefaultPlugins.build().disable::<RapierPhysicsPlugin>())
    .add_plugins(RapierPhysicsPlugin::<MyHooks>::default());
```

Do not add `RapierPhysicsPlugin::<NoUserData>` yourself on top of `DefaultPlugins`: it is already
there, and Bevy panics on a duplicate plugin.

## Soft bodies

Soft bodies are made of particles linked by elastic constraints, and they are simulated in the same
world as rigid bodies, so the two collide and can be jointed together. Shapes include
`SoftBody::rope`, `cloth`, `cloth_tube`, `cuboid`, `sphere`, `trimesh` and `volumetric` in 3D, and
`rope`, `disk` and `grid` in 2D; `SoftBody::map` exposes the full Rapier `SoftBodyBuilder`
(particle mass, pinned particles, cell model, self contacts…).

Useful components on a soft body entity:

- `SoftBodyMaterial`: stiffness and damping.
- `SoftBodyVolumeFactor`: inflation (pressure) of closed shapes.
- `SoftBodyAttachments`: attach particles to rigid bodies.
- `SoftBodyMeshSync`: keeps a `Mesh3d` / `Mesh2d` in sync with the particles. Add a
  `MeshMaterial3d` / `MeshMaterial2d` to render it.
- `SoftBodyState` (read-only): center of mass, sleeping, particle count.

Tearing and cutting are supported (`SoftBodyTearEvent`, `RapierContextMut::cut_soft_body`). The
full API reference is the module documentation of `bevy::physics3d::dynamics::soft_body`.

## Inspecting physics with MCP

With the `bevy_remote` feature and a `RemotePlugin`, the MCP bridge can read the physics engine's
live state (bodies, contacts, joints, soft-body particles, raycasts) and pause, step, push or cut
things. See [Physics tools](./mcp.md#physics-tools).

## How it is built

The whole physics stack is in this repository, so you can read and change any of it (see
[`vendor/README.md`](../vendor/README.md)):

- `vendor/bevy_rapier`: the Bevy integration ([`bevy_rapier`](https://github.com/dimforge/bevy_rapier)
  0.37), compiled twice as the `bevy_physics2d` and `bevy_physics3d` crates. It cannot depend on
  the `bevy` crate (that would be a dependency cycle), so `crates/bevy_physics_support` re-exports
  Bevy's subcrates under the paths it expects.
- `vendor/rapier`: the physics engine ([Rapier](https://rapier.rs) 0.36), as `rapier2d` / `rapier3d`.
- `vendor/parry`: collision detection and geometry ([Parry](https://parry.rs) 0.31), as `parry2d` /
  `parry3d`.

Only general-purpose libraries (`nalgebra`, `glamx`, hashing, containers) still come from
crates.io. `vendor/sync.sh` updates any of the three to a newer upstream release.
