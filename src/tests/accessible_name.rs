//! What assistive technology is told about a widget, read back through GTK's own test check:
//! GTK 4.8 has no getter for an accessible property.
use gtk::{glib, glib::translate::ToGlibPtr, prelude::*};

/// `Ok` when `widget`'s accessible label is `expected`, else `Err` with the label it has.
pub(crate) fn label(widget: &impl IsA<gtk::Accessible>, expected: &str) -> Result<(), String> {
    let wanted = std::ffi::CString::new(expected).expect("a label without NUL");
    // SAFETY: `widget` is a live GtkAccessible for the whole call. GTK_ACCESSIBLE_PROPERTY_LABEL
    // takes exactly one variadic argument, a `const char *`: `wanted` is NUL-terminated and
    // outlives the call. GTK returns NULL on a match, else a newly allocated string that this
    // function owns, copies and frees with g_free.
    unsafe {
        let actual = gtk::ffi::gtk_test_accessible_check_property(
            widget.as_ref().to_glib_none().0,
            gtk::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
            wanted.as_ptr(),
        );
        if actual.is_null() {
            return Ok(());
        }
        let text = std::ffi::CStr::from_ptr(actual)
            .to_string_lossy()
            .into_owned();
        glib::ffi::g_free(actual.cast());
        Err(text)
    }
}

/// Fails unless `widget`'s accessible label is `expected`.
pub(crate) fn assert_label(widget: &impl IsA<gtk::Accessible>, expected: &str) {
    if let Err(actual) = label(widget, expected) {
        panic!("accessible label {actual:?}, expected {expected:?}");
    }
}
