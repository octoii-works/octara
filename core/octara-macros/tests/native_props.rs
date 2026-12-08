use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use octara_macros::NativeProps;

extern crate self as octara;

macro_rules! declare_trait {
    () => {
        pub trait NativeProps: Clone + PartialEq + Send + Sync + 'static {
            type Mask: Copy + Eq + core::ops::BitAnd<Output = Self::Mask> + 'static;

            fn diff_mask(&self, other: &Self) -> Self::Mask;
            fn all_mask() -> Self::Mask;
            fn is_empty_mask(mask: Self::Mask) -> bool;
        }
    };
}

pub mod module {
    declare_trait!();
}

mod fixture {
    pub mod module {
        declare_trait!();
    }
}

use module::NativeProps as _;

mod view {
    use octara_macros::NativeProps;

    #[allow(non_snake_case)]
    #[derive(Clone, PartialEq, NativeProps)]
    pub struct ViewProps {
        pub title: String,
        #[cfg(any())]
        disabled: u8,
        pub iconURL: Option<String>,
        pub r#type: u8,
    }
}

#[test]
fn unchanged_single_and_combined_field_masks_are_exact() {
    use view::ViewProps;

    let base = ViewProps { title: "Ready".into(), iconURL: None, r#type: 1 };
    let title = ViewProps { title: "Paused".into(), ..base.clone() };
    let icon = ViewProps { iconURL: Some("pause".into()), ..base.clone() };
    let kind = ViewProps { r#type: 2, ..base.clone() };

    assert!(ViewProps::is_empty_mask(base.diff_mask(&base)));
    assert_eq!(base.diff_mask(&title), ViewProps::TITLE);
    assert_eq!(base.diff_mask(&icon), ViewProps::ICON_URL);
    assert_eq!(base.diff_mask(&kind), ViewProps::TYPE);
    assert_eq!(icon.diff_mask(&title), ViewProps::ICON_URL | ViewProps::TITLE);
    assert!(ViewProps::is_empty_mask(title.diff_mask(&icon) & ViewProps::TYPE));
    assert_eq!(ViewProps::all_mask(), ViewProps::TITLE | ViewProps::ICON_URL | ViewProps::TYPE);
    assert_eq!(ViewProps::all_mask() & ViewProps::TITLE, ViewProps::TITLE);
}

#[derive(NativeProps, Clone, PartialEq)]
struct CheckedProps {
    first: Probe,
    second: Probe,
    third: Probe,
}

#[derive(Clone)]
struct Probe(u8, &'static AtomicUsize);

impl PartialEq for Probe {
    fn eq(&self, other: &Self) -> bool {
        self.1.fetch_add(1, Ordering::Relaxed);
        self.0 == other.0
    }
}

#[test]
fn diff_compares_each_field_once_even_after_an_early_change() {
    static FIRST: AtomicUsize = AtomicUsize::new(0);
    static SECOND: AtomicUsize = AtomicUsize::new(0);
    static THIRD: AtomicUsize = AtomicUsize::new(0);

    let old = CheckedProps { first: Probe(0, &FIRST), second: Probe(0, &SECOND), third: Probe(0, &THIRD) };
    let new = CheckedProps { first: Probe(1, &FIRST), third: Probe(1, &THIRD), ..old.clone() };

    assert_eq!(old.diff_mask(&new), CheckedProps::FIRST | CheckedProps::THIRD);
    for counter in [&FIRST, &SECOND, &THIRD] {
        assert_eq!(counter.load(Ordering::Relaxed), 1);
    }
}

#[derive(NativeProps, Clone, PartialEq)]
#[native_props(crate = crate::fixture)]
struct GenericProps<'a, T: Clone = u32, const N: usize = 2>
where
    T: PartialEq,
{
    label: &'a str,
    value: T,
    bytes: [u8; N],
}

#[test]
fn generic_props_use_the_explicit_crate_path() {
    use fixture::module::NativeProps as _;

    type Props = GenericProps<'static, Cell<u32>, 1>;
    type DefaultProps = GenericProps<'static>;
    let old = DefaultProps { label: "old", value: 10, bytes: [1, 2] };
    let new = DefaultProps { label: "new", value: 10, bytes: [1, 1] };

    assert!(DefaultProps::is_empty_mask(old.diff_mask(&old)));
    assert_eq!(old.diff_mask(&new), DefaultProps::LABEL | DefaultProps::BYTES);
    assert_eq!(DefaultProps::all_mask() & Props::VALUE, Props::VALUE);
}

#[derive(NativeProps, Clone, PartialEq)]
struct EmptyProps;

#[test]
fn zero_fields_give_an_empty_mask() {
    assert_eq!(EmptyProps.diff_mask(&EmptyProps), EmptyProps::all_mask());
    assert!(EmptyProps::is_empty_mask(EmptyProps::all_mask()));
}

macro_rules! wide_props {
    ($($field:ident),+ $(,)?) => {
        #[derive(NativeProps, Clone, PartialEq)]
        struct WideProps { $($field: bool),+ }

        impl WideProps {
            fn filled(value: bool) -> Self { Self { $($field: value),+ } }
        }
    };
}

wide_props!(
    f000, f001, f002, f003, f004, f005, f006, f007, f008, f009, f010, f011, f012, f013, f014, f015, f016, f017, f018, f019, f020, f021,
    f022, f023, f024, f025, f026, f027, f028, f029, f030, f031, f032, f033, f034, f035, f036, f037, f038, f039, f040, f041, f042, f043,
    f044, f045, f046, f047, f048, f049, f050, f051, f052, f053, f054, f055, f056, f057, f058, f059, f060, f061, f062, f063, f064, f065,
    f066, f067, f068, f069, f070, f071, f072, f073, f074, f075, f076, f077, f078, f079, f080, f081, f082, f083, f084, f085, f086, f087,
    f088, f089, f090, f091, f092, f093, f094, f095, f096, f097, f098, f099, f100, f101, f102, f103, f104, f105, f106, f107, f108, f109,
    f110, f111, f112, f113, f114, f115, f116, f117, f118, f119, f120, f121, f122, f123, f124, f125, f126, f127,
);

#[test]
fn highest_supported_bit_is_independent_and_included_in_all_mask() {
    let base = WideProps::filled(false);
    let edges = WideProps { f000: true, f127: true, ..base.clone() };

    assert_eq!(base.diff_mask(&edges), WideProps::F000 | WideProps::F127);
    assert!(WideProps::is_empty_mask(WideProps::F000 & WideProps::F127));
    assert_eq!(WideProps::all_mask() & WideProps::F127, WideProps::F127);
    assert_eq!(base.diff_mask(&WideProps::filled(true)), WideProps::all_mask());
}
