//! Runtime macOS Objective-C FFI guards for `GPUIView`'s `NSTextInputClient` callbacks.
//!
//! Works around two upstream bugs in `gpui_platform_macos 0.3.0`:
//! 1. `NSRange::to_range` computes `start + length` without saturation, causing overflow panics
//!    in debug builds and `start > end` wraparound panics in release builds when macOS 27.2
//!    `AutoFill` / `UIIntelligenceSupport` / `InputMethodKit` pass `length = NSNotFound` or `usize::MAX`.
//! 2. `attributed_substring_for_proposed_range` writes `*actual_range` without checking
//!    `!actual_range.is_null()`, dereferencing `NULL` whenever AppKit omits `actualRange`.

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use objc2::ffi::{class_getInstanceMethod, method_setImplementation};
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::sel;
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize};

/// Apple 64-bit `NSNotFound` (`NSIntegerMax = 0x7fff_ffff_ffff_ffff`).
pub const NS_NOT_FOUND: usize = isize::MAX as usize;

static GUARDS_INSTALLED: AtomicBool = AtomicBool::new(false);

static ORIG_ATTRIBUTED_SUBSTRING: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_FIRST_RECT: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_INSERT_TEXT: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static ORIG_SET_MARKED_TEXT: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

type AttributedSubstringFn =
    extern "C" fn(&AnyObject, Sel, NSRange, *mut NSRange) -> *mut AnyObject;
type FirstRectFn = extern "C" fn(&AnyObject, Sel, NSRange, *mut NSRange) -> NSRect;
type InsertTextFn = extern "C" fn(&AnyObject, Sel, *mut AnyObject, NSRange);
type SetMarkedTextFn = extern "C" fn(&AnyObject, Sel, *mut AnyObject, NSRange, NSRange);

/// Clamps an Objective-C `NSRange` so `location + length` can never overflow `usize`
/// or wrap to `end < start` inside `gpui_platform_macos::NSRange::to_range`.
pub fn sanitize_ns_range(range: NSRange) -> NSRange {
    if range.location >= NS_NOT_FOUND {
        return NSRange::new(NS_NOT_FOUND, 0);
    }
    let max_len = (NS_NOT_FOUND - 1).saturating_sub(range.location);
    NSRange::new(range.location, range.length.min(max_len))
}

extern "C" fn safe_attributed_substring_for_proposed_range(
    this: &AnyObject,
    cmd: Sel,
    range: NSRange,
    actual_range: *mut NSRange,
) -> *mut AnyObject {
    let orig_ptr = ORIG_ATTRIBUTED_SUBSTRING.load(Ordering::Acquire);
    if orig_ptr.is_null() {
        return ptr::null_mut();
    }
    let safe_range = sanitize_ns_range(range);
    let mut dummy_actual = NSRange::new(0, 0);
    let out_actual = if actual_range.is_null() {
        &mut dummy_actual as *mut NSRange
    } else {
        actual_range
    };
    // SAFETY: `orig_ptr` was atomically stored from `class_getInstanceMethod`'s original IMP for
    // `attributedSubstringForProposedRange:actualRange:`, which matches `AttributedSubstringFn`.
    let orig: AttributedSubstringFn =
        unsafe { std::mem::transmute::<*mut c_void, AttributedSubstringFn>(orig_ptr) };
    catch_unwind(AssertUnwindSafe(|| orig(this, cmd, safe_range, out_actual)))
        .unwrap_or(ptr::null_mut())
}

extern "C" fn safe_first_rect_for_character_range(
    this: &AnyObject,
    cmd: Sel,
    range: NSRange,
    actual_range: *mut NSRange,
) -> NSRect {
    let zero_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
    let orig_ptr = ORIG_FIRST_RECT.load(Ordering::Acquire);
    if orig_ptr.is_null() {
        return zero_rect;
    }
    let safe_range = sanitize_ns_range(range);
    let mut dummy_actual = NSRange::new(0, 0);
    let out_actual = if actual_range.is_null() {
        &mut dummy_actual as *mut NSRange
    } else {
        actual_range
    };
    // SAFETY: `orig_ptr` was atomically stored from `class_getInstanceMethod`'s original IMP for
    // `firstRectForCharacterRange:actualRange:`, which matches `FirstRectFn`.
    let orig: FirstRectFn = unsafe { std::mem::transmute::<*mut c_void, FirstRectFn>(orig_ptr) };
    catch_unwind(AssertUnwindSafe(|| orig(this, cmd, safe_range, out_actual))).unwrap_or(zero_rect)
}

extern "C" fn safe_insert_text(
    this: &AnyObject,
    cmd: Sel,
    text: *mut AnyObject,
    replacement_range: NSRange,
) {
    if text.is_null() {
        return;
    }
    let orig_ptr = ORIG_INSERT_TEXT.load(Ordering::Acquire);
    if orig_ptr.is_null() {
        return;
    }
    let safe_replacement = sanitize_ns_range(replacement_range);
    // SAFETY: `orig_ptr` was atomically stored from `class_getInstanceMethod`'s original IMP for
    // `insertText:replacementRange:`, which matches `InsertTextFn`.
    let orig: InsertTextFn = unsafe { std::mem::transmute::<*mut c_void, InsertTextFn>(orig_ptr) };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        orig(this, cmd, text, safe_replacement);
    }));
}

