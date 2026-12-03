//! What IOKit holds of the lid, the user's last input and the idle sleep
//! timer, read in process. IOKit and Core Foundation load at run time, since
//! the release cross-builds macOS against an SDK without Apple frameworks.
use std::ffi::{CStr, c_char, c_void};

use anyhow::{Context, Result, bail};
use shoal_daemon_base::frameworks::Library;

type CFTypeRef = *const c_void;
type CFIndex = isize;
type CFTypeID = usize;
/// `io_object_t`, a Mach port.
type IoObject = u32;

/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;
/// `kCFNumberSInt64Type`.
const SINT64: CFIndex = 4;
/// `kIOMainPortDefault`.
const MAIN_PORT: u32 = 0;

const IOKIT: &CStr = c"/System/Library/Frameworks/IOKit.framework/IOKit";
const CORE_FOUNDATION: &CStr =
    c"/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation";

/// The IOKit and Core Foundation functions the readings call.
struct Functions {
    service_matching: unsafe extern "C" fn(name: *const c_char) -> CFTypeRef,
    get_matching_service: unsafe extern "C" fn(main_port: u32, matching: CFTypeRef) -> IoObject,
    create_property: unsafe extern "C" fn(
        entry: IoObject,
        key: CFTypeRef,
        allocator: CFTypeRef,
        options: u32,
    ) -> CFTypeRef,
    object_release: unsafe extern "C" fn(object: IoObject) -> i32,
    copy_active_preferences: unsafe extern "C" fn() -> CFTypeRef,
    copy_power_sources_info: unsafe extern "C" fn() -> CFTypeRef,
    get_providing_power_source_type: unsafe extern "C" fn(blob: CFTypeRef) -> CFTypeRef,
    dictionary_get_value: unsafe extern "C" fn(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef,
    string_create_with_c_string:
        unsafe extern "C" fn(allocator: CFTypeRef, text: *const c_char, encoding: u32) -> CFTypeRef,
    get_type_id: unsafe extern "C" fn(object: CFTypeRef) -> CFTypeID,
    boolean_get_type_id: unsafe extern "C" fn() -> CFTypeID,
    boolean_get_value: unsafe extern "C" fn(boolean: CFTypeRef) -> u8,
    number_get_type_id: unsafe extern "C" fn() -> CFTypeID,
    number_get_value:
        unsafe extern "C" fn(number: CFTypeRef, kind: CFIndex, value: *mut c_void) -> u8,
    dictionary_get_type_id: unsafe extern "C" fn() -> CFTypeID,
    release: unsafe extern "C" fn(object: CFTypeRef),
}

impl Functions {
    /// The functions, none when a framework or one of its symbols fails to
    /// load.
    fn load() -> Option<Self> {
        let iokit = Library::open(IOKIT)?;
        let core_foundation = Library::open(CORE_FOUNDATION)?;
        // SAFETY: each type is the C signature of the symbol it names.
        unsafe {
            Some(Self {
                service_matching: iokit.function(c"IOServiceMatching")?,
                get_matching_service: iokit.function(c"IOServiceGetMatchingService")?,
                create_property: iokit.function(c"IORegistryEntryCreateCFProperty")?,
                object_release: iokit.function(c"IOObjectRelease")?,
                copy_active_preferences: iokit.function(c"IOPMCopyActivePMPreferences")?,
                copy_power_sources_info: iokit.function(c"IOPSCopyPowerSourcesInfo")?,
                get_providing_power_source_type: iokit
                    .function(c"IOPSGetProvidingPowerSourceType")?,
                dictionary_get_value: core_foundation.function(c"CFDictionaryGetValue")?,
                string_create_with_c_string: core_foundation
                    .function(c"CFStringCreateWithCString")?,
                get_type_id: core_foundation.function(c"CFGetTypeID")?,
                boolean_get_type_id: core_foundation.function(c"CFBooleanGetTypeID")?,
                boolean_get_value: core_foundation.function(c"CFBooleanGetValue")?,
                number_get_type_id: core_foundation.function(c"CFNumberGetTypeID")?,
                number_get_value: core_foundation.function(c"CFNumberGetValue")?,
                dictionary_get_type_id: core_foundation.function(c"CFDictionaryGetTypeID")?,
                release: core_foundation.function(c"CFRelease")?,
            })
        }
    }

    /// A Core Foundation string of `text`.
    fn string(&self, text: &CStr) -> Result<Owned<'_>> {
        // SAFETY: `text` is NUL-terminated; a null allocator is the default.
        let object =
            unsafe { (self.string_create_with_c_string)(std::ptr::null(), text.as_ptr(), UTF8) };
        Owned::new(self, object).context("Core Foundation could not make a string")
    }

    /// `object`'s value, none for null or another type than a boolean.
    ///
    /// # Safety
    ///
    /// `object` is null or a valid Core Foundation object.
    unsafe fn boolean(&self, object: CFTypeRef) -> Option<bool> {
        // SAFETY: the caller guarantees `object`; its type is checked first.
        unsafe {
            let boolean =
                !object.is_null() && (self.get_type_id)(object) == (self.boolean_get_type_id)();
            boolean.then(|| (self.boolean_get_value)(object) != 0)
        }
    }

    /// `object`'s value as a 64-bit integer, none for null, another type
    /// than a number, or a number that does not fit.
    ///
    /// # Safety
    ///
    /// `object` is null or a valid Core Foundation object.
    unsafe fn number(&self, object: CFTypeRef) -> Option<i64> {
        let mut value: i64 = 0;
        // SAFETY: the caller guarantees `object`; its type is checked first,
        // and `value` holds an SInt64.
        let read = unsafe {
            !object.is_null()
                && (self.get_type_id)(object) == (self.number_get_type_id)()
                && (self.number_get_value)(object, SINT64, (&raw mut value).cast()) != 0
        };
        read.then_some(value)
    }

