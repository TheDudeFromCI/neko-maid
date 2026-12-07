//! UI trees that float in the 3D world, such as name plates and health bars.

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use bevy::transform::helper::TransformHelper;

use crate::asset::NekoMaidUI;
use crate::tree::NekoUITree;
use crate::value::Value;
use crate::view::Neko3dViewCamera;

/// What a [`Neko3dUITree`] is attached to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Neko3dAnchor {
    /// Follows an entity's position. The UI tree is despawned when the
    /// entity is despawned.
    Entity(Entity),
    /// A fixed position in world space.
    Position(Vec3),
}

/// A NekoMaid UI tree that floats in the 3D world, such as a health bar above
/// an entity's head.
///
/// The UI is drawn as a billboard: it always faces the camera and is never
/// skewed by perspective, but it moves with its anchor and shrinks with
/// distance and the camera's field of view, as if it were an object in the
/// world. It is drawn above the 3D scene (it is not hidden behind other
/// objects) and below regular screen space UI. Closer trees are drawn above
/// farther ones.
///
/// Spawning a `Neko3dUITree` also adds the [`NekoUITree`] that runs the UI.
/// Query for [`NekoUITree`] to set variables or emit events, exactly as with
/// a screen space tree.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use neko_maid::prelude::*;
/// fn setup(asset_server: Res<AssetServer>, mut commands: Commands) {
///     let goblin = commands.spawn(Transform::from_xyz(2.0, 0.0, 0.0)).id();
///     commands.spawn(
///         Neko3dUITree::new(asset_server.load("hp_bar.neko_ui"))
///             .following(goblin)
///             .with_offset(Vec3::Y * 1.5)
///             .with_var("name", "Goblin"),
///     );
/// }
/// ```
///
/// The camera used is the active [`Camera3d`] with the highest order, excluding
/// [`crate::view::Neko3dView`] cameras, unless one is chosen with
/// [`Neko3dUITree::with_camera`]. The UI itself is
/// rendered by the default UI camera; if that is a different camera, add a
/// [`UiTargetCamera`] to the tree entity.
#[derive(Component)]
#[component(on_insert = Self::on_insert)]
pub struct Neko3dUITree {
    /// What the UI is attached to.
    pub anchor: Neko3dAnchor,
    /// An offset from the anchor, in world space.
    pub offset: Vec3,
    /// The point of the UI placed at the anchor, from `(0, 0)` (top left) to
    /// `(1, 1)` (bottom right). Default: `(0.5, 1)`, bottom center, so the UI
    /// sits above the anchor.
    pub pivot: Vec2,
    /// The size of one UI pixel in world units. Default: `0.01`, so a `200px`
    /// wide UI is two world units wide.
    pub units_per_pixel: f32,
    /// The smallest scale the UI is drawn at. Default: `0`.
    pub min_scale: f32,
    /// The largest scale the UI is drawn at. Default: infinite.
    pub max_scale: f32,
    /// The camera the UI is projected with. `None` uses the active
    /// [`Camera3d`] with the highest order, excluding 3D view cameras.
    pub camera: Option<Entity>,
    /// The tree, until it is inserted next to this component.
    tree: Option<NekoUITree>,
}

impl Neko3dUITree {
    /// Creates a new 3D tree for the given asset, anchored at the origin.
    pub fn new(asset: Handle<NekoMaidUI>) -> Self {
        Self {
            anchor: Neko3dAnchor::Position(Vec3::ZERO),
            offset: Vec3::ZERO,
            pivot: Vec2::new(0.5, 1.0),
            units_per_pixel: 0.01,
            min_scale: 0.0,
            max_scale: f32::INFINITY,
            camera: None,
            tree: Some(NekoUITree::new(asset)),
        }
    }

    /// Attaches the UI to an entity. The UI tree is despawned when the entity
    /// is despawned.
    pub fn following(mut self, entity: Entity) -> Self {
        self.anchor = Neko3dAnchor::Entity(entity);
        self
    }

    /// Places the UI at a fixed position in world space.
    pub fn at(mut self, position: Vec3) -> Self {
        self.anchor = Neko3dAnchor::Position(position);
        self
    }

    /// Sets the offset from the anchor, in world space.
    pub fn with_offset(mut self, offset: Vec3) -> Self {
        self.offset = offset;
        self
    }

    /// Sets the point of the UI placed at the anchor. See
    /// [`Neko3dUITree::pivot`].
    pub fn with_pivot(mut self, pivot: Vec2) -> Self {
        self.pivot = pivot;
        self
    }

    /// Sets the size of one UI pixel in world units.
    pub fn with_units_per_pixel(mut self, units: f32) -> Self {
        self.units_per_pixel = units;
        self
    }

    /// Limits the scale the UI is drawn at, so it stays readable from afar
    /// and does not fill the screen up close.
    pub fn with_scale_limits(mut self, min: f32, max: f32) -> Self {
        self.min_scale = min;
        self.max_scale = max;
        self
    }

    /// Sets the camera the UI is projected with.
    pub fn with_camera(mut self, camera: Entity) -> Self {
        self.camera = Some(camera);
        self
    }

