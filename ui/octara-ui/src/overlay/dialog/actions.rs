use crate::{ButtonVariant, button};
use octara::prelude::*;
use octara_headless::core::close::close_button;

type Tap = Box<dyn FnMut(&mut WriteCx<'_>)>;
type MountedTap = ScopedState<Option<Tap>>;

/// An action in a dialog, alert, or sheet.
#[must_use]
pub struct ModalAction(Action<Tap>);

#[derive(Clone)]
pub(in crate::overlay) struct Action<T> {
    label: String,
    on_tap: T,
    disabled: bool,
    busy: bool,
    test_id: Option<String>,
    closes_on_tap: bool,
}

impl ModalAction {
    /// Calls the supplied handler before dismissing the modal.
    pub fn new(label: impl Into<String>, on_tap: impl FnMut(&mut WriteCx<'_>) + 'static) -> Self {
        Self(Action { label: label.into(), on_tap: Box::new(on_tap), disabled: false, busy: false, test_id: None, closes_on_tap: true })
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.0.disabled = disabled;
        self
    }

    /// Blocks activation while the action is busy and keeps its focus.
    pub fn busy(mut self, busy: bool) -> Self {
        self.0.busy = busy;
        self
    }

    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.0.test_id = Some(id.into());
        self
    }

    /// Controls automatic dismissal after the handler runs.
    pub fn closes_on_tap(mut self, closes: bool) -> Self {
        self.0.closes_on_tap = closes;
        self
    }

    fn mount(self, build: &mut BuildCx<'_>) -> Action<MountedTap> {
        let Action { label, on_tap, disabled, busy, test_id, closes_on_tap } = self.0;
        Action { label, on_tap: build.alloc_scoped_state(Some(on_tap)), disabled, busy, test_id, closes_on_tap }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActionSlot {
    Leading,
    Cancel,
    Primary,
    Destructive,
}

impl ActionSlot {
    fn name(self) -> &'static str {
        match self {
            Self::Leading => "leading",
            Self::Cancel => "cancel",
            Self::Primary => "primary",
            Self::Destructive => "destructive",
        }
    }

    fn variant(self, compact: bool) -> ButtonVariant {
        match self {
            Self::Destructive => ButtonVariant::Destructive,
            Self::Leading => ButtonVariant::Ghost,
            Self::Cancel | Self::Primary if compact => ButtonVariant::Ghost,
            Self::Cancel => ButtonVariant::Secondary,
            Self::Primary => ButtonVariant::Primary,
        }
    }
}

#[derive(Clone)]
pub(in crate::overlay) struct ActionSlots<T> {
    pub(in crate::overlay) leading: Option<T>,
    pub(in crate::overlay) cancel: Option<String>,
    pub(in crate::overlay) primary: Option<T>,
    pub(in crate::overlay) destructive: Option<T>,
}

pub(in crate::overlay) type ModalActions = ActionSlots<ModalAction>;
pub(in crate::overlay) type MountedActions = ActionSlots<Action<MountedTap>>;

impl Default for ModalActions {
    fn default() -> Self {
        Self { leading: None, cancel: None, primary: None, destructive: None }
    }
}

impl ModalActions {
    pub(super) fn mount(self, build: &mut BuildCx<'_>) -> MountedActions {
        let Self { leading, cancel, primary, destructive } = self;
        let mut mount = |action: ModalAction| action.mount(build);
        ActionSlots { leading: leading.map(&mut mount), cancel, primary: primary.map(&mut mount), destructive: destructive.map(mount) }
    }
}

impl MountedActions {
    pub(super) fn has_confirmation(&self) -> bool {
        self.cancel.is_some() || self.primary.is_some() || self.destructive.is_some()
    }

    pub(super) fn compact_trailing(&self) -> ActionSlot {
        if self.primary.is_some() { ActionSlot::Primary } else { ActionSlot::Destructive }
    }

    pub(super) fn render(&self, id: &str, slot: ActionSlot, alert: bool, compact: bool) -> Option<El> {
        let variant = slot.variant(compact);
        if slot == ActionSlot::Cancel {
            let cancel = button(self.cancel.clone()?).variant(variant).test_id(format!("{id}-cancel"));
            let cancel = if alert { cancel.autofocus() } else { cancel };
            return Some(close_button(cancel.style_label(Styled::truncate).build()));
        }

        let action = match slot {
            ActionSlot::Leading => self.leading.as_ref(),
            ActionSlot::Primary => self.primary.as_ref(),
            ActionSlot::Destructive => self.destructive.as_ref(),
            ActionSlot::Cancel => unreachable!(),
        }?;
        let on_tap = action.on_tap;
        let closes = action.closes_on_tap;
        let element = button(action.label.clone())
            .variant(variant)
            .test_id(action.test_id.clone().unwrap_or_else(|| format!("{id}-{}", slot.name())))
            .disabled(action.disabled)
            .style_label(Styled::truncate)
            .on_tap(move |write| {
                // Release the slot borrow before the callback uses the write context.
                let Some(mut tap) = write.scoped_state_mut(on_tap).and_then(Option::take) else { return };
                tap(write);
                if let Some(slot) = write.scoped_state_mut(on_tap) {
                    *slot = Some(tap);
                }
                if closes && let Some(close) = write.close_handle() {
                    close.close(write);
                }
            })
            .build()
            .busy(action.busy)
            .for_state(State::BUSY, |style| style.opacity(0.66));
        Some(if compact && slot == ActionSlot::Primary { element.foreground(ColorToken::Accent).font_weight(600) } else { element })
    }

    pub(super) fn footer_row(&self, id: &str, alert: bool) -> El {
        use ActionSlot::{Cancel, Destructive, Leading, Primary};
        let trailing = if cfg!(target_os = "windows") { [Primary, Destructive, Cancel] } else { [Cancel, Primary, Destructive] };
        let gap = spacing_steps(2.0);
        let leading = self.render(id, Leading, alert, false);
        let trailing = trailing.into_iter().filter_map(|slot| self.render(id, slot, alert, false));
        if alert {
            let buttons: Vec<_> = leading.into_iter().chain(trailing).collect();
            return match buttons.len() {
                0..=1 => vstack().children(buttons.into_iter().map(|button| button.fill_width())),
                2 => hstack().spacing(gap).children(
                    buttons.into_iter().map(|button| vstack().min_width(0).grow(1.0).basis(0.0).child(button.fill_width().grow(1.0))),
                ),
                _ => vstack().spacing(gap).children(buttons.into_iter().map(|button| button.fill_width())),
            };
        }
        hstack().align(Align::Center).spacing(gap).child(leading).child(spacer()).children(trailing)
    }

    pub(super) fn compact_footer_row(&self, id: &str) -> El {
        let leading = self.render(id, ActionSlot::Leading, false, false);
        let destructive = (self.primary.is_some()).then(|| self.render(id, ActionSlot::Destructive, false, false)).flatten();
        hstack().align(Align::Center).spacing(spacing_steps(2.0)).child(leading).child(spacer()).child(destructive)
    }
}
