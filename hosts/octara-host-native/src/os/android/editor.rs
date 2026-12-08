use super::{Activity, window::WindowState};
use jni::objects::{JObject, JValue};
use octara::model::scene::text::{ReturnKeyType, TextContentType};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeViewEmitter, NativeViewRegistry, PropsDiff, TypedNativeView,
};
use octara::native_controls::{ControlProps, NativeControlEvent, NativeTextAreaSpec, NativeTextFieldSpec};
use octara_core::model::scene::geometry::Rect;
use octara_core::model::surface::native::NativeSlot;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

pub(super) fn register(registry: &mut NativeViewRegistry) -> Result<(), ModuleError> {
    registry.register::<Editor<NativeTextFieldSpec>>()?;
    registry.register::<Editor<NativeTextAreaSpec>>()
}

#[derive(Clone)]
pub(super) struct Context {
    activity: Arc<Activity>,
    state: Rc<WindowState>,
}

impl Context {
    pub(super) fn new(activity: Arc<Activity>, state: Rc<WindowState>) -> Self {
        Self { activity, state }
    }
}

struct EditorSpec {
    value: String,
    label: Option<String>,
    placeholder: Option<String>,
    content_type: TextContentType,
    return_key: ReturnKeyType,
    secure: bool,
    multiline: bool,
    accessory: bool,
}

impl From<&NativeTextFieldSpec> for EditorSpec {
    fn from(spec: &NativeTextFieldSpec) -> Self {
        Self {
            value: spec.value.clone(),
            label: spec.label.clone(),
            placeholder: spec.placeholder.clone(),
            content_type: spec.content_type,
            return_key: spec.return_key_type,
            secure: spec.secure,
            multiline: false,
            accessory: false,
        }
    }
}

impl From<&NativeTextAreaSpec> for EditorSpec {
    fn from(spec: &NativeTextAreaSpec) -> Self {
        Self {
            value: spec.value.clone(),
            label: spec.label.clone(),
            placeholder: spec.placeholder.clone(),
            content_type: spec.content_type,
            return_key: ReturnKeyType::Default,
            secure: false,
            multiline: true,
            accessory: spec.accessory,
        }
    }
}

struct Editor<P> {
    context: Context,
    spec: EditorSpec,
    enabled: bool,
    emitter: NativeViewEmitter,
    placement: Option<NativePlacement>,
    props: PhantomData<P>,
}

impl<P: ControlProps> TypedNativeView for Editor<P>
where
    for<'a> EditorSpec: From<&'a P>,
{
    const KIND: &'static str = P::KIND;
    type Props = P;
    type Command = ();

    fn supports_slot(surface: HostSurfaceKind, slot: NativeSlot) -> bool {
        surface == HostSurfaceKind::Android && slot == NativeSlot::Overlay
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        props: &P,
        common: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        let context = surface.downcast_ref::<Context>().ok_or(ModuleError::Unavailable)?;
        Ok(Self {
            context: context.clone(),
            spec: EditorSpec::from(props),
            enabled: !common.disabled,
            emitter,
            placement: None,
            props: PhantomData,
        })
    }

    fn update(&mut self, diff: PropsDiff<'_, P>, common: &NativeControlCommon, _: &[NativeModifier]) {
        self.spec = EditorSpec::from(diff.new());
        self.enabled = !common.disabled;
        self.sync();
    }

    fn set_focus(&mut self, focused: bool) -> bool {
        if focused {
            self.sync();
        } else {
            self.context.state.overlay.clear_if_current(&self.context.activity, self.emitter.incarnation());
        }
        self.text_input_focused() == Some(focused)
    }

    fn text_input_focused(&self) -> Option<bool> {
        Some(self.context.state.overlay.is_current(self.emitter.incarnation()))
    }

    fn focus_on_place(&self) -> bool {
        true
    }

    fn place(&mut self, placement: &NativePlacement) {
        self.placement = Some(placement.clone());
        self.sync();
    }

    fn call(&mut self, _: CallTicket, _: (), _: ModuleDispatcher) {}
}

impl<P> Drop for Editor<P> {
    fn drop(&mut self) {
        self.context.state.overlay.clear_if_current(&self.context.activity, self.emitter.incarnation());
    }
}

