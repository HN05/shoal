//! Apple frameworks loaded at run time, so that the binary links only
//! libSystem: the release cross-builds macOS against an SDK without Apple
//! frameworks.
use std::{
    ffi::{CStr, c_void},
    ptr::NonNull,
};

/// A framework `dlopen` loaded, never closed, so that the functions and
/// values read from it stay valid.
pub struct Library(*mut c_void);

impl Library {
    /// The framework at `path`, none when it does not load.
    pub fn open(path: &CStr) -> Option<Self> {
        // SAFETY: `path` is NUL-terminated.
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        (!handle.is_null()).then_some(Self(handle))
    }

    /// The address of the symbol `name` names, none when the library lacks
    /// it.
    pub fn symbol(&self, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: the handle came from `dlopen`; `name` is NUL-terminated.
        let symbol = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        (!symbol.is_null()).then_some(symbol)
    }

    /// The function `name` names, none when the library lacks it.
    ///
    /// # Safety
    ///
    /// `F` is a function pointer type matching the symbol's signature.
    pub unsafe fn function<F: Copy>(&self, name: &CStr) -> Option<F> {
        const {
            assert!(size_of::<F>() == size_of::<*mut c_void>());
        }
        let symbol = self.symbol(name)?;
        // SAFETY: the caller guarantees `F` is the symbol's function type,
        // which has a pointer's size.
        Some(unsafe { std::mem::transmute_copy(&symbol) })
    }
}

/// A function that releases a Core Foundation object, such as `CFRelease`.
pub type Release = unsafe extern "C" fn(object: *const c_void);

/// A Core Foundation object this code owns, released once when dropped.
pub struct Owned {
    object: NonNull<c_void>,
    release: Release,
}

impl Owned {
    /// `object`, none for null, which is never released: `CFRelease`
    /// crashes on null.
    ///
    /// # Safety
    ///
    /// A non-null `object` came from a Copy or Create function, nothing
    /// else releases it, and `release` releases it.
    pub unsafe fn new(object: *const c_void, release: Release) -> Option<Self> {
        NonNull::new(object.cast_mut()).map(|object| Self { object, release })
    }

    /// The object, valid while this lives.
    pub fn get(&self) -> *const c_void {
        self.object.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: `new`'s caller handed the object over with the function
        // that releases it, and this releases it once.
        unsafe { (self.release)(self.object.as_ptr()) }
    }
}

#[cfg(test)]
mod tests;
