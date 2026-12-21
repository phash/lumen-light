//! Bruecke App ↔ Katalog (Plan N6 Task 12, Builder-Ruling 3 und 8).
//!
//! Die App spricht den Katalog nur ueber `CatalogPort` an: `lumen_catalog::
//! Catalog` im echten Lauf, `tests/common::FakeCatalog` in den kittests.
//! Alle Methoden kehren sofort zurueck, Ergebnisse kommen ueber `poll()`
//! (nur aus `logic()`). Tasks 17–19 erweitern Port und Fake um ihre
//! Methoden (Task 19: `set_xmp_write`, `set_xmp_label_lang`).
//!
//! Dazu: `row_cache` (einziger Lesepfad fuer Zeilen in `ui()`), `textures`
//! (Textur-LRU nach Bytes), `thumb_io` (`lumen-thumb-io`) und die
//! Kernzahlen fuer `CpuBudget` (A68).

pub mod row_cache;
pub mod textures;
pub mod thumb_io;

use std::path::PathBuf;
use std::sync::Arc;

use lumen_catalog::query::LibraryQuery;
use lumen_catalog::xmp::LabelLang;
use lumen_catalog::{
    CardId, CardImportPlan, Catalog, CatalogEvent, EditVersion, FolderId, ImageId, JobId,
    MarketplacePreset, OpenMode, OwnRemote, OwnWrites, PresetId, PresetOrigin, ReconcileReason,
    RenderedThumb, ThumbScope,
};
use lumen_core::edit_state::ImageEditState;
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::library::sharpness::SharpnessRecord;
use lumen_core::presets::PresetBody;
use lumen_core::profile_groups::GroupSet;
use lumen_core::sched::CpuBudget;
use lumen_sidecar::DiskState;
use lumen_sidecar::app_dirs::StorageRoots;

