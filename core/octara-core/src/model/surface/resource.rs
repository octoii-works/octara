//! Shared ownership of native resources exchanged by platform modules.

use std::{
    any::Any,
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    sync::Arc,
};

/// The semantic category of a shared native resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    Image,
    VideoFrame,
    PdfDocument,
    FileBookmark,
}

/// Identifies the semantic category of a [`ResourceRef`].
pub trait ResourceTag: sealed::Sealed + Send + Sync + 'static {
    const KIND: ResourceKind;
}

/// A still image to display or share.
pub enum Image {}

/// A decoded frame from a video or camera.
pub enum VideoFrame {}

/// A native PDF document.
pub enum PdfDocument {}

/// A platform bookmark representing access to a file.
pub enum FileBookmark {}

mod sealed {
    pub trait Sealed {}

    impl Sealed for super::Image {}
    impl Sealed for super::VideoFrame {}
    impl Sealed for super::PdfDocument {}
    impl Sealed for super::FileBookmark {}
}

impl ResourceTag for Image {
    const KIND: ResourceKind = ResourceKind::Image;
}

impl ResourceTag for VideoFrame {
    const KIND: ResourceKind = ResourceKind::VideoFrame;
}

impl ResourceTag for PdfDocument {
    const KIND: ResourceKind = ResourceKind::PdfDocument;
}

impl ResourceTag for FileBookmark {
    const KIND: ResourceKind = ResourceKind::FileBookmark;
}

/// An in-process, shared owner for a tagged native resource.
///
/// Clones, downcasts, and identity checks use the original allocation. Equality
/// and hashing identify that allocation for the lifetime of its owners.
/// The payload must be safe to access and release from any thread. Each backend
/// is responsible for giving its native handle the appropriate ownership and
/// synchronization before placing it in a resource.
///
/// ```compile_fail
/// use octara_core::model::surface::resource::{Image, ResourceRef};
/// use std::cell::Cell;
///
/// let image = ResourceRef::<Image>::new(Cell::new(42));
/// ```
///
/// ```compile_fail
/// use octara_core::model::surface::resource::{Image, ResourceRef, VideoFrame};
///
/// let frame: ResourceRef<VideoFrame> = ResourceRef::<Image>::new(vec![0_u8]);
/// ```
pub struct ResourceRef<T: ResourceTag> {
    payload: Arc<dyn Any + Send + Sync>,
    tag: PhantomData<T>,
}

impl<T: ResourceTag> ResourceRef<T> {
    /// Shares ownership of a thread-safe payload.
    pub fn new<P: Any + Send + Sync>(payload: P) -> Self {
        Self::from_arc(Arc::new(payload))
    }

    /// Retains an existing allocation without copying or rewrapping its payload.
    pub fn from_arc<P: Any + Send + Sync>(payload: Arc<P>) -> Self {
        Self { payload, tag: PhantomData }
    }

    pub const fn kind(&self) -> ResourceKind {
        T::KIND
    }

    /// Borrows the payload if its concrete type matches `P`.
    pub fn downcast_ref<P: Any + Send + Sync>(&self) -> Option<&P> {
        self.payload.downcast_ref()
    }

    /// Converts to a concrete `Arc` or returns this resource on a type mismatch.
    pub fn downcast<P: Any + Send + Sync>(self) -> Result<Arc<P>, Self> {
        self.payload.downcast().map_err(|payload| Self { payload, tag: PhantomData })
    }

    /// Checks whether two references share one resource allocation.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.payload, &other.payload)
    }
}

impl<T: ResourceTag> Clone for ResourceRef<T> {
    fn clone(&self) -> Self {
        Self { payload: self.payload.clone(), tag: PhantomData }
    }
}

impl<T: ResourceTag> PartialEq for ResourceRef<T> {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other)
    }
}

impl<T: ResourceTag> Eq for ResourceRef<T> {}

impl<T: ResourceTag> Hash for ResourceRef<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.payload).cast::<()>().hash(state);
    }
}

impl<T: ResourceTag> fmt::Debug for ResourceRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResourceRef").field("kind", &self.kind()).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn downcasting_preserves_the_original_allocation_and_ownership() {
        let owner = Arc::new(vec![1_u8, 2, 3]);
        let weak = Arc::downgrade(&owner);
        let resource = ResourceRef::<VideoFrame>::from_arc(owner.clone());
        let retained = resource.clone();

        assert_eq!(resource.kind(), ResourceKind::VideoFrame);
        assert!(std::ptr::eq(resource.downcast_ref::<Vec<u8>>().unwrap(), Arc::as_ref(&owner)));
        assert!(resource.downcast_ref::<String>().is_none());

        let returned = resource.downcast::<String>().unwrap_err();
        assert!(returned.ptr_eq(&retained));
        let downcast = returned.downcast::<Vec<u8>>().unwrap();
        assert!(Arc::ptr_eq(&downcast, &owner));

        drop(owner);
        drop(downcast);
        assert!(weak.upgrade().is_some());
        std::thread::spawn(move || drop(retained)).join().unwrap();
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn equality_and_hash_use_identity_and_debug_shows_only_the_kind() {
        let bookmark = ResourceRef::<FileBookmark>::new("private file path");
        let same_value = ResourceRef::<FileBookmark>::new("private file path");
        let seen = HashSet::from([bookmark.clone()]);

        assert!(seen.contains(&bookmark));
        assert!(!seen.contains(&same_value));
        assert_eq!(format!("{bookmark:?}"), "ResourceRef { kind: FileBookmark, .. }");
    }
}