    /// `dictionary`'s value for `key`, which `dictionary` owns; null when
    /// it has none or is no dictionary.
    ///
    /// # Safety
    ///
    /// `dictionary` is null or a valid Core Foundation object, and `key` a
    /// valid one.
    unsafe fn value(&self, dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef {
        // SAFETY: the caller guarantees `dictionary`; its type is checked first.
        unsafe {
            if dictionary.is_null()
                || (self.get_type_id)(dictionary) != (self.dictionary_get_type_id)()
            {
                return std::ptr::null();
            }
            (self.dictionary_get_value)(dictionary, key)
        }
    }
}

/// IOKit's registry and power settings.
pub struct IoKit {
    functions: Functions,
}

impl IoKit {
    /// IOKit, none when it or Core Foundation fails to load.
    pub fn load() -> Option<Self> {
        Functions::load().map(|functions| Self { functions })
    }

    /// The root power domain's `AppleClamshellState` and
    /// `AppleClamshellCausesSleep`, each none when it is missing or no
    /// boolean.
    pub fn clamshell(&self) -> Result<(Option<bool>, Option<bool>)> {
        let root = self.service(c"IOPMrootDomain")?;
        Ok((
            root.boolean(c"AppleClamshellState")?,
            root.boolean(c"AppleClamshellCausesSleep")?,
        ))
    }

    /// The HID system's `HIDIdleTime`, in nanoseconds.
    pub fn hid_idle_time(&self) -> Result<i64> {
        (self.service(c"IOHIDSystem")?.number(c"HIDIdleTime")?)
            .context("IOHIDSystem has no HIDIdleTime")
    }

    /// The `System Sleep Timer`, in minutes, of the power settings in use
    /// for the source powering the Mac now; none when they have none.
    pub fn sleep_timer_minutes(&self) -> Result<Option<i64>> {
        let functions = &self.functions;
        let key = functions.string(c"System Sleep Timer")?;
        // SAFETY: each Copy result is owned and released; the source's name
        // belongs to the power sources' blob, and the settings to the
        // preferences, which outlive the reads of them.
        unsafe {
            let preferences = Owned::new(functions, (functions.copy_active_preferences)())
                .context("IOKit has no active power settings")?;
            let sources = Owned::new(functions, (functions.copy_power_sources_info)())
                .context("IOKit lists no power sources")?;
            let source = (functions.get_providing_power_source_type)(sources.object);
            if source.is_null() {
                bail!("IOKit names no power source in use");
            }
            let settings = functions.value(preferences.object, source);
            Ok(functions.number(functions.value(settings, key.object)))
        }
    }

    /// The first registry entry of the service class `class`.
    fn service(&self, class: &CStr) -> Result<Service<'_>> {
        let name = class.to_string_lossy();
        // SAFETY: `class` is NUL-terminated, and the matching dictionary
        // goes to `IOServiceGetMatchingService`, which consumes it.
        let entry = unsafe {
            let matching = (self.functions.service_matching)(class.as_ptr());
            if matching.is_null() {
                bail!("IOKit could not match {name}");
            }
            (self.functions.get_matching_service)(MAIN_PORT, matching)
        };
        if entry == 0 {
            bail!("IOKit has no {name}");
        }
        Ok(Service {
            entry,
            functions: &self.functions,
        })
    }
}

/// A registry entry this code holds, released when dropped.
struct Service<'a> {
    entry: IoObject,
    functions: &'a Functions,
}

impl Service<'_> {
    /// The entry's boolean property `key`, none when it is missing or no
    /// boolean.
    fn boolean(&self, key: &CStr) -> Result<Option<bool>> {
        let property = self.property(key)?;
        // SAFETY: the property is an object this code owns.
        Ok(property.and_then(|property| unsafe { self.functions.boolean(property.object) }))
    }

    /// The entry's number property `key`, none when it is missing or no
    /// 64-bit integer.
    fn number(&self, key: &CStr) -> Result<Option<i64>> {
        let property = self.property(key)?;
        // SAFETY: the property is an object this code owns.
        Ok(property.and_then(|property| unsafe { self.functions.number(property.object) }))
    }

    /// The entry's property `key`, none when it has none.
    fn property(&self, key: &CStr) -> Result<Option<Owned<'_>>> {
        let key = self.functions.string(key)?;
        // SAFETY: the entry is held, the key is a string, a null allocator
        // is the default and no options are given.
        let object = unsafe {
            (self.functions.create_property)(self.entry, key.object, std::ptr::null(), 0)
        };
        Ok(Owned::new(self.functions, object))
    }
}

impl Drop for Service<'_> {
    fn drop(&mut self) {
        // SAFETY: the entry came from `IOServiceGetMatchingService` and is
        // released once.
        unsafe { (self.functions.object_release)(self.entry) };
    }
}

/// A Core Foundation object this code owns, released when dropped.
struct Owned<'a> {
    object: CFTypeRef,
    functions: &'a Functions,
}

impl<'a> Owned<'a> {
    /// `object`, from a Copy or Create function, none for null.
    fn new(functions: &'a Functions, object: CFTypeRef) -> Option<Self> {
        // Never built for null: dropping one releases it, and `CFRelease`
        // crashes on null.
        if object.is_null() {
            None
        } else {
            Some(Self { object, functions })
        }
    }
}

impl Drop for Owned<'_> {
    fn drop(&mut self) {
        // SAFETY: the object came from a Copy or Create function and is
        // released once.
        unsafe { (self.functions.release)(self.object) }
    }
}