/// Die `Catalog`-Methoden der Tasks 4–10 (N7: Presets, Revision am
/// `upsert_edit`) mit identischen Signaturen, plus `poll`. Testhaken (`__*`) gehoeren nicht dazu.
pub trait CatalogPort {
    fn load_edit(&self, id: ImageId, req: u64);
    /// N7 Lupe: Bearbeitung auf dem Lese-Thread → `CatalogEvent::EditRead`.
    fn read_edit(&self, id: ImageId, req: u64);
    fn restore_backup(&self, backup: PathBuf);
    fn recreate(&self);
    fn query(&self, q: LibraryQuery, generation: u64);
    fn fetch_rows(&self, ids: Vec<ImageId>, generation: u64);
    fn set_meta(&self, ids: Vec<ImageId>, patch: ImageMetaPatch, req: u64);
    /// N11 Schaerfe-Check: Bilder ohne gueltiges Urteil (Lese-Thread) →
    /// `CatalogEvent::SharpnessCandidates`.
    fn sharpness_candidates(&self, ids: Vec<ImageId>, req: u64);
    /// N11: Urteil speichern → `ImagesChanged(vec![id])`, Fehler → `Error`.
    fn set_sharpness(&self, id: ImageId, rec: SharpnessRecord);
    /// N7: `expected_revision` = Revision beim Oeffnen bzw. letzten
    /// Speichern (`None` = keine Zeile); falsch → `EditConflict`,
    /// Writer-Fehler → `Error` + `EditFailed` (Task 10 Fix-Runde 2).
    fn upsert_edit(
        &self,
        id: ImageId,
        state: &ImageEditState,
        at_ms: i64,
        expected_revision: Option<i64>,
        req: u64,
    );
    /// N7 Presets: Liste (Lese-Thread) → `PresetsListed`.
    fn list_presets(&self, req: u64);
    /// → `PresetCreated` bzw. `PresetFailed`. `false`: der Writer nimmt
    /// keine Auftraege mehr an, es kommt keine Antwort (N7 Task 13).
    fn create_preset(&self, name: String, body: PresetBody, origin: PresetOrigin, req: u64)
    -> bool;
    /// → `PresetChanged` bzw. `PresetFailed`; `false` wie `create_preset`.
    fn replace_preset_body(&self, id: PresetId, body: PresetBody, req: u64) -> bool;
    /// → `PresetDeleted` bzw. `PresetFailed`; `false` wie `create_preset`.
    fn delete_preset(&self, id: PresetId, req: u64) -> bool;
    /// N9: Marketplace-Preset anlegen → `MarketplacePresetAdded`; `false`
    /// wie `create_preset`.
    fn add_marketplace_preset(&self, dl: MarketplacePreset, req: u64) -> bool;
    /// N9: Server-ID eines eigenen Presets mit `publishedAt` (ms UTC) und
    /// Konto-Merkmal (R15) setzen bzw. loeschen → `PresetChanged` bzw.
    /// `PresetFailed`; `false` wie `create_preset`.
    fn set_preset_remote(&self, id: PresetId, remote: Option<OwnRemote>, req: u64) -> bool;
    fn remove_images(&self, ids: Vec<ImageId>, req: u64);
    fn dismiss_card(&self, card: CardId);
    fn import_folder(&self, root: PathBuf) -> JobId;
    fn rescan_folder(&self, id: FolderId) -> JobId;
    fn remove_folder(&self, id: FolderId, req: u64);
    fn prioritize(&self, visible: Vec<ImageId>);
    fn set_cpu(&self, budget: CpuBudget);
    fn cancel(&self, job: JobId);
    fn take_fingerprint(&self, id: ImageId, size: u64, mtime_ns: i64, sha: [u8; 32]);
    fn own_writes(&self) -> Arc<OwnWrites>;
    fn reconcile(&self, reason: ReconcileReason);
    /// Begleitdatei des Standes `version` (Revision + `edit_hash`)
    /// geschrieben (Ruling 10; veraltet → `SidecarObsolete`).
    fn sidecar_written(&self, id: ImageId, version: EditVersion, sig: DiskState, saved_at: String);
    /// Veraltete Begleitdatei behandelt (`SidecarObsolete`): vorgemerkte
    /// Loeschung mit dieser SHA-256 entfaellt.
    fn sidecar_delete_done(&self, id: ImageId, sha256: [u8; 32]);
    /// N7 Task 11: Preset auf `ids` anwenden → `BatchApplied`/`BatchFailed`.
    /// `false`: Writer beendet, keine Antwort (wie `create_preset`).
    fn apply_batch(&self, ids: Vec<ImageId>, preset: PresetId, groups: GroupSet, req: u64) -> bool;
    /// → `BatchUndoStatus`; `false` wie `apply_batch`.
    fn batch_undo_status(&self, req: u64) -> bool;
    /// → `BatchUndone`/`BatchUndoFailed`; `false` wie `apply_batch`.
    fn undo_batch(&self, req: u64) -> bool;
    fn sidecar_failed(&self, id: ImageId);
    fn store_thumb(&self, id: ImageId, t: RenderedThumb);
    fn want_1600(&self, id: ImageId);
    fn rebuild_thumbs(&self, scope: ThumbScope) -> JobId;
    fn evict_1600(&self, max_bytes: u64);
    fn thumbs_path(&self) -> PathBuf;
    fn card_scan(&self, card: CardId, target_root: PathBuf) -> JobId;
    fn card_import(&self, plan: CardImportPlan) -> JobId;
    fn free_space(&self, path: PathBuf, req: u64);
    fn set_photo_root(&self, root: PathBuf, req: u64);
    /// Liegt `path` auf einer Speicherkarte (A47, gleiche Pruefung wie
    /// `set_photo_root` und der Kamera-Import)? Liest das Dateisystem: nur
    /// aus `logic()`, nie aus `ui()`.
    fn target_on_card(&self, path: &std::path::Path) -> bool;
    /// Kartenwurzeln ohne Dateizugriff (`Catalog::card_guard_roots`).
    fn card_guard_roots(&self) -> Vec<PathBuf>;
    fn set_xmp_write(&self, on: bool);
    fn set_xmp_label_lang(&self, lang: LabelLang);
    fn poll(&self) -> Vec<CatalogEvent>;
}

/// Oeffnet einen Katalog in gegebenen Wurzeln (N11): beim Start mit
/// `AwaitFolder`, bei „Erneut versuchen“ und nach der Ordnerwahl. Echt:
/// `SystemCatalogOpener`, Tests: `tests/common/fake_catalog::FakeCatalogOpener`.
pub trait CatalogOpener {
    /// Asynchron wie `Catalog::open_with_mode`; Ergebnis per `poll`.
    fn open(&self, roots: &StorageRoots, mode: OpenMode) -> Box<dyn CatalogPort>;
}

/// `lumen_catalog::Catalog::open_with_mode`, weckt `ctx` bei Ereignissen.
pub struct SystemCatalogOpener {
    pub ctx: egui::Context,
}

impl CatalogOpener for SystemCatalogOpener {
    fn open(&self, roots: &StorageRoots, mode: OpenMode) -> Box<dyn CatalogPort> {
        let paths = lumen_catalog::CatalogPaths {
            data_dir: roots.data_dir.clone(),
            cache_dir: roots.cache_dir.clone(),
        };
        let ctx = self.ctx.clone();
        let notify: lumen_catalog::Notify = Arc::new(move || ctx.request_repaint());
        Box::new(Catalog::open_with_mode(paths, mode, notify))
    }
}

