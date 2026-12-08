use octara::prelude::*;

pub(crate) fn disabled_signal(build: &mut BuildCx<'_>, mut disabled: Prop<bool>) -> ReadSignal<bool> {
    let inherited_enabled = build.env().is_enabled;
    build.memo(move |read| {
        !read.get(inherited_enabled)
            || match &mut disabled {
                Prop::Static(value) => *value,
                Prop::Dyn(read_disabled) => read_disabled(read),
            }
    })
}
