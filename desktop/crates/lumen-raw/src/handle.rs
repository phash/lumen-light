//! RAII-Huelle um `libraw_data_t`. Einzige Stelle mit `unsafe` FFI-Aufrufen.

use std::ffi::CStr;
use std::marker::PhantomData;
use std::os::raw::{c_char, c_int, c_void};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};

use libraw_sys as sys;

use crate::RawError;

/// Geoeffnetes LibRaw-Handle. Leiht sich den Eingabepuffer fuer `'a`:
/// `libraw_open_buffer` kopiert nicht, der Puffer muss leben bis `Drop`.
/// Ebenso das Abbruch-Flag aus `set_cancel`.
pub(crate) struct Handle<'a> {
    ptr: NonNull<sys::libraw_data_t>,
    _buf: PhantomData<&'a [u8]>,
}

/// LibRaw-Fortschritts-Callback: ungleich 0 bricht den laufenden Schritt ab
/// (LibRaw meldet dann `LIBRAW_CANCELLED_BY_CALLBACK`). LibRaw ruft ihn nur
/// ausserhalb paralleler OpenMP-Regionen bzw. nur aus Thread 0 auf (AHD).
unsafe extern "C" fn progress_cb(
    data: *mut c_void,
    _stage: sys::LibRaw_progress,
    _iteration: c_int,
    _expected: c_int,
) -> c_int {
    // SAFETY: data ist der Zeiger aus `set_cancel`; das AtomicBool lebt laut
    // Lebensdauer 'a mindestens so lange wie das Handle.
    let flag = unsafe { &*data.cast_const().cast::<AtomicBool>() };
    c_int::from(flag.load(Ordering::Relaxed))
}

/// Ergebnis von `dcraw_make_mem_*`, freigegeben in `Drop`.
pub(crate) struct MemImage {
    ptr: NonNull<sys::libraw_processed_image_t>,
}

impl<'a> Handle<'a> {
    /// `libraw_init(0)` mit den Decode-Einstellungen, dann `libraw_open_buffer`.
    pub(crate) fn open(bytes: &'a [u8], half_size: bool) -> Result<Self, RawError> {
        if bytes.is_empty() {
            return Err(RawError::Unsupported {
                detail: "leere Datei".to_owned(),
            });
        }
        let handle = Self::init(half_size)?;
        // SAFETY: Puffer lebt laut PhantomData mindestens so lange wie das Handle.
        let code = unsafe {
            sys::libraw_open_buffer(handle.ptr.as_ptr(), bytes.as_ptr().cast(), bytes.len())
        };
        handle.check(code, "open_buffer")?;
        Ok(handle)
    }

    /// `libraw_init(0)` mit den Decode-Einstellungen, noch ohne Eingabe.
    fn init(half_size: bool) -> Result<Self, RawError> {
        OPENS.with(|n| n.set(n.get() + 1));
        // SAFETY: libraw_init allokiert ein neues Handle oder liefert NULL.
        let raw = unsafe { sys::libraw_init(0) };
        let ptr = NonNull::new(raw).ok_or(RawError::OutOfMemory)?;
        let handle = Handle {
            ptr,
            _buf: PhantomData,
        };
        {
            // SAFETY: ptr ist gueltig und exklusiv; Parameter vor open setzen.
            let params = unsafe { &mut (*handle.ptr.as_ptr()).params };
            // = RAW_DECODE_SETTINGS (frontend/src/editor/raw.ts) + outputBps 16.
            params.use_camera_wb = 1;
            params.output_color = 1;
            params.output_bps = 16;
            params.auto_bright_thr = 0.005;
            params.no_auto_bright = 0;
            params.half_size = c_int::from(half_size);
        }
        Ok(handle)
    }

    /// Haengt `flag` als Abbruch-Signal an LibRaws Fortschritts-Callback.
    pub(crate) fn set_cancel(&mut self, flag: &'a AtomicBool) {
        let data = std::ptr::from_ref(flag).cast_mut().cast::<c_void>();
        // SAFETY: gueltiges Handle; flag lebt laut 'a bis nach Drop.
        unsafe { sys::libraw_set_progress_handler(self.ptr.as_ptr(), Some(progress_cb), data) };
    }

    pub(crate) fn unpack(&mut self) -> Result<(), RawError> {
        // SAFETY: gueltiges, geoeffnetes Handle.
        let code = unsafe { sys::libraw_unpack(self.ptr.as_ptr()) };
        self.check(code, "unpack")
    }

