# Aladdin

Aladdin is a Rust game engine built on [Bevy](https://bevy.org) 0.20, with physics built in and a way for an AI assistant to inspect and tune your game while it runs.

- **Physics out of the box.** Rigid bodies, soft bodies, joints and colliders, in 2D and 3D, from a vendored copy of [Rapier](https://rapier.rs) and [Parry](https://parry.rs). It is part of the engine's default plugins: nothing to add.
- **Live AI control.** `bevy_mcp` is an [MCP](https://modelcontextprotocol.io) server that lets an assistant list your running games, read and change their entities, resources and physics, step or pause the simulation, and launch extra copies to test against.
- **Many copies at once.** Every running game picks its own remote port and registers itself, so you can play one copy while tools or an assistant drive others.
- **Fast new projects.** Every project builds into one shared folder with the same compiler, so the engine is compiled once and a new project only compiles its own code.
- **A Windows installer** that sets up Rust, the C++ build tools and the engine, and compiles the engine once.

## Getting started

### With the installer (Windows)

Run `Aladdin-Setup-<version>.exe` (see [Building the installer](#building-the-installer)). It installs Rust and Microsoft's C++ build tools if they are missing, then compiles the engine once (roughly 30-40 minutes on a 16 GB laptop). Then, in a new terminal:

```sh
aladdin new my-game
cd my-game
aladdin run
```

A new project starts as a small platformer: A / D or the arrow keys run, Space jumps.

### From source

You need [Rust](https://rustup.rs) (games build with 1.100.1) and, on Windows, the Visual Studio C++ build tools.

```sh
git clone https://github.com/Eukyrios/aladdin
cd aladdin
cargo build --release -p aladdin      # the command-line tool
target/release/aladdin prepare        # compile the engine once (optional; the first project does it too)
target/release/aladdin new ../my-game
```

`aladdin` finds the engine from where it is installed: inside this repository (or an installed copy), or wherever `ALADDIN_ENGINE` points.

## The `aladdin` tool

| Command | What it does |
|---|---|
| `aladdin new <folder>` | Creates a game: a plain Bevy project that depends on this engine, pins the Rust version and builds into the shared folder. |
| `aladdin run [cargo args]` | Builds and plays the project in the current folder, with as many compile jobs as the free memory allows (2 GB each). |
| `aladdin build [cargo args]` | Builds without playing. |
| `aladdin prepare` | Compiles the engine once, for every project. The installer runs it. |
| `aladdin rust-version` | Prints the Rust version games build with. |

The shared build folder is `%LOCALAPPDATA%\Aladdin\target` on Windows and `~/.local/share/Aladdin/target` elsewhere. A project's `.cargo/config.toml` points there; delete that file to give a project its own.

## Physics

The physics lives in `bevy::physics2d` and `bevy::physics3d` (Rapier's API, on Bevy's own `Vec2` / `Vec3`), and the default plugins add it. A falling box:

```rust
use bevy::physics3d::prelude::*;
use bevy::prelude::*;

fn setup(mut commands: Commands) {
    commands.spawn((Collider::cuboid(10.0, 0.1, 10.0), Transform::default()));
    commands.spawn((
        RigidBody::Dynamic,
        Collider::cuboid(0.5, 0.5, 0.5),
        Transform::from_xyz(0.0, 4.0, 0.0),
    ));
}
```

See [docs/physics.md](docs/physics.md) and the examples in [examples/physics](examples/physics) (`cargo run --example physics_3d`).

## Live AI control

Games made with `aladdin new` include Bevy's remote protocol. `bevy_mcp` connects an assistant to them over [MCP](https://modelcontextprotocol.io): reading the world, editing components and resources, physics queries (raycasts, contacts, joints, soft bodies), stepping and pausing physics, and launching, listing and stopping game copies. Tools that change the game are off unless `BEVY_MCP_ENABLE_WRITES=true`. See [docs/mcp.md](docs/mcp.md).

## Building the installer

On Windows, from this repository:

```powershell
powershell -ExecutionPolicy Bypass -File installer\build.ps1
```

It compiles `aladdin` and `bevy_mcp`, stages the engine source, and packs `installer\out\Aladdin-Setup-<version>.exe` with [Inno Setup](https://jrsoftware.org/isinfo.php) (installed with winget if missing).

## Repository layout

| Path | Contents |
|---|---|
| `crates/` | The engine: Bevy's crates, plus `bevy_physics2d` / `bevy_physics3d` (physics), `bevy_physics_remote` (physics over the remote protocol) and `bevy_mcp` (the MCP server). |
| `vendor/` | Rapier, Parry and bevy_rapier, unmodified (see [vendor/README.md](vendor/README.md)). |
| `tools/aladdin/` | The `aladdin` command-line tool and the new-project template. |
| `installer/` | The Windows installer. |
| `examples/`, `docs/` | Bevy's examples and docs, plus the physics ones. |

## Credits and license

Aladdin is a fork of [Bevy](https://github.com/bevyengine/bevy) 0.20.0 (its original README is in [docs/BEVY_README.md](docs/BEVY_README.md)), and includes [Rapier and Parry](https://github.com/dimforge) by Dimforge and [bevy_rapier](https://github.com/dimforge/bevy_rapier).

Aladdin is dual-licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option, like Bevy. Rapier and Parry are Apache-2.0; their license files are in `vendor/`.