    /// Sets a global variable of the tree before it is spawned. Afterwards,
    /// use [`NekoUITree::set_var`].
    pub fn with_var(mut self, name: &str, value: impl Into<Value>) -> Self {
        if let Some(tree) = &mut self.tree {
            tree.set_var(name, value);
        }
        self
    }

    /// Inserts the tree next to the component.
    fn on_insert(mut world: DeferredWorld, ctx: HookContext) {
        let tree = world
            .get_mut::<Self>(ctx.entity)
            .and_then(|mut t| t.tree.take());
        if let Some(tree) = tree {
            world.commands().entity(ctx.entity).insert(tree);
        }
    }

    /// Returns the anchor position in world space.
    fn anchor_position(&self, transforms: &TransformHelper) -> Option<Vec3> {
        let base = match self.anchor {
            Neko3dAnchor::Position(p) => p,
            Neko3dAnchor::Entity(e) => transforms.compute_global_transform(e).ok()?.translation(),
        };
        Some(base + self.offset)
    }
}

/// Moves and scales 3D trees to follow their anchors.
///
/// Runs before UI layout, so it computes the transforms of anchors and
/// cameras itself instead of reading last frame's [`GlobalTransform`].
#[allow(clippy::type_complexity)]
pub(crate) fn position_trees(
    mut trees: Query<(
        Entity,
        &Neko3dUITree,
        &mut Node,
        &mut UiTransform,
        &mut Visibility,
        &mut ZIndex,
        &ComputedNode,
    )>,
    cameras: Query<(Entity, &Camera), (With<Camera3d>, Without<Neko3dViewCamera>)>,
    all_cameras: Query<&Camera>,
    entities: Query<()>,
    transforms: TransformHelper,
    ui_scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    let ui_scale = ui_scale.map_or(1.0, |s| s.0);
    let default_camera = cameras
        .iter()
        .filter(|(_, c)| c.is_active)
        .max_by_key(|(_, c)| c.order)
        .map(|(e, _)| e);

    for (entity, tree, mut node, mut ui_transform, mut visibility, mut z_index, computed) in
        &mut trees
    {
        if let Neko3dAnchor::Entity(target) = tree.anchor
            && !entities.contains(target)
        {
            commands.entity(entity).try_despawn();
            continue;
        }

        let placement = (|| {
            let cam_entity = tree.camera.or(default_camera)?;
            let camera = all_cameras.get(cam_entity).ok()?;
            let cam_transform = transforms.compute_global_transform(cam_entity).ok()?;
            let anchor = tree.anchor_position(&transforms)?;

            let depth = (anchor - cam_transform.translation()).dot(*cam_transform.forward());
            if depth <= 0.0 {
                return None;
            }
            let screen = camera.world_to_viewport(&cam_transform, anchor).ok()?;
            // How many pixels one world unit covers at the anchor's depth.
            // This accounts for distance, field of view, orthographic scale
            // and window size alike.
            let up = camera
                .world_to_viewport(&cam_transform, anchor + *cam_transform.up())
                .ok()?;
            let pixels_per_unit = screen.distance(up);
            let scale = (pixels_per_unit * tree.units_per_pixel / ui_scale)
                .clamp(tree.min_scale, tree.max_scale.max(tree.min_scale));
            Some((screen / ui_scale, scale, depth))
        })();

        let Some((pos, scale, depth)) = placement else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);

        // UI layout rounds positions to whole physical pixels, which would
        // make the UI jitter as it moves. Place the node on the pixel at or
        // before the anchor, and move it the rest of the way with
        // `UiTransform`, which is not rounded.
        let logical_per_physical = computed.inverse_scale_factor;
        let physical = pos / logical_per_physical;
        let whole = physical.floor() * logical_per_physical;
        let fraction = pos - whole;
        let (left, top) = (Val::Px(whole.x), Val::Px(whole.y));
        if node.position_type != PositionType::Absolute || node.left != left || node.top != top {
            node.position_type = PositionType::Absolute;
            node.left = left;
            node.top = top;
        }

        // The node's top left corner is at the anchor. `UiTransform` scales
        // around the node's center, so move the pivot back onto the anchor.
        // Percentages are relative to the node's size, so the pivot is exact
        // even when the size changes this frame. The sub-pixel fraction uses
        // last frame's size, which is off by a negligible amount if the size
        // changed.
        let size = computed.size * logical_per_physical;
        let fraction = Vec2::select(size.cmpgt(Vec2::ZERO), fraction / size, Vec2::ZERO);
        let shift = -100.0 * (0.5 + scale * (tree.pivot - 0.5) - fraction);
        ui_transform.set_if_neq(UiTransform {
            translation: Val2::percent(shift.x, shift.y),
            scale: Vec2::splat(scale),
            rotation: Rot2::IDENTITY,
        });

        // Closer trees are drawn on top; all are below screen space UI.
        let z = -((depth * 100.0).min(1.0e9) as i32) - 1;
        z_index.set_if_neq(ZIndex(z));
    }
}