    pub(crate) fn dcraw_process(&mut self) -> Result<(), RawError> {
        // SAFETY: gueltiges Handle nach unpack.
        let code = unsafe { sys::libraw_dcraw_process(self.ptr.as_ptr()) };
        self.check(code, "dcraw_process")
    }

    /// Gibt LibRaws Arbeitsbild (`image`, 4 x 16 bit je Pixel) frei; nach
    /// `make_mem_image` braucht es niemand mehr (Optimierungsrunde N7 Task 16:
    /// die Kopie in den Ausgabepuffer lief sonst mit Arbeitsbild, LibRaw-
    /// Ausgabe und Ziel gleichzeitig).
    pub(crate) fn free_image(&mut self) {
        // SAFETY: gueltiges Handle; LibRaw setzt `image` danach auf NULL,
        // `libraw_close` gibt es nicht doppelt frei.
        unsafe { sys::libraw_free_image(self.ptr.as_ptr()) };
    }

    pub(crate) fn make_mem_image(&mut self) -> Result<MemImage, RawError> {
        let mut code: c_int = 0;
        // SAFETY: gueltiges Handle nach dcraw_process; code ist ein gueltiger Zeiger.
        let raw = unsafe { sys::libraw_dcraw_make_mem_image(self.ptr.as_ptr(), &mut code) };
        self.mem_result(raw, code, "dcraw_make_mem_image")
    }

    /// `Ok(false)`, wenn die Datei keine (oder keine lesbare) Vorschau hat.
    pub(crate) fn unpack_thumb(&mut self) -> Result<bool, RawError> {
        // SAFETY: gueltiges, geoeffnetes Handle.
        let code = unsafe { sys::libraw_unpack_thumb(self.ptr.as_ptr()) };
        match code {
            sys::LIBRAW_NO_THUMBNAIL
            | sys::LIBRAW_UNSUPPORTED_THUMBNAIL
            | sys::LIBRAW_REQUEST_FOR_NONEXISTENT_THUMBNAIL => Ok(false),
            _ => self.check(code, "unpack_thumb").map(|()| true),
        }
    }

    pub(crate) fn make_mem_thumb(&mut self) -> Result<MemImage, RawError> {
        let mut code: c_int = 0;
        // SAFETY: gueltiges Handle nach unpack_thumb; code ist ein gueltiger Zeiger.
        let raw = unsafe { sys::libraw_dcraw_make_mem_thumb(self.ptr.as_ptr(), &mut code) };
        self.mem_result(raw, code, "dcraw_make_mem_thumb")
    }

    fn data(&self) -> &sys::libraw_data_t {
        // SAFETY: ptr bleibt bis Drop gueltig; nur lesender Zugriff.
        unsafe { self.ptr.as_ref() }
    }

    pub(crate) fn make(&self) -> String {
        c_chars_to_string(&self.data().idata.make)
    }

    pub(crate) fn model(&self) -> String {
        c_chars_to_string(&self.data().idata.model)
    }

    pub(crate) fn focal_len(&self) -> Option<f32> {
        let f = self.data().other.focal_len;
        (f.is_finite() && f > 0.0).then_some(f)
    }

