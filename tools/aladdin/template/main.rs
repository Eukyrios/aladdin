//! {{name}}: an Aladdin game. `aladdin run` (or `cargo run`) plays it.

use bevy::prelude::*;
use bevy::remote::{RemotePlugin, http::RemoteHttpPlugin};

mod level;
mod platformer;

fn main() -> AppExit {
    App::new()
        // Physics is part of the engine's default plugins.
        .add_plugins(DefaultPlugins)
        // Lets tools and the AI (through the MCP bridge) read and change the
        // running game. Each running copy picks its own port.
        .add_plugins((RemotePlugin::default(), RemoteHttpPlugin::default()))
        .add_plugins((platformer::PlatformerPlugin, level::LevelPlugin))
        .run()
}
