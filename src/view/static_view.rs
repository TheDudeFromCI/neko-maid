//! Hand off a completed render from Bevy's render world to the main world.

use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

use bevy::camera::RenderTarget;
use bevy::core_pipeline::{
    core_3d::{AlphaMask3d, Opaque3d, Transparent3d},
    schedule::camera_driver,
};
use bevy::ecs::system::SystemParam;
use bevy::pbr::{PreprocessBindGroups, PreprocessPipelines};
use bevy::prelude::*;
use bevy::render::{
    RenderApp,
    batching::gpu_preprocessing::GpuPreprocessingSupport,
    camera::SortedCameras,
    extract_component::{ExtractComponent, ExtractComponentPlugin},
    render_phase::{
        BinnedPhaseItem, CachedRenderPipelinePhaseItem, SortedPhaseItem, ViewBinnedRenderPhases,
        ViewSortedRenderPhases,
    },
    render_resource::{CachedRenderPipelineId, PipelineCache},
    renderer::{RenderGraph, RenderGraphSystems, RenderQueue},
    sync_world::MainEntityHashSet,
    view::{
        ExtractedView, NoIndirectDrawing, RenderVisibleEntities, RetainedViewEntity, ViewTarget,
    },
};

use super::Neko3dView;

/// A static view finished rendering and its temporary scene has been released.
#[derive(Debug, Clone, Message)]
pub struct Neko3dViewReady {
    /// The now-despawned scene entity returned by [`Neko3dView::spawn_once`].
    pub scene: Entity,
    /// The frozen texture, ready to bind to an image source.
    pub image: Handle<Image>,
}

const PENDING: u8 = 0;
const SUBMITTED: u8 = 1;
const READY: u8 = 2;

#[derive(Component, Clone, ExtractComponent, Default)]
#[extract_app(RenderApp)]
struct StaticView(Arc<AtomicU8>);

pub(super) fn spawn(
    view: &Neko3dView,
    commands: &mut Commands,
    transform: Transform,
    spawn_scene: impl FnOnce(&mut ChildSpawnerCommands),
) -> Entity {
    commands
        .spawn((Transform::IDENTITY, Visibility::Inherited))
        .with_children(|scene| {
            scene.spawn((
                view.camera(),
                transform,
                StaticView::default(),
                NoIndirectDrawing,
            ));
            spawn_scene(scene);
        })
        .id()
}

pub(crate) fn register_static_views(app: &mut App) {
    app.add_message::<Neko3dViewReady>()
        .add_systems(PreUpdate, release_ready_scenes);

    if app.get_sub_app_mut(RenderApp).is_some() {
        app.add_plugins(ExtractComponentPlugin::<StaticView>::default());
        app.sub_app_mut(RenderApp).add_systems(
            RenderGraph,
            (
                select_ready_views
                    .in_set(RenderGraphSystems::Render)
                    .before(camera_driver),
                confirm_submission.in_set(RenderGraphSystems::Finish),
            ),
        );
    }
}

fn release_ready_scenes(
    views: Query<(&StaticView, &ChildOf, &RenderTarget)>,
    mut commands: Commands,
) {
    for (view, parent, target) in &views {
        if view.0.load(Ordering::Acquire) == READY
            && let Some(image) = target.as_image()
        {
            let scene = parent.parent();
            commands.entity(scene).try_despawn();
            commands.write_message(Neko3dViewReady {
                scene,
                image: image.clone(),
            });
        }
    }
}

#[derive(SystemParam)]
struct MeshPhases<'w> {
    opaque: Res<'w, ViewBinnedRenderPhases<Opaque3d>>,
    masked: Res<'w, ViewBinnedRenderPhases<AlphaMask3d>>,
    transparent: Res<'w, ViewSortedRenderPhases<Transparent3d>>,
    preprocess: Option<Res<'w, PreprocessPipelines>>,
    gpu_support: Res<'w, GpuPreprocessingSupport>,
}

// Run the camera only after its visible meshes have reached render phases
// with compiled pipelines. An extracted camera can exist while the target
// image, meshes, materials, or shaders are still being prepared.
fn select_ready_views(
    mut cameras: ResMut<SortedCameras>,
    static_views: Query<&StaticView>,
    views: Query<
        (
            &ExtractedView,
            &RenderVisibleEntities,
            Has<PreprocessBindGroups>,
        ),
        With<ViewTarget>,
    >,
    phases: MeshPhases,
    cache: Res<PipelineCache>,
    mut prepared: Local<MainEntityHashSet>,
) {
    if static_views.is_empty() {
        return;
    }
    let preprocessing_ready = phases
        .preprocess
        .as_ref()
        .is_none_or(|pipelines| preprocess_ready(pipelines, &phases.gpu_support, &cache));
    cameras.0.retain(|camera| {
        let Ok(request) = static_views.get(camera.entity) else {
            return true;
        };
        if request.0.load(Ordering::Acquire) != PENDING || !preprocessing_ready {
            return false;
        }
        let Ok((view, visible, has_preprocess_bind_groups)) = views.get(camera.entity) else {
            return false;
        };
        if phases.preprocess.is_some() && !has_preprocess_bind_groups {
            return false;
        }
        let Some(meshes) = visible.get::<Mesh3d>() else {
            return false;
        };
        if meshes.entities_cpu_culling.is_empty() && meshes.entities_gpu_culling.is_empty() {
            return false;
        }

        let view = &view.retained_view_entity;
        prepared.clear();
        collect_binned(
            &phases.opaque,
            view,
            &cache,
            |key| key.pipeline,
            &mut prepared,
        );
        collect_binned(
            &phases.masked,
            view,
            &cache,
            |key| key.pipeline,
            &mut prepared,
        );
        collect_sorted(&phases.transparent, view, &cache, &mut prepared);

        meshes
            .entities_cpu_culling
            .iter()
            .map(|(_, entity)| entity)
            .chain(meshes.entities_gpu_culling.keys())
            .all(|entity| prepared.contains(entity))
    });
}