    /// Objektiv: EXIF `LensModel` (`lens.Lens`), sonst der Name aus der Makernote.
    pub(crate) fn lens(&self) -> Option<String> {
        let l = &self.data().lens;
        [
            c_chars_to_string(&l.Lens),
            c_chars_to_string(&l.makernotes.Lens),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
    }

    /// `other.timestamp` (von LibRaw per `mktime` gebaut, lokale Zeit).
    pub(crate) fn timestamp(&self) -> libc::time_t {
        self.data().other.timestamp
    }

    /// Nikon `NEFCompression` aus der Makernote (0 = nicht gesetzt).
    pub(crate) fn nef_compression(&self) -> u16 {
        self.data().makernotes.nikon.NEFCompression
    }

    /// ISO (`other.iso_speed`), `None` wenn nicht gesetzt.
    pub(crate) fn iso(&self) -> Option<u32> {
        let v = self.data().other.iso_speed;
        (v.is_finite() && v >= 0.5 && v < u32::MAX as f32).then(|| v.round() as u32)
    }

    /// Blende (`other.aperture`).
    pub(crate) fn aperture(&self) -> Option<f32> {
        let v = self.data().other.aperture;
        (v.is_finite() && v > 0.0).then_some(v)
    }

    /// Belichtungszeit in Sekunden (`other.shutter`).
    pub(crate) fn shutter(&self) -> Option<f64> {
        let v = f64::from(self.data().other.shutter);
        (v.is_finite() && v > 0.0).then_some(v)
    }

    /// Sichtbare Bildgroesse (`sizes.width/height`) vor der Drehung; gilt
    /// nach `open_buffer`, `half_size` aendert sie nicht.
    pub(crate) fn size(&self) -> (u32, u32) {
        let s = &self.data().sizes;
        (u32::from(s.width), u32::from(s.height))
    }

    /// LibRaw-Flip-Code (0 = keine Drehung/Spiegelung).
    pub(crate) fn flip(&self) -> i32 {
        self.data().sizes.flip
    }

    fn mem_result(
        &self,
        raw: *mut sys::libraw_processed_image_t,
        code: c_int,
        step: &str,
    ) -> Result<MemImage, RawError> {
        NonNull::new(raw)
            .map(|ptr| MemImage { ptr })
            .ok_or_else(|| {
                // NULL ohne Fehlercode: trotzdem als Fehler melden.
                let code = if code == sys::LIBRAW_SUCCESS {
                    sys::LIBRAW_UNSPECIFIED_ERROR
                } else {
                    code
                };
                match map_mem_image_error(code) {
                    RawError::OutOfMemory => RawError::OutOfMemory,
                    // Sonst mit Schritt und Kamera im Text.
                    _ => self.error_for(code, step),
                }
            })
    }

    /// Prueft einen LibRaw-Rueckgabecode.
    fn check(&self, code: c_int, step: &str) -> Result<(), RawError> {
        if code == sys::LIBRAW_SUCCESS {
            Ok(())
        } else {
            Err(self.error_for(code, step))
        }
    }

    /// Bildet einen LibRaw-Fehlercode (!= SUCCESS) auf `RawError` ab.
    fn error_for(&self, code: c_int, step: &str) -> RawError {
        debug_assert_ne!(code, sys::LIBRAW_SUCCESS, "error_for ohne Fehler ({step})");
        let camera = format!("{} {}", self.make(), self.model());
        let camera = camera.trim();
        let mut detail = format!("{step}: {}", describe_code(code));
        if !camera.is_empty() {
            detail.push_str(&format!(" ({camera})"));
        }
        match code {
            sys::LIBRAW_FILE_UNSUPPORTED | sys::LIBRAW_NOT_IMPLEMENTED => {
                RawError::Unsupported { detail }
            }
            sys::LIBRAW_UNSUFFICIENT_MEMORY => RawError::OutOfMemory,
            sys::LIBRAW_CANCELLED_BY_CALLBACK => RawError::Cancelled,
            _ => RawError::Corrupt { code, detail },
        }
    }
}

impl Handle<'static> {
    /// `libraw_init(0)`, dann `libraw_open_file`: LibRaw liest die Datei
    /// selbst ueber ein gepuffertes `FILE*` und nur die Stellen, die der
    /// Kopf-Parser braucht. Kein mmap (eine gekuerzte Datei ergibt einen
    /// Lesefehler statt SIGBUS) und keine Ganzkopie (Leistung, Review r2
    /// perf). Nur fuer Kopf/Metadaten, nicht fuer den Decode (Ruling 18).
    pub(crate) fn open_file(path: &CStr) -> Result<Self, RawError> {
        let handle = Self::init(false)?;
        // SAFETY: gueltiges Handle; `path` ist eine nullterminierte
        // Zeichenkette, die LibRaw nur waehrend des Aufrufs liest (der
        // Datenstrom oeffnet die Datei selbst und gehoert dem Handle).
        let code = unsafe { sys::libraw_open_file(handle.ptr.as_ptr(), path.as_ptr()) };
        handle.check(code, "open_file")?;
        Ok(handle)
    }
}

impl Drop for Handle<'_> {
    fn drop(&mut self) {
        // SAFETY: ptr stammt aus libraw_init und wird genau einmal freigegeben.
        unsafe { sys::libraw_close(self.ptr.as_ptr()) };
    }
}

impl MemImage {
    /// Bindgen-Typ des C-Enums: unter Linux `u32`, unter MSVC `i32`.
    pub(crate) fn kind(&self) -> sys::LibRaw_image_formats {
        self.header().type_
    }

