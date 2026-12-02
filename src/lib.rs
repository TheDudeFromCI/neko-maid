#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

use bevy::input::gamepad::GamepadButtonStateChangedEvent;
use bevy::input::keyboard::{KeyboardFocusLost, KeyboardInput};
use bevy::prelude::*;

pub mod asset;
pub mod compile;
pub mod lang;
pub(crate) mod render;
pub(crate) mod runtime;
pub mod tree;
pub mod value;
pub mod world;

pub use render::{input::NekoFocus, navigation::NekoNavigation};

/// Commonly used types.
pub mod prelude {
    pub use crate::NekoMaidPlugin;
    pub use crate::NekoNavigation;
    pub use crate::asset::NekoMaidUI;
    pub use crate::tree::{NekoElement, NekoEvent, NekoUITree};
    pub use crate::value::Value;
    pub use crate::world::{Neko3dAnchor, Neko3dUITree};
}

/// The NekoMaid plugin.
///
/// Loads `.neko_ui` assets and renders every [`tree::NekoUITree`] and
/// [`world::Neko3dUITree`].
pub struct NekoMaidPlugin;

impl Plugin for NekoMaidPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<asset::NekoMaidUI>()
            .init_asset_loader::<asset::NekoMaidAssetLoader>()
            .add_message::<tree::NekoEvent>()
            .add_message::<KeyboardInput>()
            .add_message::<KeyboardFocusLost>()
            .add_message::<GamepadButtonStateChangedEvent>()
            .init_resource::<NekoFocus>()
            .init_resource::<render::navigation::NavigationState>()
            .add_systems(
                Update,
                (
                    render::asset_events,
                    render::build_trees,
                    render::input::interactions,
                    render::input::slider_drag,
                    render::input::text_input,
                    render::update_trees,
                    render::navigation::prepare,
                    render::navigation::navigate,
                    render::apply_props,
                )
                    .chain()
                    .in_set(NekoMaidSystems),
            )
            .add_systems(
                PostUpdate,
                world::position_trees
                    .after(bevy::camera::CameraUpdateSystems)
                    .before(bevy::ui::UiSystems::Layout),
            );
    }
}

/// The system set containing all NekoMaid systems.
///
/// Systems that set variables or emit events should run before this set to
/// have their changes rendered in the same frame. Systems that read
/// [`tree::NekoEvent`] messages should run after it.
#[derive(Debug, SystemSet, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NekoMaidSystems;
