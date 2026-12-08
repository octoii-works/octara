use super::Shell;
use crate::os::OsHost;
use octara::runtime::Input;
use octara_core::model::surface::host::HostReply;
use octara_core::model::surface::surface::SystemPreferences;

impl Shell {
    pub(super) fn refresh_system_preferences(&mut self, os: &dyn OsHost) -> Result<(), String> {
        let mut next = self.app.runtime().host_system_preferences();
        next.color_scheme = os.color_scheme().unwrap_or(next.color_scheme);
        next.accent_color = os.accent_color();
        next.reduced_motion = os.reduced_motion().unwrap_or(next.reduced_motion);
        // Sync the public Reduce Transparency preference. Preserve the continuous glass baseline supplied to the runtime.
        next.reduced_transparency = os.reduced_transparency().unwrap_or(next.reduced_transparency);
        next.locale = os.locale().unwrap_or(next.locale);
        next.text_scale = os.text_scale().unwrap_or(next.text_scale);
        next.high_contrast = os.high_contrast().unwrap_or(next.high_contrast);
        next.bold_text = os.bold_text().unwrap_or(next.bold_text);
        next.font_contrast = os.font_contrast().unwrap_or(next.font_contrast);
        next.font_hinting = os.font_hinting().unwrap_or(next.font_hinting);
        let mut capabilities = os.capabilities();
        let metrics = os.control_metrics(next.text_scale);
        let runtime = self.app.runtime();
        capabilities.registered_views.clone_from(runtime.native_views().registered_views());
        if runtime.host_capabilities() != capabilities || runtime.host_control_metrics() != metrics {
            let window = runtime.windows().next().map(|(&window, _)| window);
            if let Some(window) = window {
                self.dispatch(window, Input::Host(HostReply::CapabilitiesChanged { capabilities, metrics }))?;
            } else {
                self.app.runtime_mut().set_host_capabilities(capabilities, metrics).map_err(|error| error.to_string())?;
            }
        }
        self.apply_system_preferences(next)
    }

    pub(super) fn apply_system_preferences(&mut self, next: SystemPreferences) -> Result<(), String> {
        if next == self.app.runtime().host_system_preferences() {
            return Ok(());
        }
        let window = self.app.runtime().windows().next().map(|(&id, _)| id);
        if let Some(window) = window {
            self.dispatch(window, Input::Host(HostReply::SystemPreferencesChanged(next)))?;
        } else {
            self.set_runtime_preferences(next).map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}
