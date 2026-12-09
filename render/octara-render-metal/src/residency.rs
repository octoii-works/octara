use crate::{MetalError, target::Device};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::*;

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
pub(crate) type ResidencySetRef = ProtocolObject<dyn MTLResidencySet>;

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
pub(crate) struct Residency {
    set: Retained<ProtocolObject<dyn MTLResidencySet>>,
}

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
pub(crate) struct SharedResidency(Retained<ProtocolObject<dyn MTLResidencySet>>);

// The context serializes allocation edits. Multiple queues may use a committed set.
#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
unsafe impl Send for SharedResidency {}
#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
unsafe impl Sync for SharedResidency {}

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
impl SharedResidency {
    pub(crate) fn new(set: &ResidencySetRef) -> Self {
        // SAFETY: The borrowed object remains live through the retain.
        Self(unsafe { Retained::retain(std::ptr::from_ref(set).cast_mut()) }.expect("live Metal residency set"))
    }

    pub(crate) fn set(&self) -> &ResidencySetRef {
        &self.0
    }
}

// Metal queue residency objects may be retained across threads. The renderer
// serializes allocation edits and commits with a context lock or the window owner.
#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
unsafe impl Send for Residency {}

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
impl Residency {
    pub(crate) fn new(device: &Device, name: &str) -> Result<Self, MetalError> {
        let descriptor = MTLResidencySetDescriptor::new();
        descriptor.setLabel(Some(&objc2_foundation::NSString::from_str(name)));
        let set = device.newResidencySetWithDescriptor_error(&descriptor).map_err(|error| error.to_string())?;
        Ok(Self { set })
    }

    pub(crate) fn set(&self) -> &ResidencySetRef {
        &self.set
    }

    pub(crate) fn add(&mut self, resource: &ProtocolObject<dyn MTLResource>) {
        self.set.addAllocation(ProtocolObject::from_ref(resource));
    }

    pub(crate) fn remove(&mut self, resource: &ProtocolObject<dyn MTLResource>) {
        self.set.removeAllocation(ProtocolObject::from_ref(resource));
    }

    pub(crate) fn commit(&mut self) {
        self.set.commit();
    }
}

// iOS Simulator does not support MTLResidencySet; track live MTLResources and declare
// them via encoder.useResource on every Metal 3 render and compute pass instead.
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod sim {
    use super::*;
    use std::{
        ptr,
        sync::{Arc, Mutex},
    };

    pub(crate) struct TrackedResource(Retained<ProtocolObject<dyn MTLResource>>);

    // SAFETY: Metal resources may be retained and read across threads under synchronization.
    unsafe impl Send for TrackedResource {}
    unsafe impl Sync for TrackedResource {}

    impl TrackedResource {
        fn retain(resource: &ProtocolObject<dyn MTLResource>) -> Self {
            // SAFETY: The borrowed Metal resource stays live across this retain call.
            Self(unsafe { Retained::retain(ptr::from_ref(resource).cast_mut()) }.expect("live Metal resource"))
        }

        pub(crate) fn as_ref(&self) -> &ProtocolObject<dyn MTLResource> {
            &self.0
        }

        fn addr(&self) -> usize {
            ptr::from_ref(&*self.0).addr()
        }
    }

    impl Clone for TrackedResource {
        fn clone(&self) -> Self {
            Self(self.0.clone())
        }
    }

    #[derive(Clone)]
    pub(crate) struct SimulatorResidency(Arc<Mutex<Vec<TrackedResource>>>);

    impl SimulatorResidency {
        pub(crate) fn snapshot(&self) -> Vec<TrackedResource> {
            self.0.lock().expect("simulator Metal residency").clone()
        }
    }

    pub(crate) type ResidencySetRef = SimulatorResidency;

    pub(crate) struct Residency {
        set: SimulatorResidency,
    }

    pub(crate) struct SharedResidency(SimulatorResidency);

    impl SharedResidency {
        pub(crate) fn new(set: &ResidencySetRef) -> Self {
            Self(set.clone())
        }

        pub(crate) fn set(&self) -> &ResidencySetRef {
            &self.0
        }
    }

    impl Residency {
        pub(crate) fn new(_device: &Device, _name: &str) -> Result<Self, MetalError> {
            Ok(Self { set: SimulatorResidency(Arc::new(Mutex::new(Vec::new()))) })
        }

        pub(crate) fn set(&self) -> &ResidencySetRef {
            &self.set
        }

        pub(crate) fn add(&mut self, resource: &ProtocolObject<dyn MTLResource>) {
            let addr = ptr::from_ref(resource).addr();
            let mut resources = self.set.0.lock().expect("simulator Metal residency");
            if !resources.iter().any(|existing| existing.addr() == addr) {
                resources.push(TrackedResource::retain(resource));
            }
        }

        pub(crate) fn remove(&mut self, resource: &ProtocolObject<dyn MTLResource>) {
            let addr = ptr::from_ref(resource).addr();
            let mut resources = self.set.0.lock().expect("simulator Metal residency");
            if let Some(index) = resources.iter().position(|existing| existing.addr() == addr) {
                resources.swap_remove(index);
            }
        }

        pub(crate) fn commit(&mut self) {}
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
pub(crate) use sim::{Residency, ResidencySetRef, SharedResidency, TrackedResource};
