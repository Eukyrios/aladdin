//! Internal compatibility layer that lets the vendored Rapier bindings use Bevy subcrates
//! without depending on the Bevy umbrella crate.
#![no_std]

pub use bevy_app as app;
pub use bevy_diagnostic as diagnostic;
pub use bevy_ecs as ecs;
pub use bevy_input as input;
pub use bevy_math as math;
pub use bevy_platform as platform;
pub use bevy_ptr as ptr;
pub use bevy_reflect as reflect;
pub use bevy_shape as shape;
pub use bevy_tasks as tasks;
pub use bevy_time as time;
pub use bevy_transform as transform;
pub use bevy_utils as utils;

#[cfg(feature = "std")]
mod minimal_plugins {
    use bevy_app::plugin_group;

    plugin_group! {
        /// The minimal plugins needed to run a Bevy application.
        pub struct MinimalPlugins {
            bevy_app:::TaskPoolPlugin,
            bevy_diagnostic:::FrameCountPlugin,
            bevy_time:::TimePlugin,
            bevy_app:::ScheduleRunnerPlugin,
        }
    }
}

#[cfg(feature = "std")]
pub use minimal_plugins::MinimalPlugins;

#[cfg(feature = "bevy_asset")]
pub use bevy_asset as asset;
#[cfg(feature = "bevy_camera")]
pub use bevy_camera as camera;
#[cfg(feature = "bevy_color")]
pub use bevy_color as color;
#[cfg(feature = "bevy_core_pipeline")]
pub use bevy_core_pipeline as core_pipeline;
#[cfg(feature = "bevy_gizmos")]
pub use bevy_gizmos as gizmos;
#[cfg(feature = "bevy_image")]
pub use bevy_image as image;
#[cfg(feature = "bevy_light")]
pub use bevy_light as light;
#[cfg(feature = "bevy_material")]
pub use bevy_material as material;
#[cfg(feature = "bevy_mesh")]
pub use bevy_mesh as mesh;
#[cfg(feature = "bevy_pbr")]
pub use bevy_pbr as pbr;
#[cfg(feature = "bevy_picking")]
pub use bevy_picking as picking;
#[cfg(feature = "bevy_render")]
pub use bevy_render as render;
#[cfg(feature = "bevy_shader")]
pub use bevy_shader as shader;
#[cfg(feature = "bevy_sprite")]
pub use bevy_sprite as sprite;
#[cfg(feature = "bevy_window")]
pub use bevy_window as window;
#[cfg(feature = "bevy_world_serialization")]
pub use bevy_world_serialization as world_serialization;

/// Common Bevy types used by the physics integrations.
pub mod prelude {
    pub use crate::{
        app::prelude::*, ecs::prelude::*, input::prelude::*, math::prelude::*,
        platform::prelude::*, reflect::prelude::*, shape::prelude::*, time::prelude::*,
        transform::prelude::*, utils::prelude::*,
    };

    #[cfg(feature = "std")]
    pub use crate::MinimalPlugins;
    pub use bevy_derive::{bevy_main, Deref, DerefMut};

    #[cfg(feature = "bevy_asset")]
    pub use crate::asset::prelude::*;
    #[cfg(feature = "bevy_camera")]
    pub use crate::camera::prelude::*;
    #[cfg(feature = "bevy_color")]
    pub use crate::color::prelude::*;
    #[cfg(feature = "bevy_gizmos")]
    pub use crate::gizmos::prelude::*;
    #[cfg(feature = "bevy_image")]
    pub use crate::image::prelude::*;
    #[cfg(feature = "bevy_mesh")]
    pub use crate::mesh::prelude::*;
    #[cfg(feature = "bevy_pbr")]
    pub use crate::pbr::prelude::*;
    #[cfg(feature = "bevy_picking")]
    pub use crate::picking::prelude::*;
    #[cfg(feature = "bevy_render")]
    pub use crate::render::prelude::*;
    #[cfg(feature = "bevy_sprite")]
    pub use crate::sprite::prelude::*;
    #[cfg(feature = "bevy_world_serialization")]
    pub use crate::world_serialization::prelude::*;
}
