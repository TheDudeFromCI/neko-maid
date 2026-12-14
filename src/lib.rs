#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;

pub mod asset;
pub mod compile;
pub mod lang;
pub(crate) mod render;
pub(crate) mod runtime;
pub mod tree;
pub mod value;
pub mod view;
pub mod world;

pub use render::input::{NekoFocus, UnderPointer};

/// Commonly used types.
pub mod prelude {
    pub use crate::NekoMaidPlugin;
    pub use crate::asset::NekoMaidUI;
    pub use crate::tree::{NekoElement, NekoEvent, NekoPointerTransparent, NekoUITree};
    pub use crate::value::Value;
    pub use crate::view::{Neko3dView, Neko3dViewReady};
    pub use crate::world::{Neko3dAnchor, Neko3dUITree};
}

/// The NekoMaid plugin.
///
/// Loads `.neko_ui` assets and renders every [`tree::NekoUITree`] and
/// [`world::Neko3dUITree`].
pub struct NekoMaidPlugin;

impl Plugin for NekoMaidPlugin {
    fn build(&self, app: &mut App) {
        view::register_static_views(app);

        // The widgets imported with `import "neko://<name>";`.
        bevy::asset::embedded_asset!(app, "widgets/progress-bar.neko_ui");
        bevy::asset::embedded_asset!(app, "widgets/loading-spinner.neko_ui");
        bevy::asset::embedded_asset!(app, "widgets/tooltip.neko_ui");
        bevy::asset::embedded_asset!(app, "widgets/number-spinner.neko_ui");
        bevy::asset::embedded_asset!(app, "widgets/selector.neko_ui");
        bevy::asset::embedded_asset!(app, "widgets/dropdown.neko_ui");
        bevy::asset::embedded_asset!(app, "widgets/tree-view.neko_ui");
        bevy::asset::embedded_asset!(app, "widgets/scroll-pane.neko_ui");

        app.init_asset::<asset::NekoMaidUI>()
            .init_asset_loader::<asset::NekoMaidAssetLoader>()
            .add_message::<tree::NekoEvent>()
            .add_message::<KeyboardInput>()
            .add_message::<MouseWheel>()
            .init_resource::<NekoFocus>()
            .init_resource::<render::scroll::ScrollDragState>()
            .init_resource::<render::input::UnderPointer>()
            .add_systems(
                Update,
                (
                    render::asset_events,
                    render::build_trees,
                    render::input::pointer,
                    render::input::slider_drag,
                    render::input::text_input,
                    render::scroll::wheel_scroll,
                    render::scroll::scrollbar_drag,
                    render::scroll::drag_scroll,
                    render::input::save_scroll,
                    render::update_trees,
                    render::apply_props,
                    render::input::pointer_transparency,
                    render::scroll::scrollbars,
                    render::scroll::follow_content,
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