impl CatalogPort for Catalog {
    fn load_edit(&self, id: ImageId, req: u64) {
        Catalog::load_edit(self, id, req);
    }
    fn read_edit(&self, id: ImageId, req: u64) {
        Catalog::read_edit(self, id, req);
    }
    fn restore_backup(&self, backup: PathBuf) {
        Catalog::restore_backup(self, backup);
    }
    fn recreate(&self) {
        Catalog::recreate(self);
    }
    fn query(&self, q: LibraryQuery, generation: u64) {
        Catalog::query(self, q, generation);
    }
    fn fetch_rows(&self, ids: Vec<ImageId>, generation: u64) {
        Catalog::fetch_rows(self, ids, generation);
    }
    fn set_meta(&self, ids: Vec<ImageId>, patch: ImageMetaPatch, req: u64) {
        Catalog::set_meta(self, ids, patch, req);
    }
    fn sharpness_candidates(&self, ids: Vec<ImageId>, req: u64) {
        Catalog::sharpness_candidates(self, ids, req);
    }
    fn set_sharpness(&self, id: ImageId, rec: SharpnessRecord) {
        Catalog::set_sharpness(self, id, rec);
    }
    fn upsert_edit(
        &self,
        id: ImageId,
        state: &ImageEditState,
        at_ms: i64,
        expected_revision: Option<i64>,
        req: u64,
    ) {
        Catalog::upsert_edit(self, id, state, at_ms, expected_revision, req);
    }
    fn list_presets(&self, req: u64) {
        Catalog::list_presets(self, req);
    }
    fn create_preset(
        &self,
        name: String,
        body: PresetBody,
        origin: PresetOrigin,
        req: u64,
    ) -> bool {
        Catalog::create_preset(self, name, body, origin, req)
    }
    fn replace_preset_body(&self, id: PresetId, body: PresetBody, req: u64) -> bool {
        Catalog::replace_preset_body(self, id, body, req)
    }
    fn delete_preset(&self, id: PresetId, req: u64) -> bool {
        Catalog::delete_preset(self, id, req)
    }
    fn add_marketplace_preset(&self, dl: MarketplacePreset, req: u64) -> bool {
        Catalog::add_marketplace_preset(self, dl, req)
    }
    fn set_preset_remote(&self, id: PresetId, remote: Option<OwnRemote>, req: u64) -> bool {
        Catalog::set_preset_remote(self, id, remote, req)
    }
    fn remove_images(&self, ids: Vec<ImageId>, req: u64) {
        Catalog::remove_images(self, ids, req);
    }
    fn dismiss_card(&self, card: CardId) {
        Catalog::dismiss_card(self, card);
    }
    fn import_folder(&self, root: PathBuf) -> JobId {
        Catalog::import_folder(self, root)
    }
    fn rescan_folder(&self, id: FolderId) -> JobId {
        Catalog::rescan_folder(self, id)
    }
    fn remove_folder(&self, id: FolderId, req: u64) {
        Catalog::remove_folder(self, id, req);
    }
    fn prioritize(&self, visible: Vec<ImageId>) {
        Catalog::prioritize(self, visible);
    }
    fn set_cpu(&self, budget: CpuBudget) {
        Catalog::set_cpu(self, budget);
    }
    fn cancel(&self, job: JobId) {
        Catalog::cancel(self, job);
    }
    fn take_fingerprint(&self, id: ImageId, size: u64, mtime_ns: i64, sha: [u8; 32]) {
        Catalog::take_fingerprint(self, id, size, mtime_ns, sha);
    }
    fn own_writes(&self) -> Arc<OwnWrites> {
        Catalog::own_writes(self)
    }
    fn reconcile(&self, reason: ReconcileReason) {
        Catalog::reconcile(self, reason);
    }
    fn sidecar_written(&self, id: ImageId, version: EditVersion, sig: DiskState, saved_at: String) {
        Catalog::sidecar_written(self, id, version, sig, saved_at);
    }
    fn sidecar_delete_done(&self, id: ImageId, sha256: [u8; 32]) {
        Catalog::sidecar_delete_done(self, id, sha256);
    }
    fn apply_batch(&self, ids: Vec<ImageId>, preset: PresetId, groups: GroupSet, req: u64) -> bool {
        Catalog::apply_batch(self, ids, preset, groups, req)
    }
    fn batch_undo_status(&self, req: u64) -> bool {
        Catalog::batch_undo_status(self, req)
    }
    fn undo_batch(&self, req: u64) -> bool {
        Catalog::undo_batch(self, req)
    }
    fn sidecar_failed(&self, id: ImageId) {
        Catalog::sidecar_failed(self, id);
    }
    fn store_thumb(&self, id: ImageId, t: RenderedThumb) {
        Catalog::store_thumb(self, id, t);
    }
    fn want_1600(&self, id: ImageId) {
        Catalog::want_1600(self, id);
    }
    fn rebuild_thumbs(&self, scope: ThumbScope) -> JobId {
        Catalog::rebuild_thumbs(self, scope)
    }
    fn evict_1600(&self, max_bytes: u64) {
        Catalog::evict_1600(self, max_bytes);
    }
    fn thumbs_path(&self) -> PathBuf {
        Catalog::thumbs_path(self)
    }
    fn card_scan(&self, card: CardId, target_root: PathBuf) -> JobId {
        Catalog::card_scan(self, card, target_root)
    }
    fn card_import(&self, plan: CardImportPlan) -> JobId {
        Catalog::card_import(self, plan)
    }
    fn free_space(&self, path: PathBuf, req: u64) {
        Catalog::free_space(self, path, req);
    }
    fn set_photo_root(&self, root: PathBuf, req: u64) {
        Catalog::set_photo_root(self, root, req);
    }
    fn target_on_card(&self, path: &std::path::Path) -> bool {
        Catalog::target_on_card(self, path)
    }
    fn card_guard_roots(&self) -> Vec<PathBuf> {
        Catalog::card_guard_roots(self)
    }
    fn set_xmp_write(&self, on: bool) {
        Catalog::set_xmp_write(self, on);
    }
    fn set_xmp_label_lang(&self, lang: LabelLang) {
        Catalog::set_xmp_label_lang(self, lang);
    }
    fn poll(&self) -> Vec<CatalogEvent> {
        Catalog::poll(self)
    }
}

