//! The values the providers hand to UI Automation, which owns and frees them.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4, VT_R8, VT_UNKNOWN,
};
use windows::core::{IUnknown, Interface, Result};

/// The numbers `values` as an array of `VT_I4`.
pub(super) fn numbers(values: &[i32]) -> Result<*mut SAFEARRAY> {
    fill(VT_I4, values.len(), |array, i| {
        // SAFETY: `array` holds `values.len()` elements of `VT_I4`; `i` is the index of one, and
        // the element is copied from a live `i32`.
        unsafe { SafeArrayPutElement(array, &raw const i, (&raw const values[at(i)]).cast()) }
    })
}

/// The numbers `values` as an array of `VT_R8`.
pub(super) fn reals(values: &[f64]) -> Result<*mut SAFEARRAY> {
    fill(VT_R8, values.len(), |array, i| {
        // SAFETY: as in `numbers`, with `VT_R8` and `f64`.
        unsafe { SafeArrayPutElement(array, &raw const i, (&raw const values[at(i)]).cast()) }
    })
}

/// A value that holds `object` and its reference, which goes when the value is cleared.
pub(super) fn unknown(object: IUnknown) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_UNKNOWN,
                Anonymous: VARIANT_0_0_0 {
                    punkVal: ManuallyDrop::new(Some(object)),
                },
                ..VARIANT_0_0::default()
            }),
        },
    }
}

/// `objects` as an array of `VT_UNKNOWN`, which takes a reference of its own to each.
pub(super) fn objects<T: Interface>(objects: &[T]) -> Result<*mut SAFEARRAY> {
    fill(VT_UNKNOWN, objects.len(), |array, i| {
        // SAFETY: `array` holds `objects.len()` elements of `VT_UNKNOWN`; for those the element
        // is the interface pointer itself, live during the call, which adds the reference.
        unsafe { SafeArrayPutElement(array, &raw const i, objects[at(i)].as_raw()) }
    })
}

fn at(i: i32) -> usize {
    usize::try_from(i).unwrap_or(0)
}

/// An array of `count` elements of type `kind`, each written by `put`.
fn fill(
    kind: VARENUM,
    count: usize,
    put: impl Fn(*const SAFEARRAY, i32) -> Result<()>,
) -> Result<*mut SAFEARRAY> {
    let count = i32::try_from(count).map_err(|_| E_OUTOFMEMORY)?;
    // SAFETY: a valid element type and count, with no pointers; null when there is no memory.
    let array = unsafe { SafeArrayCreateVector(kind, 0, count.cast_unsigned()) };
    if array.is_null() {
        return Err(E_OUTOFMEMORY.into());
    }
    for i in 0..count {
        if let Err(err) = put(array, i) {
            // SAFETY: created above and handed to nobody else.
            let _ = unsafe { SafeArrayDestroy(array) };
            return Err(err);
        }
    }
    Ok(array)
}