impl<P> Editor<P> {
    fn sync(&self) {
        let Context { activity, state } = &self.context;
        let incarnation = self.emitter.incarnation();
        let Some(placement) = self.placement.as_ref().filter(|placement| placement.visible && placement.opacity > 0.0 && self.enabled)
        else {
            state.overlay.clear_if_current(activity, incarnation);
            return;
        };
        let Some(geometry) = state.geometry.get() else { return };
        let visible = placement.rect.intersect(&placement.clip);
        let mut pieces = if visible.is_empty() { Vec::new() } else { vec![visible] };
        for occlusion in &placement.occlusions {
            pieces = pieces.into_iter().flat_map(|piece| piece.subtract(occlusion)).collect();
        }
        if pieces.is_empty() {
            state.overlay.clear_if_current(activity, incarnation);
            return;
        }

        let pixels = |points: f32| (points * geometry.density).round() as i32;
        let Rect { x, y, w, h } = placement.rect;
        let pieces: Vec<i32> = pieces
            .into_iter()
            .flat_map(|piece| [pixels(piece.x - x), pixels(piece.y - y), pixels(piece.right() - x), pixels(piece.bottom() - y)])
            .collect();
        let result = (|| {
            let mut env = activity.vm.attach_current_thread().ok()?;
            // JNI calls made from the UI loop must release local string/array references each frame.
            env.with_local_frame(8, |env| {
                let make_string = |value: Option<&str>| {
                    value.map(|text| env.new_string(text).map(JObject::from)).transpose().map(Option::unwrap_or_default)
                };
                let value = make_string(Some(&self.spec.value))?;
                let label = make_string(self.spec.label.as_deref())?;
                let hint = make_string(self.spec.placeholder.as_deref())?;
                let autofill = make_string(autofill_hint(self.spec.content_type))?;
                let clip = env.new_int_array(pieces.len() as i32)?;
                env.set_int_array_region(&clip, 0, &pieces)?;
                env.call_method(
                    activity.object.as_obj(),
                    "placeEditor",
                    "(JJLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ZZZIIIIII[I)V",
                    &[
                        JValue::Long(state.peer),
                        JValue::Long(incarnation as i64),
                        JValue::Object(&value),
                        JValue::Object(&label),
                        JValue::Object(&hint),
                        JValue::Object(&autofill),
                        JValue::Bool(u8::from(self.spec.secure)),
                        JValue::Bool(u8::from(self.spec.multiline)),
                        JValue::Bool(u8::from(self.spec.accessory)),
                        JValue::Int(input_kind(self.spec.content_type)),
                        JValue::Int(ime_action(self.spec.return_key)),
                        JValue::Int(pixels(x)),
                        JValue::Int(pixels(y)),
                        JValue::Int(pixels(w).max(1)),
                        JValue::Int(pixels(h).max(1)),
                        JValue::Object(clip.as_ref()),
                    ],
                )?;
                Ok::<_, jni::errors::Error>(())
            })
            .ok()
        })();
        if result.is_some() {
            state.overlay.emitter.replace(Some(self.emitter.clone()));
        }
    }
}

fn input_kind(content: TextContentType) -> i32 {
    match content {
        TextContentType::Email => 1,
        TextContentType::Url => 2,
        TextContentType::Telephone => 3,
        TextContentType::OneTimeCode | TextContentType::CreditCardNumber => 4,
        TextContentType::StreetAddress => 5,
        _ => 0,
    }
}

fn autofill_hint(content: TextContentType) -> Option<&'static str> {
    match content {
        TextContentType::None | TextContentType::Url => None,
        TextContentType::Username => Some("username"),
        TextContentType::Password => Some("password"),
        TextContentType::NewPassword => Some("newPassword"),
        TextContentType::OneTimeCode => Some("smsOTPCode"),
        TextContentType::Email => Some("emailAddress"),
        TextContentType::Telephone => Some("phoneNumber"),
        TextContentType::CreditCardNumber => Some("creditCardNumber"),
        TextContentType::StreetAddress => Some("postalAddress"),
    }
}

fn ime_action(kind: ReturnKeyType) -> i32 {
    match kind {
        ReturnKeyType::Default => 0,
        ReturnKeyType::Done => 6,
        ReturnKeyType::Go => 2,
        ReturnKeyType::Next => 5,
        ReturnKeyType::Search => 3,
        ReturnKeyType::Send => 4,
    }
}

#[derive(Default)]
pub(super) struct Overlay {
    emitter: RefCell<Option<NativeViewEmitter>>,
}

impl Overlay {
    pub(super) fn is_attached(&self) -> bool {
        self.emitter.borrow().is_some()
    }

    pub(super) fn emit(&self, incarnation: i64, event: NativeControlEvent) -> Result<(), String> {
        if let Some(emitter) = self.emitter.borrow().as_ref().filter(|emitter| emitter.incarnation() == incarnation as u64) {
            let _ = emitter.emit("native-control", event, None);
        }
        Ok(())
    }

    pub(super) fn clear(&self, activity: &Activity) {
        if let Some(emitter) = self.emitter.borrow_mut().take() {
            activity.call("clearEditor", "(J)V", &[JValue::Long(emitter.incarnation() as i64)]);
        }
    }

    pub(super) fn is_current(&self, incarnation: u64) -> bool {
        self.emitter.borrow().as_ref().is_some_and(|emitter| emitter.incarnation() == incarnation)
    }

    fn clear_if_current(&self, activity: &Activity, incarnation: u64) {
        if self.is_current(incarnation) {
            self.clear(activity);
        }
    }
}
