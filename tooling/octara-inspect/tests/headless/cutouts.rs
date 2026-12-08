use super::{HeadlessDriver, options};
use octara::{
    module::{
        CallTicket, HostSurface, HostSurfaceKind, ModuleCallCx, ModuleDispatcher, ModuleError, ModuleId, ModuleInstallCx,
        NativeControlCommon, NativeId, NativeModifier, NativePlacement, NativeProps, NativeViewEmitter, OctaraModule, PropsDiff,
        TypedNativeView,
    },
    prelude::*,
};
use std::any::Any;

const KIND: &str = "test.cutout";

struct CutoutModule;
struct CutoutView;

#[derive(Clone, PartialEq, NativeProps)]
struct CutoutProps;

impl OctaraModule for CutoutModule {
    fn id(&self) -> ModuleId {
        ModuleId(KIND)
    }

    fn install(&mut self, cx: &mut ModuleInstallCx<'_>) -> Result<(), ModuleError> {
        cx.native_views().register::<CutoutView>()
    }

    fn call(&mut self, _: CallTicket, _: Box<dyn Any>, _: &mut ModuleCallCx<'_>) {}
}

impl TypedNativeView for CutoutView {
    const KIND: &'static str = KIND;
    type Props = CutoutProps;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, _: NativeSlot) -> bool {
        surface == HostSurfaceKind::Headless
    }

    fn create(
        _: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        _: &CutoutProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        _: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn update(&mut self, _: PropsDiff<'_, CutoutProps>, _: &NativeControlCommon, _: &[NativeModifier]) {}

    fn place(&mut self, _: &NativePlacement) {}

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

#[test]
fn native_cutout_routes_hits_at_the_completed_position_and_respects_coverage() {
    let mut driver = HeadlessDriver::default();
    let moved = driver.app_mut().build(|build| build.signal(false)).unwrap();
    let definition = AppDefinition::new().with_module(CutoutModule).surface(SurfaceDefinition::new(options(), move |_| {
        hstack().position(Position::Relative).size(fraction(1.0)).child((
            typed_native_view(KIND, TypedNativeProps::new(CutoutProps, None))
                .native_slot(NativeSlot::Underlay)
                .test_id("native")
                .position(Position::Absolute)
                .style_with(move |read, style| style.left(if read.get(moved) { 120 } else { 20 }))
                .top(20)
                .width(80)
                .height(50)
                .corner_radius(6),
            hstack().position(Position::Absolute).left(32).top(32).width(24).height(24).background(rgb(0x3264a8)),
        ))
    }));
    let window = driver.launch(definition).unwrap()[0];
    let node = driver.app().runtime().surface(window).unwrap().tree().test_ids("native")[0];
    let view = NativeId::from(node);
    let left = Point::new(76.0, 40.0);
    let right = Point::new(152.0, 40.0);
    let covered = Point::new(40.0, 40.0);
    let hits = |driver: &HeadlessDriver| {
        let (_, submitted) = driver.scene_projector(window).unwrap().submitted().expect("headless frame publication");
        let regions = submitted.hit_world();
        assert_eq!(regions.cutout_bounds().count(), 1);
        [left, right, covered].map(|point| regions.native_at(point))
    };
    assert_eq!(hits(&driver), [Some(view), None, None]);

    driver.app_mut().update(|write| write.set(moved, true)).unwrap();
    driver.sync_native_views().unwrap();
    assert_eq!(hits(&driver), [None, Some(view), None]);
}

#[test]
fn overlay_keeps_gpu_background_and_reports_only_later_paint_as_occlusion() {
    let mut driver = HeadlessDriver::default();
    let definition = AppDefinition::new().with_module(CutoutModule).surface(SurfaceDefinition::new(options(), |_| {
        hstack().position(Position::Relative).size(fraction(1.0)).child((
            hstack().position(Position::Absolute).left(20).top(20).width(80).height(50).background(rgb(0x223344)),
            typed_native_view(KIND, TypedNativeProps::new(CutoutProps, None))
                .native_slot(NativeSlot::Overlay)
                .test_id("overlay")
                .position(Position::Absolute)
                .left(20)
                .top(20)
                .width(80)
                .height(50),
            hstack().position(Position::Absolute).left(32).top(32).width(24).height(24).background(rgb(0x3264a8).with_alpha(0.5)),
        ))
    }));
    let window = driver.launch(definition).unwrap()[0];
    let tree = driver.app().runtime().surface(window).unwrap().tree();
    let overlay = NativeId::from(tree.test_ids("overlay")[0]);
    driver
        .with_sampled_frame(window, |frame| {
            let plan = frame.native_views.iter().find(|placement| placement.id == overlay).expect("sampled overlay");
            assert!(plan.visible);
            assert_eq!(plan.occlusions, vec![Rect::new(32.0, 32.0, 24.0, 24.0)]);
            assert!(frame.paint.observe().unwrap().draws.iter().all(|draw| draw.role != octara_pipeline::DrawRole::Cutout));
        })
        .unwrap();
}
