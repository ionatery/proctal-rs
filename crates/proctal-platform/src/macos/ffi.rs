//! Small hand-written bindings for the few system calls `cidre` does not wrap. Every `unsafe`
//! block states the invariant it relies on. Everything here targets macOS 14+.

use std::ffi::{c_char, c_void};

use cidre::{cg, core_audio as ca, os};

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGEventCreate(source: *const c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *const c_void) -> CGPoint;
    fn CGImageGetDataProvider(image: *const c_void) -> *const c_void;
    fn CGImageGetBytesPerRow(image: *const c_void) -> usize;
    fn CGDataProviderCopyData(provider: *const c_void) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    fn CFDataGetLength(data: *const c_void) -> isize;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    // Not exposed by cidre for orphan ids / IO procs we own ourselves.
    fn AudioHardwareDestroyAggregateDevice(device: u32) -> i32;
    fn AudioDeviceDestroyIOProcID(device: ca::Device, proc_id: ca::DeviceIoProcId) -> os::Status;
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
}

pub fn screen_access_granted() -> bool {
    // SAFETY: no arguments, no pointers; available since macOS 11.
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Shows the system prompt the first time; later calls only return the current state.
pub fn request_screen_access() -> bool {
    // SAFETY: as above.
    unsafe { CGRequestScreenCaptureAccess() }
}

/// Global pointer position in CoreGraphics display space (points, origin top-left of the
/// main display), the same space as `SCDisplay.frame`.
pub fn pointer_location() -> Option<(f64, f64)> {
    // SAFETY: `CGEventCreate(NULL)` returns an owned event (or NULL) that we release below;
    // the pointer is only passed to CGEventGetLocation while it is alive.
    unsafe {
        let ev = CGEventCreate(std::ptr::null());
        if ev.is_null() {
            return None;
        }
        let p = CGEventGetLocation(ev);
        CFRelease(ev);
        Some((p.x, p.y))
    }
}

pub struct RawPixels {
    pub data: Vec<u8>,
    pub bytes_per_row: usize,
}

/// Copies the backing pixels of a `CGImage` (as stored, typically 8-bit BGRA premultiplied-first).
pub fn copy_image_pixels(img: &cg::Image) -> Option<RawPixels> {
    let image = img as *const cg::Image as *const c_void;
    // SAFETY: `image` points at a live CGImage for the duration of this function. The data
    // provider is borrowed (Get rule); CGDataProviderCopyData returns an owned CFData (Copy
    // rule) which is released exactly once after copying its bytes out.
    unsafe {
        let bytes_per_row = CGImageGetBytesPerRow(image);
        let provider = CGImageGetDataProvider(image);
        if provider.is_null() {
            return None;
        }
        let cfdata = CGDataProviderCopyData(provider);
        if cfdata.is_null() {
            return None;
        }
        let ptr = CFDataGetBytePtr(cfdata);
        let len = usize::try_from(CFDataGetLength(cfdata)).unwrap_or(0);
        let data = if ptr.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(ptr, len).to_vec()
        };
        CFRelease(cfdata);
        (!data.is_empty()).then_some(RawPixels {
            data,
            bytes_per_row,
        })
    }
}

/// `NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency`.
pub fn reduce_transparency() -> bool {
    // SAFETY: plain Objective-C message sends with no arguments. `objc_msgSend` is cast to the
    // exact signature of each call (`id (*)(id, SEL)` and `BOOL (*)(id, SEL)`); BOOL is read as
    // its low byte, which is correct for both arm64 (bool) and x86_64 (signed char).
    unsafe {
        let cls = objc_getClass(c"NSWorkspace".as_ptr());
        if cls.is_null() {
            return false;
        }
        let send_id: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i8 =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let shared = send_id(cls, sel_registerName(c"sharedWorkspace".as_ptr()));
        if shared.is_null() {
            return false;
        }
        send_bool(
            shared,
            sel_registerName(c"accessibilityDisplayShouldReduceTransparency".as_ptr()),
        ) != 0
    }
}

pub fn destroy_aggregate_device(id: u32) {
    // SAFETY: plain integer id; a stale id just returns an error status.
    let status = unsafe { AudioHardwareDestroyAggregateDevice(id) };
    if status != 0 {
        tracing::debug!("AudioHardwareDestroyAggregateDevice({id}) -> {status}");
    }
}

pub fn destroy_io_proc(device: ca::Device, proc_id: ca::DeviceIoProcId) {
    // SAFETY: `proc_id` was returned by `AudioDeviceCreateIOProcID` for `device` and the device
    // has been stopped, so no callback can still be running.
    let status = unsafe { AudioDeviceDestroyIOProcID(device, proc_id) };
    if !status.is_ok() {
        tracing::debug!("AudioDeviceDestroyIOProcID failed: {status:?}");
    }
}

/// Opens a Privacy & Security pane, e.g. `Privacy_Microphone`.
pub fn open_privacy_pane(pane: &str) {
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
    if let Err(e) = std::process::Command::new("/usr/bin/open").arg(url).spawn() {
        tracing::warn!("could not open System Settings: {e}");
    }
}