    pub(crate) fn width(&self) -> u32 {
        u32::from(self.header().width)
    }

    pub(crate) fn height(&self) -> u32 {
        u32::from(self.header().height)
    }

    pub(crate) fn colors(&self) -> u32 {
        u32::from(self.header().colors)
    }

    pub(crate) fn bits(&self) -> u32 {
        u32::from(self.header().bits)
    }

    /// Nutzdaten (`data_size` Bytes hinter dem Kopf).
    pub(crate) fn bytes(&self) -> &[u8] {
        let len = self.header().data_size as usize;
        // Zeiger direkt aus dem Rohzeiger ableiten, nicht aus `&header.data`:
        // eine Referenz auf `[u8; 1]` deckt nur 1 Byte ab (Provenienz).
        // SAFETY: ptr ist gueltig bis Drop; LibRaw allokiert data_size Bytes
        // ab `data` (flexibles Array-Member) in derselben Allokation.
        unsafe {
            let data = std::ptr::addr_of!((*self.ptr.as_ptr()).data).cast::<u8>();
            std::slice::from_raw_parts(data, len)
        }
    }

    fn header(&self) -> &sys::libraw_processed_image_t {
        // SAFETY: ptr bleibt bis Drop gueltig.
        unsafe { self.ptr.as_ref() }
    }
}

impl Drop for MemImage {
    fn drop(&mut self) {
        // SAFETY: ptr stammt aus dcraw_make_mem_* und wird genau einmal freigegeben.
        unsafe { sys::libraw_dcraw_clear_mem(self.ptr.as_ptr()) };
    }
}

/// Bildet den Fehlercode von `dcraw_make_mem_image`/`_thumb` ab. LibRaw meldet
/// dort fehlgeschlagenes `malloc` als errno `ENOMEM` (positiv), nicht als
/// `LIBRAW_UNSUFFICIENT_MEMORY`.
pub(crate) fn map_mem_image_error(errc: c_int) -> RawError {
    if errc == libc::ENOMEM || errc == sys::LIBRAW_UNSUFFICIENT_MEMORY {
        RawError::OutOfMemory
    } else {
        RawError::Corrupt {
            code: errc,
            detail: format!("dcraw_make_mem_image: {}", describe_code(errc)),
        }
    }
}

/// Text zu einem Code: positive Werte sind errno (aus `mem_image.cpp`),
/// negative LibRaw-Codes.
fn describe_code(code: c_int) -> String {
    if code > 0 {
        std::io::Error::from_raw_os_error(code).to_string()
    } else {
        strerror(code)
    }
}

fn strerror(code: c_int) -> String {
    // SAFETY: libraw_strerror liefert immer einen statischen, nullterminierten String.
    let msg = unsafe { sys::libraw_strerror(code) };
    if msg.is_null() {
        return format!("LibRaw-Fehler {code}");
    }
    // SAFETY: siehe oben.
    unsafe { CStr::from_ptr(msg) }
        .to_string_lossy()
        .into_owned()
}

fn c_chars_to_string(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enomem_wird_out_of_memory() {
        assert!(matches!(
            map_mem_image_error(libc::ENOMEM),
            RawError::OutOfMemory
        ));
        assert!(matches!(
            map_mem_image_error(libc::EINVAL),
            RawError::Corrupt { code, .. } if code == libc::EINVAL
        ));
    }

    #[test]
    #[cfg_attr(debug_assertions, should_panic)]
    fn fehler_fuer_erfolg_ist_bug() {
        // Ein Handle braucht keine Datei: libraw_init allein reicht fuer error_for.
        // SAFETY: libraw_init allokiert ein neues Handle; Drop gibt es frei.
        let raw = unsafe { sys::libraw_init(0) };
        let handle = Handle {
            ptr: NonNull::new(raw).expect("libraw_init"),
            _buf: PhantomData,
        };
        let _ = handle.error_for(sys::LIBRAW_SUCCESS, "test");
    }
}

thread_local! {
    /// Anzahl `Handle::open` auf diesem Thread (Testhaken, Review r2 RAW-6).
    static OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Nur fuer Tests: LibRaw-Oeffnungen (`Handle::open`) auf dem aufrufenden
/// Thread.
#[doc(hidden)]
pub fn __libraw_opens_on_this_thread() -> usize {
    OPENS.with(std::cell::Cell::get)
}
