//! The typed contract shared by all mounted platform views.

use super::{HostSurface, HostSurfaceKind, ModuleDispatcher, NativeViewEmitter};
use crate::model::scene::{
    geometry::{Size, SurfaceViewport},
    identity::NativeId,
};
use crate::model::surface::{
    module::{CallTicket, ModuleError},
    native::{NativeControlCommon, NativeModifier, NativePlacement, NativeProps, NativeSlot, PropsDiff},
};

pub struct NativeMountContext<'a> {
    pub surface: HostSurface<'a>,
    pub id: NativeId,
    pub slot: NativeSlot,
    pub emitter: NativeViewEmitter,
}

pub trait TypedNativeView: Sized + 'static {
    const KIND: &'static str;
    type Props: NativeProps;
    type Command: 'static;

    fn supports_slot(_surface: HostSurfaceKind, _slot: NativeSlot) -> bool {
        true
    }

    /// Predicts a view's intrinsic size before allocating a platform instance.
    fn measure_props(_props: &Self::Props, _viewport: &SurfaceViewport) -> Option<Size> {
        None
    }

    fn create(
        surface: HostSurface<'_>,
        id: NativeId,
        slot: NativeSlot,
        props: &Self::Props,
        common: &NativeControlCommon,
        modifiers: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError>;

    fn update(&mut self, diff: PropsDiff<'_, Self::Props>, common: &NativeControlCommon, modifiers: &[NativeModifier]);

    fn place(&mut self, placement: &NativePlacement);

    fn call(&mut self, ticket: CallTicket, command: Self::Command, reply: ModuleDispatcher);

    /// Detaches callbacks and resets state before returning an instance to the surface's pool.
    fn prepare_for_reuse(&mut self) -> bool {
        false
    }

    /// Rebinds a pooled instance to a new identity and emitter. Returning false drops it.
    fn reuse(
        &mut self,
        _context: NativeMountContext<'_>,
        _props: &Self::Props,
        _common: &NativeControlCommon,
        _modifiers: &[NativeModifier],
    ) -> Result<bool, ModuleError> {
        Ok(false)
    }

    fn set_focus(&mut self, _focused: bool) -> bool {
        false
    }

    fn text_input_focused(&self) -> Option<bool> {
        None
    }

    /// Whether a newly placed editor should acquire the native responder.
    fn focus_on_place(&self) -> bool {
        false
    }

    fn measure(&mut self, _viewport: SurfaceViewport) -> Option<Size> {
        None
    }

    fn wants_display_tick(&self) -> bool {
        false
    }

    fn display_tick(&mut self) {}

    fn set_display_overlay(&mut self, _enabled: bool) {}

    fn busy_reason(&self) -> Option<String> {
        None
    }
}

use super::{NativeViewFactory, NativeViewInstance, NativeViewRegistry};
use crate::model::surface::native::TypedNativeProps;
use std::any::Any;

type Constructor<V> =
    dyn FnMut(NativeMountContext<'_>, &<V as TypedNativeView>::Props, &NativeControlCommon, &[NativeModifier]) -> Result<V, ModuleError>;

struct TypedFactory<V: TypedNativeView> {
    create: Box<Constructor<V>>,
}

impl NativeViewRegistry {
    pub fn register<V: TypedNativeView>(&mut self) -> Result<(), ModuleError> {
        self.register_with::<V>(|context, props, common, modifiers| {
            V::create(context.surface, context.id, context.slot, props, common, modifiers, context.emitter)
        })
    }

    /// Registers a typed view with a constructor that captures installation state.
    pub fn register_with<V: TypedNativeView>(
        &mut self,
        create: impl FnMut(NativeMountContext<'_>, &V::Props, &NativeControlCommon, &[NativeModifier]) -> Result<V, ModuleError> + 'static,
    ) -> Result<(), ModuleError> {
        self.register_factory(TypedFactory::<V> { create: Box::new(create) })
    }
}

impl<V: TypedNativeView> NativeViewFactory for TypedFactory<V> {
    fn kind(&self) -> &'static str {
        V::KIND
    }

    fn supports_slot(&self, surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        V::supports_slot(surface, slot)
    }

    fn create(&mut self, context: NativeMountContext<'_>, props: &TypedNativeProps) -> Result<Box<dyn NativeViewInstance>, ModuleError> {
        let data = props.downcast_ref::<V::Props>().ok_or_else(invalid_props::<V>)?;
        let view = (self.create)(context, data, props.common(), props.modifiers())?;
        Ok(Box::new(mount(view, data, props)))
    }

    fn measure_props(&self, props: &TypedNativeProps, viewport: &SurfaceViewport) -> Option<Size> {
        V::measure_props(props.downcast_ref::<V::Props>()?, viewport)
    }
}

struct Instance<V: TypedNativeView> {
    view: V,
    props: V::Props,
    common: NativeControlCommon,
    modifiers: Vec<NativeModifier>,
}

fn mount<V: TypedNativeView>(view: V, data: &V::Props, props: &TypedNativeProps) -> Instance<V> {
    let mut instance = Instance { view, props: data.clone(), common: props.common().clone(), modifiers: props.modifiers().to_vec() };
    instance.view.update(PropsDiff::between(None, data), &instance.common, &instance.modifiers);
    instance
}

fn invalid_props<V: TypedNativeView>() -> ModuleError {
    ModuleError::InvalidArgs(format!("incorrect native props for {}", V::KIND))
}

impl<V: TypedNativeView> NativeViewInstance for Instance<V> {
    fn update(&mut self, props: &TypedNativeProps) {
        let Some(data) = props.downcast_ref::<V::Props>() else { return };
        let diff = PropsDiff::between(Some(&self.props), data);
        if diff.has_changes() || self.common != *props.common() || self.modifiers != props.modifiers() {
            self.view.update(diff, props.common(), props.modifiers());
            self.props.clone_from(data);
            self.common.clone_from(props.common());
            self.modifiers = props.modifiers().to_vec();
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        self.view.place(placement);
    }

    fn call(&mut self, ticket: CallTicket, command: Box<dyn Any>, reply: ModuleDispatcher) {
        match command.downcast::<V::Command>() {
            Ok(command) => self.view.call(ticket, *command, reply),
            Err(_) => {
                let _ = reply.resolve_erased(ticket, Err(ModuleError::InvalidArgs("unexpected native view command".into())));
            }
        }
    }

    fn prepare_for_reuse(&mut self) -> bool {
        self.view.prepare_for_reuse()
    }

    fn reuse(&mut self, context: NativeMountContext<'_>, props: &TypedNativeProps) -> Result<bool, ModuleError> {
        let data = props.downcast_ref::<V::Props>().ok_or_else(invalid_props::<V>)?;
        if !self.view.reuse(context, data, props.common(), props.modifiers())? {
            return Ok(false);
        }
        self.view.update(PropsDiff::between(None, data), props.common(), props.modifiers());
        self.props.clone_from(data);
        self.common.clone_from(props.common());
        self.modifiers = props.modifiers().to_vec();
        Ok(true)
    }

    fn set_focus(&mut self, focused: bool) -> bool {
        self.view.set_focus(focused)
    }

    fn text_input_focused(&self) -> Option<bool> {
        self.view.text_input_focused()
    }

    fn focus_on_place(&self) -> bool {
        self.view.focus_on_place()
    }

    fn measure(&mut self, viewport: SurfaceViewport) -> Option<Size> {
        self.view.measure(viewport)
    }

    fn wants_display_tick(&self) -> bool {
        self.view.wants_display_tick()
    }

    fn display_tick(&mut self) {
        self.view.display_tick();
    }

    fn set_display_overlay(&mut self, enabled: bool) {
        self.view.set_display_overlay(enabled);
    }

    fn busy_reason(&self) -> Option<String> {
        self.view.busy_reason()
    }
}