// Bevy's DrawMesh skips draws until these compute pipelines are ready, even
// for a direct-draw camera on hardware that supports indirect drawing.
fn preprocess_ready(
    pipelines: &PreprocessPipelines,
    support: &GpuPreprocessingSupport,
    cache: &PipelineCache,
) -> bool {
    let ready = |id: Option<_>| id.and_then(|id| cache.get_compute_pipeline(id)).is_some();
    let direct = ready(pipelines.direct_preprocess.pipeline_id)
        && ready(pipelines.gpu_frustum_culling_preprocess.pipeline_id);
    if !direct || !support.is_culling_supported() {
        return direct;
    }

    [
        pipelines.early_gpu_occlusion_culling_preprocess.pipeline_id,
        pipelines.late_gpu_occlusion_culling_preprocess.pipeline_id,
        pipelines
            .gpu_frustum_culling_build_indexed_indirect_params
            .pipeline_id,
        pipelines
            .gpu_frustum_culling_build_non_indexed_indirect_params
            .pipeline_id,
    ]
    .into_iter()
    .all(ready)
        && [
            &pipelines.early_phase,
            &pipelines.late_phase,
            &pipelines.main_phase,
        ]
        .into_iter()
        .all(|phase| {
            ready(phase.reset_indirect_batch_sets.pipeline_id)
                && ready(
                    phase
                        .gpu_occlusion_culling_build_indexed_indirect_params
                        .pipeline_id,
                )
                && ready(
                    phase
                        .gpu_occlusion_culling_build_non_indexed_indirect_params
                        .pipeline_id,
                )
        })
}

fn collect_binned<P: BinnedPhaseItem>(
    phases: &ViewBinnedRenderPhases<P>,
    view: &RetainedViewEntity,
    cache: &PipelineCache,
    pipeline: impl Fn(&P::BatchSetKey) -> CachedRenderPipelineId,
    prepared: &mut MainEntityHashSet,
) {
    if let Some(phase) = phases.get(view) {
        // Static cameras use direct drawing, so there are no multi-draw bins.
        for ((key, _), bin) in &phase.batchable_meshes {
            if cache.get_render_pipeline(pipeline(key)).is_some() {
                prepared.extend(bin.entities().keys().copied());
            }
        }
        for ((key, _), bin) in &phase.unbatchable_meshes {
            if cache.get_render_pipeline(pipeline(key)).is_some() {
                prepared.extend(bin.entities.keys().copied());
            }
        }
    }
}

fn collect_sorted<P: SortedPhaseItem + CachedRenderPipelinePhaseItem>(
    phases: &ViewSortedRenderPhases<P>,
    view: &RetainedViewEntity,
    cache: &PipelineCache,
    prepared: &mut MainEntityHashSet,
) {
    if let Some(phase) = phases.get(view) {
        prepared.extend(
            phase
                .items
                .values()
                .filter(|item| cache.get_render_pipeline(item.cached_pipeline()).is_some())
                .map(|item| item.main_entity()),
        );
    }
}

fn confirm_submission(
    cameras: Res<SortedCameras>,
    views: Query<(&StaticView, &ViewTarget)>,
    queue: Res<RenderQueue>,
) {
    if views.is_empty() {
        return;
    }
    let mut submitted = Vec::new();
    for camera in &cameras.0 {
        if let Ok((request, target)) = views.get(camera.entity)
            && target.needs_present()
        {
            // Stop this camera in the render world before the next extraction
            // can deliver the main world's despawn.
            request.0.store(SUBMITTED, Ordering::Release);
            submitted.push(request.0.clone());
        }
    }
    if !submitted.is_empty() {
        queue.on_submitted_work_done(move || {
            for state in submitted {
                state.store(READY, Ordering::Release);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::{message::MessageCursor, system::RunSystemOnce};

    use super::*;

    #[test]
    fn static_scene_releases_only_after_render_completion() {
        let mut app = App::new();
        register_static_views(&mut app);
        let mut images = Assets::default();
        let view = Neko3dView::new(&mut images, UVec2::ONE, 65);
        let image = view.image();
        let scene = app
            .world_mut()
            .run_system_once(move |mut commands: Commands| {
                view.spawn_once(&mut commands, Transform::IDENTITY, |scene| {
                    scene.spawn((Transform::IDENTITY, view.layers()));
                })
            })
            .unwrap();
        let children: Vec<_> = app.world().get::<Children>(scene).unwrap().iter().collect();
        let camera = children[0];
        let status = app.world().get::<StaticView>(camera).unwrap().0.clone();
        let mut reader = MessageCursor::<Neko3dViewReady>::default();

        for stage in [PENDING, SUBMITTED] {
            status.store(stage, Ordering::Release);
            app.update();
            assert!(app.world().get_entity(scene).is_ok());
            assert_eq!(reader.read(app.world().resource()).count(), 0);
        }

        status.store(READY, Ordering::Release);
        app.update();
        assert!(app.world().get_entity(scene).is_err());
        assert!(
            children
                .into_iter()
                .all(|entity| app.world().get_entity(entity).is_err())
        );
        let messages: Vec<_> = reader.read(app.world().resource()).collect();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].scene, scene);
        assert_eq!(messages[0].image, image);
        assert!(images.get(&image).is_some());

        app.update();
        assert_eq!(reader.read(app.world().resource()).count(), 0);
    }
}
