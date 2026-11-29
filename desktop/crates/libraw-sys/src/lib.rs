//! Rohe FFI-Bindings an LibRaw (C-API aus `libraw/libraw.h`).
//!
//! LibRaw wird in `build.rs` aus dem Submodul `vendor/LibRaw` statisch
//! gebaut. Sichere Huellen liegen in `lumen-raw`.
//!
//! OpenMP ist standardmaessig an und wird mit `LUMEN_OPENMP=0` beim Bauen
//! abgeschaltet (Ruling 10). Die Huellen [`set_num_threads`] und
//! [`max_threads`] gibt es in beiden Faellen, damit kein anderer Crate ein
//! `cfg` braucht.
#![allow(
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    dead_code,
    unnecessary_transmutes,
    clippy::all
)]

include!(concat!(env!("OUT_DIR"), "/bindings.rs"));

/// `true`, wenn LibRaw mit OpenMP gebaut wurde.
pub const OPENMP: bool = cfg!(lumen_openmp);

#[cfg(lumen_openmp)]
mod omp {
    use std::os::raw::c_int;

    unsafe extern "C" {
        pub(super) fn omp_set_num_threads(n: c_int);
        pub(super) fn omp_get_max_threads() -> c_int;
    }
}

/// Setzt die OpenMP-Threadzahl fuer parallele Regionen, die der aufrufende
/// Thread startet (ICV `nthreads-var` des Threads). Ohne OpenMP wirkungslos.
/// `0` wird als `1` behandelt.
pub fn set_num_threads(n: u32) {
    #[cfg(lumen_openmp)]
    {
        let n = std::os::raw::c_int::try_from(n.max(1)).unwrap_or(std::os::raw::c_int::MAX);
        // SAFETY: omp_set_num_threads hat keine Vorbedingungen ausser n > 0.
        unsafe { omp::omp_set_num_threads(n) };
    }
    #[cfg(not(lumen_openmp))]
    let _ = n;
}

/// Threadzahl, die eine vom aufrufenden Thread gestartete parallele Region
/// bekaeme. Ohne OpenMP immer `1`.
pub fn max_threads() -> u32 {
    #[cfg(lumen_openmp)]
    {
        // SAFETY: omp_get_max_threads hat keine Vorbedingungen.
        let n = unsafe { omp::omp_get_max_threads() };
        u32::try_from(n).unwrap_or(1).max(1)
    }
    #[cfg(not(lumen_openmp))]
    {
        1
    }
}
