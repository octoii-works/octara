//! Debug-only controls over the app's normal cycle and projection.

use crate::model::inspect::devtools::{LayoutDetails, LayoutProbe};
use crate::model::inspect::telemetry::FrameBackend;
use crate::model::scene::geometry::Rect;
use crate::model::scene::identity::{NodeId, SurfaceId, TargetGuard};
use crate::model::scene::paint::PaintProgram;
use crate::model::theme::Theme;
use crate::runtime::cycle::{AppError, CycleReceipt};
use crate::runtime::{AppRuntime, ReactiveId, SurfaceRuntime};
use crate::tree::{NodeRef, RuntimeOp};

pub type ThemeProbe = Box<dyn Fn(&Theme) -> Theme>;

impl AppRuntime {
    /// Observe diagnostics without consuming the Inspector's existing receipt stream.
    pub fn pending_diagnostics(&self) -> &[crate::model::inspect::diagnostics::Diagnostic] {
        &self.diagnostics
    }

    pub fn enable_devtools_observation(&mut self, id: SurfaceId) {
        self.enable_frame_telemetry();
        self.world.enable_inspection();
        if let Some(telemetry) = self.windows.get(&id).and_then(|window| window.frame_telemetry()) {
            telemetry.enable_paint_inspection();
        }
    }

    pub fn devtools_patch_theme(&mut self, id: SurfaceId, probe: Option<ThemeProbe>) -> Result<CycleReceipt, AppError> {
        self.require_active()?;
        let window = self.windows.get_mut(&id).ok_or(AppError::UnknownSurface(id))?;
        window.authoring.theme_probe = probe;
        window.pending_presentation.get_or_insert_with(|| window.options.presentation.clone());
        self.run_cycle(None)
    }

    pub fn devtools_patch_layout(&mut self, id: SurfaceId, node: NodeId, probe: Option<LayoutProbe>) -> Result<CycleReceipt, AppError> {
        self.devtools_apply(id, RuntimeOp::LayoutProbe { node, probe })
    }

    pub fn devtools_patch_shader(&mut self, id: SurfaceId, node: NodeId, program: PaintProgram) -> Result<CycleReceipt, AppError> {
        self.devtools_apply(id, RuntimeOp::ShaderProbe { node, program })
    }

    fn devtools_apply(&mut self, id: SurfaceId, operation: RuntimeOp) -> Result<CycleReceipt, AppError> {
        self.require_active()?;
        self.windows.get_mut(&id).ok_or(AppError::UnknownSurface(id))?.apply(operation);
        self.run_cycle(None)
    }
}

impl SurfaceRuntime {
    pub fn devtools_backend(&self) -> FrameBackend {
        self.engine.frame_capabilities().backend
    }

    pub fn devtools_node_bounds(&self, node: NodeId) -> Option<Rect> {
        self.engine.interaction_bounds(&self.tree, node)
    }

    pub fn devtools_layout(&self, node: NodeId) -> LayoutDetails {
        self.engine.devtools_layout(&self.tree, node)
    }

    pub fn devtools_hovered(&self) -> Option<TargetGuard> {
        self.arbiter.inspect_hover(&self.tree)
    }

    pub fn devtools_binding_target(&self, id: ReactiveId) -> Option<TargetGuard> {
        let NodeRef::Existing { id, .. } = self.bindings.get(&id)?.node else { return None };
        self.tree.is_live(id).then(|| self.tree.guard(id))
    }
}
