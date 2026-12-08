use super::{Apply, Kind, Widget};
use octara::module::{NativeControlCommon, PropsDiff};
use octara::native_controls::{GaugeProps, ProgressProps};

impl Apply<GaugeProps> for Widget {
    fn kind(_: &GaugeProps) -> Kind {
        Kind::Progress
    }

    fn apply(&self, diff: PropsDiff<'_, GaugeProps>, common: &NativeControlCommon, target: Option<&Self::Target>) {
        let data = ProgressProps { value: Some(diff.new().fraction) };
        let old = diff.old().map(|old| ProgressProps { value: Some(old.fraction) });
        <Self as Apply<ProgressProps>>::apply(self, PropsDiff::between(old.as_ref(), &data), common, target);
    }
}