// ----- Kernzahlen (A68) -----

/// Physische Kerne aus den Paaren (`physical_package_id`, `core_id`) aller
/// logischen CPUs: jedes eindeutige Paar ist ein Kern (gleiche `core_id`
/// auf zwei Sockeln zaehlt doppelt). Leer → 0.
pub fn physical_cores(topology: &[(u32, u32)]) -> usize {
    let mut paare = topology.to_vec();
    paare.sort_unstable();
    paare.dedup();
    paare.len()
}

/// Logische und physische Kerne dieses Rechners als `CpuBudget`.
/// Unbekannte physische Zahl → logische Zahl.
pub fn system_cpu_budget() -> CpuBudget {
    let logical = std::thread::available_parallelism().map_or(1, |n| n.get());
    let physical = match system_physical_cores() {
        0 => logical,
        n => n.min(logical),
    };
    CpuBudget::new(physical, logical)
}

/// Linux: `/sys/devices/system/cpu/cpu*/topology/{physical_package_id,
/// core_id}`.
#[cfg(target_os = "linux")]
fn system_physical_cores() -> usize {
    let lies = |p: PathBuf| -> Option<u32> { std::fs::read_to_string(p).ok()?.trim().parse().ok() };
    let Ok(dir) = std::fs::read_dir("/sys/devices/system/cpu") else {
        return 0;
    };
    let mut paare = Vec::new();
    for e in dir.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        let Some(nummer) = name.strip_prefix("cpu") else {
            continue;
        };
        if nummer.is_empty() || !nummer.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let topo = e.path().join("topology");
        if let (Some(pkg), Some(core)) = (
            lies(topo.join("physical_package_id")),
            lies(topo.join("core_id")),
        ) {
            paare.push((pkg, core));
        }
    }
    physical_cores(&paare)
}

/// Windows: `GetLogicalProcessorInformationEx(RelationProcessorCore)`, ein
/// Eintrag je physischem Kern.
#[cfg(windows)]
fn system_physical_cores() -> usize {
    use windows_sys::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, RelationProcessorCore,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    let mut len: u32 = 0;
    // SAFETY: erster Aufruf nur fuer die Laenge (Puffer NULL, Laenge 0).
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len)
    };
    if len == 0 {
        return 0;
    }
    // u64-Puffer: ausreichend ausgerichtet fuer die Struktur.
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    let ptr = buf
        .as_mut_ptr()
        .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: Puffer mit mindestens `len` Bytes.
    let ok = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, ptr, &mut len) };
    if ok == 0 {
        return 0;
    }
    let bytes = buf.as_ptr().cast::<u8>();
    let mut off = 0usize;
    let mut n = 0usize;
    while off + std::mem::size_of::<u32>() * 2 <= len as usize {
        // SAFETY: `off` liegt im beschriebenen Teil; jeder Eintrag beginnt
        // mit `Relationship` und `Size` (u32).
        let size = unsafe { std::ptr::read_unaligned(bytes.add(off + 4).cast::<u32>()) } as usize;
        if size == 0 {
            break;
        }
        n += 1;
        off += size;
    }
    n
}

#[cfg(not(any(target_os = "linux", windows)))]
fn system_physical_cores() -> usize {
    0
}
