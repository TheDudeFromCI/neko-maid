//! Render 3D meshes into a texture for use in a NekoMaid `img` element.

use bevy::camera::RenderTarget;
use bevy::camera::visibility::{Layer, RenderLayers};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

mod static_view;

pub use static_view::Neko3dViewReady;
pub(crate) use static_view::register_static_views;

/// A texture and a dedicated render layer for displaying a live 3D view in the UI.
///
/// Spawn the [`Self::camera`] bundle with the desired camera transform and
/// add [`Self::layers`] to each mesh and light in the view. Pass [`Self::image`]
/// to a NekoMaid variable bound to the `src` property of an `img` element.
///
/// Use a distinct nonzero layer for each independent view. Bevy cameras and
/// meshes on the default layer (0) are isolated from these views. If you use
/// custom world layers, reserve distinct layers for your UI views.
pub struct Neko3dView {
    image: Handle<Image>,
    layers: RenderLayers,
}

impl Neko3dView {
    /// Creates a render target of `size` physical pixels for the given layer.
    ///
    /// The texture resolution is independent of the image element's layout size.
    /// Layers above 63 are supported.
    ///
    /// # Panics
    ///
    /// Panics if either dimension is zero or if `layer` is the default layer (0).
    pub fn new(images: &mut Assets<Image>, size: UVec2, layer: Layer) -> Self {
        assert!(
            size.x > 0 && size.y > 0,
            "3D view dimensions must be positive"
        );
        assert_ne!(
            layer, 0,
            "3D views need a layer other than the default layer"
        );

        let image = images.add(Image::new_target_texture(
            size.x,
            size.y,
            TextureFormat::Rgba8Unorm,
            Some(TextureFormat::Rgba8UnormSrgb),
        ));
        Self {
            image,
            layers: RenderLayers::none().with(layer),
        }
    }

    /// Returns the texture handle to bind to an `img` element's `src` property.
    pub fn image(&self) -> Handle<Image> {
        self.image.clone()
    }

    /// Returns the render layers to insert on each mesh or light in this view.
    pub fn layers(&self) -> RenderLayers {
        self.layers.clone()
    }

    /// Returns a bundle for the offscreen camera. Spawn it once per view.
    ///
    /// The camera clears to transparent and renders at order `-1`, ahead of
    /// the default screen camera at order `0`. If you customize the screen
    /// camera's order, keep this camera's order lower so the UI samples the
    /// latest render.
    pub fn camera(&self) -> impl Bundle + use<> {
        (
            Neko3dViewCamera,
            Camera3d::default(),
            Camera {
                order: -1,
                clear_color: Color::NONE.into(),
                ..default()
            },
            RenderTarget::Image(self.image().into()),
            self.layers(),
        )
    }

    /// Renders a temporary scene once and retains its texture in [`Self::image`].
    ///
    /// `spawn_scene` adds the meshes and lights as children of the temporary
    /// scene. Give them [`Self::layers`], including any renderable descendants.
    /// Use a fresh view and keep its layer exclusive until [`Neko3dViewReady`].
    /// The returned entity identifies the scene in that message and can be
    /// despawned to cancel an outstanding capture.
    ///
    /// Spawn the complete scene before requesting a capture. For an async
    /// scene, wait for its entity hierarchy to be ready first. The capture
    /// waits for at least one visible mesh and all visible meshes to be ready
    /// in the renderer. It uses the default forward 3D camera pipeline.
    pub fn spawn_once(
        &self,
        commands: &mut Commands,
        camera_transform: Transform,
        spawn_scene: impl FnOnce(&mut ChildSpawnerCommands),
    ) -> Entity {
        static_view::spawn(self, commands, camera_transform, spawn_scene)
    }
}

/// Identifies offscreen cameras so they do not become the default billboard camera.
#[derive(Component)]
pub(crate) struct Neko3dViewCamera;