extern "C" fn safe_set_marked_text(
    this: &AnyObject,
    cmd: Sel,
    text: *mut AnyObject,
    selected_range: NSRange,
    replacement_range: NSRange,
) {
    if text.is_null() {
        return;
    }
    let orig_ptr = ORIG_SET_MARKED_TEXT.load(Ordering::Acquire);
    if orig_ptr.is_null() {
        return;
    }
    let safe_selected = sanitize_ns_range(selected_range);
    let safe_replacement = sanitize_ns_range(replacement_range);
    // SAFETY: `orig_ptr` was atomically stored from `class_getInstanceMethod`'s original IMP for
    // `setMarkedText:selectedRange:replacementRange:`, which matches `SetMarkedTextFn`.
    let orig: SetMarkedTextFn =
        unsafe { std::mem::transmute::<*mut c_void, SetMarkedTextFn>(orig_ptr) };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        orig(this, cmd, text, safe_selected, safe_replacement);
    }));
}

/// # Safety
/// `cls` must be a valid registered Objective-C class pointer, `selector` must refer to an
/// instance method whose ABI matches `new_imp`, and `slot` must exclusively receive the original
/// IMP for that selector.
unsafe fn wrap_method(cls: *const AnyClass, selector: Sel, new_imp: Imp, slot: &AtomicPtr<c_void>) {
    // SAFETY: Caller guarantees `cls` is a valid registered Objective-C class and `new_imp`
    // matches the selector's calling convention.
    let method = unsafe { class_getInstanceMethod(cls, selector) };
    if method.is_null() {
        return;
    }
    // SAFETY: `method` is non-null and owned by the ObjC runtime; replacing its IMP atomically
    // returns the prior IMP which we publish with `Release` ordering before calls can observe it.
    if let Some(prev_imp) = unsafe { method_setImplementation(method, new_imp) } {
        slot.store(prev_imp as *mut c_void, Ordering::Release);
    }
}

/// Installs range-sanitizing and NULL-`actualRange`-safe wrappers on `GPUIView`'s
/// `NSTextInputClient` methods. Must be invoked after `GPUIView` has been registered.
pub fn install_gpui_text_input_guards() {
    let Some(cls) = AnyClass::get(c"GPUIView") else {
        return;
    };
    if GUARDS_INSTALLED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let cls_ptr: *const AnyClass = cls;
    // SAFETY: `GPUIView` is a registered Objective-C class, `GUARDS_INSTALLED` enforces one-time
    // installation, and every `safe_*` wrapper has the exact `extern "C"` ABI of its selector.
    unsafe {
        wrap_method(
            cls_ptr,
            sel!(attributedSubstringForProposedRange:actualRange:),
            std::mem::transmute::<AttributedSubstringFn, Imp>(
                safe_attributed_substring_for_proposed_range,
            ),
            &ORIG_ATTRIBUTED_SUBSTRING,
        );
        wrap_method(
            cls_ptr,
            sel!(firstRectForCharacterRange:actualRange:),
            std::mem::transmute::<FirstRectFn, Imp>(safe_first_rect_for_character_range),
            &ORIG_FIRST_RECT,
        );
        wrap_method(
            cls_ptr,
            sel!(insertText:replacementRange:),
            std::mem::transmute::<InsertTextFn, Imp>(safe_insert_text),
            &ORIG_INSERT_TEXT,
        );
        wrap_method(
            cls_ptr,
            sel!(setMarkedText:selectedRange:replacementRange:),
            std::mem::transmute::<SetMarkedTextFn, Imp>(safe_set_marked_text),
            &ORIG_SET_MARKED_TEXT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_ns_range_prevents_overflow_and_preserves_valid_ranges() {
        assert_eq!(sanitize_ns_range(NSRange::new(0, 14)), NSRange::new(0, 14));
        assert_eq!(
            sanitize_ns_range(NSRange::new(NS_NOT_FOUND, 0)),
            NSRange::new(NS_NOT_FOUND, 0)
        );
        assert_eq!(
            sanitize_ns_range(NSRange::new(NS_NOT_FOUND, 99)),
            NSRange::new(NS_NOT_FOUND, 0)
        );

        let wrapped = sanitize_ns_range(NSRange::new(5, usize::MAX));
        assert_eq!(wrapped.location, 5);
        assert!(wrapped.location.checked_add(wrapped.length).is_some());
        assert!(wrapped.location + wrapped.length < NS_NOT_FOUND);

        let huge_loc = sanitize_ns_range(NSRange::new(usize::MAX, usize::MAX));
        assert_eq!(huge_loc, NSRange::new(NS_NOT_FOUND, 0));
    }
}
