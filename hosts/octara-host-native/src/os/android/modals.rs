use super::{Activity, RunState, window::AndroidWindow};
use crate::os::{PlatformEvent, WindowModals};
use jni::objects::{JObject, JValue};
use octara::module::CallTicket;
use octara_core::model::surface::menu::MenuItemRole;
use octara_core::model::surface::modal::{AlertButton, DatePickerMode, DatePickerSpec, ModalRequest, ModalResult};

#[derive(Clone, Copy)]
pub(super) struct Active {
    pub id: CallTicket,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Alert,
    DatePicker,
}

impl Active {
    pub fn result(self, value: Option<i64>) -> ModalResult {
        match self.kind {
            Kind::Alert => ModalResult::Alert(value.and_then(|value| usize::try_from(value).ok())),
            Kind::DatePicker => ModalResult::DatePicker(value),
        }
    }
}

impl WindowModals for AndroidWindow {
    fn present_modal(&mut self, id: CallTicket, request: ModalRequest) -> Option<ModalRequest> {
        if self.state.modal.get().is_some() || !self.state.active.get() {
            return Some(request);
        }
        let kind = match &request {
            ModalRequest::Alert { message, detail, buttons, .. } if !buttons.is_empty() => {
                alert(&self.activity, id, message, detail.as_deref(), buttons).map(|()| Kind::Alert)
            }
            ModalRequest::DatePicker { spec, .. } => date(&self.activity, id, *spec).map(|()| Kind::DatePicker),
            _ => None,
        };
        match kind {
            Some(kind) => {
                self.state.modal.set(Some(Active { id, kind }));
                None
            }
            None => Some(request),
        }
    }

    fn dismiss_modal(&mut self, id: CallTicket) {
        if self.state.modal.get().is_some_and(|modal| modal.id == id) {
            self.state.modal.set(None);
            self.activity.call("dismissModal", "()V", &[]);
        }
    }
}

pub(super) fn complete(state: &mut RunState, id: CallTicket, value: Option<i64>) -> Result<(), String> {
    let target = state.host.peers().find_map(|window| {
        let active = window.modal.get().filter(|modal| modal.id == id)?;
        window.modal.set(None);
        Some((window.id.get()?, active))
    });
    if let Some((window, active)) = target {
        state.event(PlatformEvent::EffectCompleted { window, ticket: id, result: active.result(value).into() })?;
    }
    Ok(())
}

fn alert(activity: &Activity, id: CallTicket, message: &str, detail: Option<&str>, buttons: &[AlertButton]) -> Option<()> {
    let mut env = activity.vm.attach_current_thread().ok()?;
    let count = i32::try_from(buttons.len()).ok()?;
    let result = env.with_local_frame(8, |env| {
        let title = JObject::from(env.new_string(message)?);
        let detail = detail.map(|detail| env.new_string(detail).map(JObject::from)).transpose()?.unwrap_or_default();
        let labels = env.new_object_array(count, "java/lang/String", JObject::null())?;
        let roles = env.new_int_array(count)?;
        for (index, button) in buttons.iter().enumerate() {
            let label = env.auto_local(env.new_string(&button.label)?);
            env.set_object_array_element(&labels, index as i32, &label)?;
            let role = match button.role {
                MenuItemRole::Default => 0,
                MenuItemRole::Cancel => 1,
                MenuItemRole::Destructive => 2,
            };
            env.set_int_array_region(&roles, index as i32, &[role])?;
        }
        env.call_method(
            activity.object.as_obj(),
            "showAlert",
            "(JLjava/lang/String;Ljava/lang/String;[Ljava/lang/String;[I)V",
            &[
                JValue::Long(id.0 as i64),
                JValue::Object(&title),
                JValue::Object(&detail),
                JValue::Object(labels.as_ref()),
                JValue::Object(roles.as_ref()),
            ],
        )?;
        Ok::<_, jni::errors::Error>(())
    });
    if result.is_err() {
        let _ = env.exception_clear();
    }
    result.ok()
}

fn date(activity: &Activity, id: CallTicket, spec: DatePickerSpec) -> Option<()> {
    // Set practical native-picker limits inside the representable calendar range.
    let minimum = spec.minimum.unwrap_or(-5_364_662_400);
    let maximum = spec.maximum.unwrap_or(7_289_654_399);
    if minimum > maximum || minimum.checked_mul(1000).is_none() || maximum.checked_mul(1000).is_none() {
        return None;
    }
    let start = spec.value.clamp(minimum, maximum);
    let mode = match spec.mode {
        DatePickerMode::Date => 0,
        DatePickerMode::Time => 1,
        DatePickerMode::DateAndTime => 2,
    };
    let mut env = activity.vm.attach_current_thread().ok()?;
    let result = env.call_method(
        activity.object.as_obj(),
        "showDate",
        "(JJJJI)V",
        &[JValue::Long(id.0 as i64), JValue::Long(start), JValue::Long(minimum), JValue::Long(maximum), JValue::Int(mode)],
    );
    if result.is_err() {
        let _ = env.exception_clear();
    }
    result.ok().map(|_| ())
}
