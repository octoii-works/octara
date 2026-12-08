use super::*;
use crate::model::surface::effect::{HostOutcome, PlatformService};
use crate::model::surface::modal::ModalResult;
use crate::model::surface::print::PrintDocument;
use std::marker::PhantomData;

trait BuiltinCall: ModuleCall + Sized {
    fn operation(self, cx: &mut ModuleCallCx<'_>) -> HostOperation;
}

impl ModuleCall for ReadClipboard {
    const MODULE: ModuleId = ModuleId("octara.clipboard");
    const METHOD: &'static str = "read";
    const SENSITIVE: bool = true;
    type Output = HostOutcome;
}

impl BuiltinCall for ReadClipboard {
    fn operation(self, _: &mut ModuleCallCx<'_>) -> HostOperation {
        HostOperation::Service(PlatformService::ReadClipboard { accept: self.accept })
    }
}

impl ModuleCall for WriteClipboard {
    const MODULE: ModuleId = ReadClipboard::MODULE;
    const METHOD: &'static str = "write";
    const SENSITIVE: bool = true;
    type Output = HostOutcome;
}

impl BuiltinCall for WriteClipboard {
    fn operation(self, _: &mut ModuleCallCx<'_>) -> HostOperation {
        HostOperation::Service(PlatformService::WriteClipboard { items: self.items })
    }
}

impl ModuleCall for PrintDocument {
    const MODULE: ModuleId = ModuleId("octara.print");
    const METHOD: &'static str = "print";
    const SENSITIVE: bool = true;
    type Output = HostOutcome;
}

impl BuiltinCall for PrintDocument {
    fn operation(self, _: &mut ModuleCallCx<'_>) -> HostOperation {
        HostOperation::Service(PlatformService::Print { document: self })
    }
}

impl ModuleCall for PresentModal {
    const MODULE: ModuleId = ModuleId("octara.modal");
    const METHOD: &'static str = "present";
    const SENSITIVE: bool = true;
    type Output = ModalResult;

    fn anchor(&self) -> Option<SurfaceAnchor> {
        Some(self.anchor)
    }
}

impl BuiltinCall for PresentModal {
    fn operation(self, cx: &mut ModuleCallCx<'_>) -> HostOperation {
        let modal = self.modal.clone();
        *cx.validate = Some(Box::new(move |output| output.downcast_ref::<ModalResult>().is_some_and(|result| result.fits(&modal))));
        HostOperation::Modal(self.modal)
    }
}

impl BuiltinCall for TextActions {
    fn operation(self, cx: &mut ModuleCallCx<'_>) -> HostOperation {
        let actions = self.actions.clone();
        *cx.validate = Some(Box::new(move |output| {
            output.downcast_ref::<Option<TextAction>>().is_some_and(|action| action.is_none_or(|action| actions.contains(&action)))
        }));
        HostOperation::TextActions(self)
    }
}

struct Builtin<C>(PhantomData<C>);

impl<C: BuiltinCall> Builtin<C> {
    fn invoke(ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let anchor = cx.anchor().or_else(|| cx.window().map(|surface| SurfaceAnchor { surface, rect: None }));
        let Some(anchor) = anchor else {
            let _ = cx.reply_erased(Err(ModuleError::Unavailable));
            return;
        };
        let call = match cx.downcast::<C>(request) {
            Ok(call) => call,
            Err(error) => {
                let _ = cx.reply_erased(Err(error));
                return;
            }
        };
        let operation = call.operation(cx);
        cx.host_effects.push(HostEffect::Invoke { anchor, ticket, operation });
        *cx.host_effect = Some(anchor);
    }
}

impl<C: BuiltinCall> OctaraModule for Builtin<C> {
    fn id(&self) -> ModuleId {
        C::MODULE
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        Self::invoke(ticket, request, cx);
    }
}

struct ClipboardModule;

impl OctaraModule for ClipboardModule {
    fn id(&self) -> ModuleId {
        ReadClipboard::MODULE
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        if request.is::<ReadClipboard>() {
            Builtin::<ReadClipboard>::invoke(ticket, request, cx);
        } else {
            Builtin::<WriteClipboard>::invoke(ticket, request, cx);
        }
    }
}

impl ModuleRegistry {
    pub(crate) fn with_host_effects() -> Self {
        let mut registry = Self::default();
        let modules: [Box<dyn OctaraModule>; 5] = [
            Box::new(ClipboardModule),
            Box::new(Builtin::<PrintDocument>(PhantomData)),
            Box::new(Builtin::<PresentModal>(PhantomData)),
            Box::new(Builtin::<TextActions>(PhantomData)),
            Box::new(Builtin::<SurfaceActionCall>(PhantomData)),
        ];
        registry.modules.extend(modules.into_iter().map(|module| (module.id(), module)));
        registry
    }
}

pub(crate) struct SurfaceActionCall {
    pub surface: SurfaceId,
    pub action: SurfaceAction,
}

impl ModuleCall for SurfaceActionCall {
    const MODULE: ModuleId = ModuleId("octara.surface");
    const METHOD: &'static str = "perform";
    const SENSITIVE: bool = true;
    type Output = ();

    fn anchor(&self) -> Option<SurfaceAnchor> {
        Some(SurfaceAnchor { surface: self.surface, rect: None })
    }
}

impl BuiltinCall for SurfaceActionCall {
    fn operation(self, _: &mut ModuleCallCx<'_>) -> HostOperation {
        HostOperation::System(self.action)
    }
}
