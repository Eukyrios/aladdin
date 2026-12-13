# Vendored physics engine

Everything that runs the physics simulation lives in this repository, so every line of it can be
read, changed and rebuilt like the rest of the engine. All three projects are by
[Dimforge](https://dimforge.com) and licensed Apache-2.0 (see the `LICENSE-APACHE` file in each
folder). Keep those license files and this notice when redistributing.

| Folder | What it is | Upstream | Built as |
|---|---|---|---|
| `bevy_rapier/` | Bevy integration: components, plugin, sync, soft-body meshes, debug render, picking | `bevy_rapier3d` / `bevy_rapier2d` **0.37.0** | `crates/bevy_physics2d`, `crates/bevy_physics3d` |
| `rapier/` | Physics engine: rigid bodies, soft bodies, joints, solver, islands, CCD, controllers | `rapier3d` / `rapier2d` **0.36.1** | `rapier/rapier2d`, `rapier/rapier3d` |
| `parry/` | Collision detection and geometry: shapes, contacts, BVH, ray and shape casts | `parry3d` / `parry2d` **0.31.1** | `parry/parry2d`, `parry/parry3d` |

Each project's 2D and 3D crates are identical apart from a `dim2` / `dim3` feature, so each folder
holds **one** `src/`, shared by its two crates through `[lib] path = "../src/lib.rs"`. Rapier's and
Parry's regression tests are kept in their crate folders. The crates are path dependencies, not a
`[patch]`, so games built on this fork use this code too.

`vendor/` is excluded from the Bevy workspace and has its own default `rustfmt.toml`, so Bevy's
`cargo fmt --all` and `cargo clippy --workspace` leave this code in its upstream style.

Below these three, only general-purpose libraries (`nalgebra`, `glamx`, `simba`, hashing and
container crates) still come from crates.io.

## Changing the engine

Edit the code directly. Then:

```sh
# The engine's own regression tests (same for rapier2d, parry3d, parry2d):
cargo test --manifest-path vendor/rapier/rapier3d/Cargo.toml
# The Bevy integration, and the MCP physics methods:
cargo test -p bevy --test physics
cargo test -p bevy_physics_remote --features dim2,dim3
# See it:
cargo run --example physics_3d
```

Commit each change to vendored code on its own, with a message starting `vendor(rapier):`,
`vendor(parry):` or `vendor(bevy_rapier):`, and list it under *Local changes* below. That is what
keeps updates possible.

## Updating to a new upstream release

```sh
./vendor/sync.sh rapier 0.37.0        # or: parry <version>, bevy_rapier <version>
```

The script replaces that folder's `src/` (and Rapier's or Parry's tests) with the release from
crates.io and prints the release's dependency versions; bump the `version` fields and the table
above to match. If you have local changes, re-apply them afterwards with
`git log --grep 'vendor(rapier)'` and `git cherry-pick`, then run the tests above.

## Local changes

None yet: all three folders are byte-identical to the upstream releases listed above.
