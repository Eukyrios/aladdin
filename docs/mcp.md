# MCP

The MCP bridge (`crates/bevy_mcp`) lets an AI assistant inspect and control a running Bevy app, and
read, edit and build the engine and game source. It has full access to:

- **The running app**: every reflected component, resource and asset; spawning, despawning and
  editing entities; events and messages.
- **The physics engine**: its live internal state and its operations (see [Physics tools](#physics-tools)).
- **The source**: the whole engine workspace, which includes the physics engine itself (Rapier and
  Parry, in [`vendor/`](../vendor/README.md)), and your game's workspace; plus `cargo check`,
  `build` and `test`.

## Connecting an MCP client

The MCP bridge is a separate stdio process. The running Bevy app must be built with the `bevy_remote` feature and enable the Remote Protocol HTTP transport:

```rust
use bevy::{
    prelude::*,
    remote::{RemotePlugin, http::RemoteHttpPlugin},
};

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_plugins((RemotePlugin::default(), RemoteHttpPlugin::default()))
        .run();
}
```

`RemoteHttpPlugin` listens on `127.0.0.1:15702` by default. Keep it bound to loopback: the MCP bridge sends runtime read and write requests to this endpoint.

The bridge provides tools to inspect reflected components/resources and assets, query entities, spawn or despawn entities, insert/remove/mutate reflected components and resources, mutate reflected asset fields, and trigger events or write messages. This supports live edits to registered assets such as PBR materials, but does not expose arbitrary private engine state or local Rust variables. Asset IDs are runtime-specific; list assets first, and check its `truncated` flag before assuming the result is complete. It also lists, reads, creates, and edits files under either the engine or project workspace, and can run fixed `cargo check`, `cargo build`, and `cargo test` commands. File paths are relative to the selected workspace root; absolute paths and `..` segments are rejected. File creation does not overwrite existing files, and edits require one unique exact-text match. There is no file-delete tool.

All runtime mutations, file writes, and Cargo commands are disabled by default. Enable them by setting `BEVY_MCP_ENABLE_WRITES=true` in the MCP server environment. Cargo builds and tests can execute build scripts and test code from the selected workspace. `BEVY_ENGINE_ROOT` selects the engine workspace and defaults to this Bevy checkout. `BEVY_PROJECT_ROOT` selects the game workspace and defaults to the MCP process working directory. Configure the project root explicitly when it differs from the engine checkout.

The server marks mutating tools as destructive, but MCP annotations are advisory and the server cannot force a human approval prompt. Keep per-call approval enabled in the MCP client and do not auto-approve these tools. The environment gate is an additional opt-in, not a substitute for client approval.

Run the MCP server from the Bevy workspace:

```sh
cargo run --quiet -p bevy_mcp
```

This repository includes a Copilot MCP configuration at [`.mcp.json`](../.mcp.json). It uses the open workspace as both roots by default. When opening the game workspace, set `BEVY_ENGINE_ROOT` in the environment that launches VS Code to the absolute path of this Bevy checkout; set `BEVY_PROJECT_ROOT` if the project root differs from the open workspace. Keep `BEVY_MCP_ENABLE_WRITES` set to `"true"` only when you want write tools available, and retain per-call approval prompts.

The bridge connects only to `http://127.0.0.1`; set `BEVY_BRP_PORT` if the app uses a different local port. Requests to the running app are capped at 512 KiB, file contents at 1 MiB, and directory listings at 200 entries.

## Physics tools

Reflection shows the physics *components* (velocity, damping, friction…). These tools go further:
they read the physics engine's own state and call its operations. They are served by
`bevy_physics_remote`, which `DefaultPlugins` includes when the app has the `bevy_remote` feature;
it registers its methods once a `RemotePlugin` is added, as in the snippet above. Every tool takes
`dimension`: `"3d"` (default) or `"2d"`.

| Tool | Reads or changes |
|---|---|
| `bevy_physics_world` | Paused or running, gravity, timestep, counts, last update's timings |
| `bevy_physics_body` | A rigid body's engine state: pose, velocities, mass, sleeping, forces, colliders |
| `bevy_physics_collider` | A collider's shape, material, groups, bounding box |
| `bevy_physics_contacts` | Touching pairs with normals, contact points and impulses |
| `bevy_physics_joints` | Impulse and multibody joints with their data and impulses |
| `bevy_physics_soft_body` | A soft body's particles (positions, velocities), mass, volume |
| `bevy_physics_raycast` | First collider hit by a ray |
| `bevy_physics_configure` *(write)* | Pause or resume physics, change gravity |
| `bevy_physics_step` *(write)* | Advance paused physics by N frames |
| `bevy_physics_apply_impulse` *(write)* | Push or spin a rigid body |
| `bevy_physics_cut_soft_body` *(write)* | Cut a soft body along a segment (2D) or triangle (3D) |

Write tools follow the same rule as the others: they are refused unless
`BEVY_MCP_ENABLE_WRITES=true`. A typical debugging loop is: pause, step one frame at a time, and read
`bevy_physics_contacts` and `bevy_physics_body` after each step. To change the engine itself, edit
`vendor/rapier` (or `vendor/parry`) with the file tools, then run `bevy_cargo_test` on the engine
workspace with package `bevy_physics_remote` or `bevy`.
