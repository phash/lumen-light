//! `FakeCatalog`: deterministischer `CatalogPort` fuer die Bibliotheks-
//! kittests (Builder-Ruling 3). Zeichnet jeden Aufruf auf, liefert die mit
//! `push` eingelegten Ereignisse bei `poll` und keine Threads.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lumen::catalog_bridge::{CatalogOpener, CatalogPort};
use lumen_catalog::query::LibraryQuery;
use lumen_catalog::xmp::LabelLang;
use lumen_catalog::{
    CardId, CardImportPlan, CatalogEvent, EditVersion, FolderId, ImageId, JobId, MarketplacePreset,
    OpenMode, OwnRemote, OwnWrites, PresetId, PresetOrigin, ReconcileReason, RenderedThumb,
    SharpCandidate, ThumbScope,
};
use lumen_core::edit_state::ImageEditState;
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::library::sharpness::SharpnessRecord;
use lumen_core::presets::PresetBody;
use lumen_core::profile_groups::GroupSet;
use lumen_core::sched::CpuBudget;
use lumen_sidecar::DiskState;
use lumen_sidecar::app_dirs::StorageRoots;

/// Ein aufgezeichneter Aufruf.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    LoadEdit(ImageId, u64),
    ReadEdit(ImageId, u64),
    RestoreBackup(PathBuf),
    Recreate,
    Query(LibraryQuery, u64),
    FetchRows(Vec<ImageId>, u64),
    SetMeta(Vec<ImageId>, ImageMetaPatch, u64),
    /// N11: Kandidaten des Schaerfe-Checks.
    SharpnessCandidates {
        ids: Vec<ImageId>,
        req: u64,
    },
    /// N11: Urteil speichern.
    SetSharpness {
        id: ImageId,
        rec: SharpnessRecord,
    },
    /// (Bild, erwartete Revision, req).
    UpsertEdit(ImageId, Option<i64>, u64),
    ListPresets(u64),
    CreatePreset(String, PresetOrigin, u64),
    ReplacePresetBody(PresetId, u64),
    DeletePreset(PresetId, u64),
    /// N9: (Server-ID, req); der ganze Auftrag in `marketplace_added()`.
    AddMarketplacePreset(String, u64),
    /// N9: (Preset, Server-ID/publishedAt/Konto-Merkmal, req).
    SetPresetRemote(PresetId, Option<OwnRemote>, u64),
    RemoveImages(Vec<ImageId>, u64),
    DismissCard(CardId),
    ImportFolder(PathBuf),
    RescanFolder(FolderId),
    RemoveFolder(FolderId, u64),
    Prioritize(Vec<ImageId>),
    SetCpu(CpuBudget),
    Cancel(JobId),
    TakeFingerprint(ImageId),
    Reconcile(ReconcileReason),
    SidecarWritten(ImageId),
    SidecarFailed(ImageId),
    /// N7 Task 11: (Bilder, Preset, Gruppen, req).
    ApplyBatch(Vec<ImageId>, PresetId, GroupSet, u64),
    BatchUndoStatus(u64),
    UndoBatch(u64),
    SidecarDeleteDone(ImageId),
    StoreThumb(ImageId),
    Want1600(ImageId),
    RebuildThumbs(ThumbScope),
    Evict1600(u64),
    CardScan(CardId, PathBuf),
    CardImport(CardImportPlan),
    FreeSpace(PathBuf, u64),
    SetPhotoRoot(PathBuf, u64),
    SetXmpWrite(bool),
    SetXmpLabelLang(LabelLang),
}

impl Call {
    /// Aendert der Aufruf den Katalog (oder dessen Cache)?
    pub fn is_write(&self) -> bool {
        !matches!(
            self,
            Call::LoadEdit(..)
                | Call::ReadEdit(..)
                | Call::ListPresets(_)
                | Call::BatchUndoStatus(_)
                | Call::Query(..)
                | Call::FetchRows(..)
                | Call::SharpnessCandidates { .. }
                | Call::DismissCard(_)
                | Call::Prioritize(_)
                | Call::SetCpu(_)
                | Call::Cancel(_)
                | Call::CardScan(..)
                | Call::FreeSpace(..)
                | Call::SetXmpWrite(_)
                | Call::SetXmpLabelLang(_)
        )
    }
}

/// Ein aufgezeichnetes `upsert_edit`.
#[derive(Clone, Debug)]
pub struct Upserted {
    pub id: ImageId,
    pub expected: Option<i64>,
    pub state: ImageEditState,
    pub at_ms: i64,
}

/// Wird bei jedem aufgezeichneten Aufruf gerufen (Reihenfolge-Pruefungen).
pub type Probe = Arc<dyn Fn(&Call) + Send + Sync>;

/// N11: beantwortet `sharpness_candidates` (siehe `set_sharpness_candidates`).
pub type SharpAnswer = Arc<dyn Fn(&[ImageId]) -> Vec<SharpCandidate> + Send + Sync>;

struct Inner {
    probe: Option<Probe>,
    calls: Vec<Call>,
    events: VecDeque<CatalogEvent>,
    thumbs_path: PathBuf,
    next_job: u64,
    own: Arc<OwnWrites>,
    /// `store_thumb` (N6 Task 20).
    stored: Vec<(ImageId, RenderedThumb)>,
    /// Pfade, die `target_on_card` als Karte meldet (Praefix).
    card_targets: Vec<PathBuf>,
    /// `upsert_edit` beantwortet sich selbst mit `EditStored` (Revision =
    /// erwartete + 1) wie ein freier Writer; aus = Writer blockiert, der
    /// Test antwortet per `push` (N7 Task 10).
    auto_edit_answer: bool,
    /// Selbst-Antwort ist ein Writer-Fehler (`Error` + `EditFailed`).
    fail_edits: bool,
    /// Alle `upsert_edit` samt Stand.
    upserted: Vec<Upserted>,
    /// `sidecar_written` je (Bild, Version) (Ruling 10, Abschluss-Review
    /// R2 catalog 1).
    written_versions: Vec<(ImageId, EditVersion)>,
    /// N7 Task 12: `create_preset` (Name, Body) und `replace_preset_body`
    /// (Preset, Body).
    created_presets: Vec<(String, PresetBody)>,
    replaced_presets: Vec<(PresetId, PresetBody)>,
    /// N9: alle `add_marketplace_preset`-Auftraege.
    marketplace_added: Vec<MarketplacePreset>,
    /// N7 Task 13: Writer beendet, Preset- und Batch-Auftraege werden
    /// nicht angenommen (`false`, keine Antwort).
    writer_gone: bool,
    /// Stand und Revision je Bild, wie der echte Writer sie fuehrt
    /// (Abschluss-Review Nachlauf app-data 3): gesetzt ueber eingelegte
    /// `Edit`-/`EditStored`-/`EditConflict`-Ereignisse, `set_revision` und
    /// selbst beantwortete `upsert_edit`. Fehlt ein Bild, gilt 0 (keine
    /// Zeile).
    edits: HashMap<ImageId, (Option<ImageEditState>, i64)>,
    /// Nach selbst beantwortetem `EditStored` wie der Writer
    /// `ImagesChanged(vec![id])` einreihen (Standard aus: Alttests
    /// beantworten `load_edit` von Hand).
    echo_images_changed: bool,
    /// `load_edit` selbst mit dem gefuehrten Stand beantworten.
    auto_load_answer: bool,
    /// Zahl der `target_on_card`-Aufrufe (synchrone Dateizugriffe des
    /// echten Katalogs, nie aus `logic()` fuer den YAML-Export).
    target_on_card_calls: usize,
    /// N11: Selbst-Antwort auf `sharpness_candidates`; `None` = der Test
    /// antwortet per `push`.
    sharp_answer: Option<SharpAnswer>,
}

/// Geteilter Griff: die App haelt eine Kopie als `Box<dyn CatalogPort>`,
/// der Test die andere.
#[derive(Clone)]
pub struct FakeCatalog {
    inner: Arc<Mutex<Inner>>,
}

impl Default for FakeCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeCatalog {
    pub fn new() -> Self {
        let thumbs_path = std::env::temp_dir().join(format!(
            "lumen-fake-catalog-{}-fehlt/thumbs.sqlite",
            std::process::id()
        ));
        FakeCatalog {
            inner: Arc::new(Mutex::new(Inner {
                probe: None,
                calls: Vec::new(),
                events: VecDeque::new(),
                thumbs_path,
                next_job: 1,
                own: Arc::new(OwnWrites::new()),
                stored: Vec::new(),
                card_targets: Vec::new(),
                auto_edit_answer: true,
                fail_edits: false,
                upserted: Vec::new(),
                written_versions: Vec::new(),
                created_presets: Vec::new(),
                replaced_presets: Vec::new(),
                marketplace_added: Vec::new(),
                writer_gone: false,
                edits: HashMap::new(),
                echo_images_changed: false,
                auto_load_answer: false,
                target_on_card_calls: 0,
                sharp_answer: None,
            })),
        }
    }

    /// `target_on_card` meldet `p` und alles darunter als Karte (Urteil
    /// des Katalogs, unabhaengig von der App-Pruefung).
    pub fn set_card_target(&self, p: PathBuf) {
        self.lock().card_targets.push(p);
    }

    /// N11: `sharpness_candidates` antwortet selbst mit
    /// `SharpnessCandidates { items: f(ids), valid: ids - items }` (per
    /// `push`, also beim naechsten `poll`).
    pub fn set_sharpness_candidates(
        &self,
        f: impl Fn(&[ImageId]) -> Vec<SharpCandidate> + Send + Sync + 'static,
    ) {
        self.lock().sharp_answer = Some(Arc::new(f));
    }

    /// Cache-Datei fuer `thumbs_path` (Tests mit echtem `thumbs.sqlite`).
    pub fn set_thumbs_path(&self, p: PathBuf) {
        self.lock().thumbs_path = p;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    fn rec(&self, c: Call) {
        let probe = self.lock().probe.clone();
        if let Some(p) = probe {
            p(&c);
        }
        self.lock().calls.push(c);
    }

    /// Haken bei jedem Aufruf (vor dem Aufzeichnen).
    pub fn set_probe(&self, p: Probe) {
        self.lock().probe = Some(p);
    }

    /// Ereignis fuer das naechste `poll`.
    /// `upsert_edit` selbst beantworten (Standard an) oder blockieren.
    pub fn set_auto_edit_answer(&self, on: bool) {
        self.lock().auto_edit_answer = on;
    }

    /// Selbst-Antworten als Writer-Fehler (`Error` + `EditFailed`).
    pub fn set_fail_edits(&self, on: bool) {
        self.lock().fail_edits = on;
    }

    /// Alle `sidecar_written` als (Bild, Revision).
    pub fn written_revisions(&self) -> Vec<(ImageId, i64)> {
        self.lock()
            .written_versions
            .iter()
            .map(|(id, v)| (*id, v.revision))
            .collect()
    }

    /// Alle `sidecar_written` als (Bild, Version mit `edit_hash`).
    pub fn written_versions(&self) -> Vec<(ImageId, EditVersion)> {
        self.lock().written_versions.clone()
    }

    /// Writer beendet: Preset- und Batch-Auftraege liefern `false` (N7
    /// Task 13, Abschluss-Review Nachlauf app-data 6).
    pub fn set_writer_gone(&self, on: bool) {
        self.lock().writer_gone = on;
    }

    /// Revision der Zeile von `id` (0 = keine Zeile), gegen die
    /// `upsert_edit` prueft.
    pub fn set_revision(&self, id: ImageId, revision: i64) {
        let mut g = self.lock();
        let e = g.edits.entry(id).or_insert((None, 0));
        e.1 = revision;
    }

    /// Gefuehrte Revision von `id` (0 = keine Zeile).
    pub fn revision(&self, id: ImageId) -> i64 {
        self.lock().edits.get(&id).map_or(0, |e| e.1)
    }

    /// Nach selbst beantwortetem `EditStored` `ImagesChanged` einreihen wie
    /// der echte Writer.
    pub fn set_echo_images_changed(&self, on: bool) {
        self.lock().echo_images_changed = on;
    }

    /// `load_edit` selbst mit dem gefuehrten Stand beantworten.
    pub fn set_auto_load_answer(&self, on: bool) {
        self.lock().auto_load_answer = on;
    }

    /// Zahl der `target_on_card`-Aufrufe.
    pub fn target_on_card_calls(&self) -> usize {
        self.lock().target_on_card_calls
    }

    /// Alle `create_preset` als (Name, Body) (N7 Task 12).
    pub fn created_presets(&self) -> Vec<(String, PresetBody)> {
        self.lock().created_presets.clone()
    }

    /// Alle `add_marketplace_preset`-Auftraege (N9).
    pub fn marketplace_added(&self) -> Vec<MarketplacePreset> {
        self.lock().marketplace_added.clone()
    }

    /// Alle `replace_preset_body` als (Preset, Body) (N7 Task 12).
    pub fn replaced_presets(&self) -> Vec<(PresetId, PresetBody)> {
        self.lock().replaced_presets.clone()
    }

    /// Alle `upsert_edit`.
    pub fn upserted(&self) -> Vec<Upserted> {
        self.lock().upserted.clone()
    }

    /// Ereignis fuer das naechste `poll`; `Edit`, `EditStored` und
    /// `EditConflict` setzen die gefuehrte Revision des Bildes.
    pub fn push(&self, e: CatalogEvent) {
        let mut g = self.lock();
        match &e {
            CatalogEvent::Edit {
                id,
                state,
                revision,
                ..
            } => {
                g.edits.insert(*id, (state.as_deref().cloned(), *revision));
            }
            CatalogEvent::EditStored { id, revision, .. } => {
                g.edits.entry(*id).or_insert((None, 0)).1 = *revision;
            }
            CatalogEvent::EditConflict {
                id,
                current_revision,
                ..
            } => {
                g.edits.entry(*id).or_insert((None, 0)).1 = *current_revision;
            }
            _ => {}
        }
        g.events.push_back(e);
    }

    pub fn calls(&self) -> Vec<Call> {
        self.lock().calls.clone()
    }

    /// Zahl der schreibenden Aufrufe.
    pub fn writes(&self) -> usize {
        self.lock().calls.iter().filter(|c| c.is_write()).count()
    }

    pub fn count(&self, f: impl Fn(&Call) -> bool) -> usize {
        self.lock().calls.iter().filter(|c| f(c)).count()
    }

    pub fn clear_calls(&self) {
        self.lock().calls.clear();
    }

    /// N6 Task 20: alle `store_thumb`-Aufrufe samt Vorschaubild.
    pub fn stored_thumbs(&self) -> Vec<(ImageId, RenderedThumb)> {
        self.lock().stored.clone()
    }

    /// Als Port fuer `AppDeps::catalog`.
    pub fn port(&self) -> Box<dyn CatalogPort> {
        Box::new(self.clone())
    }

    /// Zuletzt vergebene Job-Kennung.
    pub fn last_job(&self) -> JobId {
        JobId(self.lock().next_job - 1)
    }

    fn job(&self) -> JobId {
        let mut i = self.lock();
        let j = JobId(i.next_job);
        i.next_job += 1;
        j
    }
}

impl CatalogPort for FakeCatalog {
    fn load_edit(&self, id: ImageId, req: u64) {
        self.rec(Call::LoadEdit(id, req));
        let mut g = self.lock();
        if g.auto_load_answer {
            let (state, revision) = g.edits.get(&id).cloned().unwrap_or((None, 0));
            g.events.push_back(CatalogEvent::Edit {
                req,
                id,
                state: state.map(Box::new),
                revision,
                sidecar: None,
            });
        }
    }
    fn read_edit(&self, id: ImageId, req: u64) {
        self.rec(Call::ReadEdit(id, req));
    }
    fn restore_backup(&self, backup: PathBuf) {
        self.rec(Call::RestoreBackup(backup));
    }
    fn recreate(&self) {
        self.rec(Call::Recreate);
    }
    fn query(&self, q: LibraryQuery, generation: u64) {
        self.rec(Call::Query(q, generation));
    }
    fn fetch_rows(&self, ids: Vec<ImageId>, generation: u64) {
        self.rec(Call::FetchRows(ids, generation));
    }
    fn set_meta(&self, ids: Vec<ImageId>, patch: ImageMetaPatch, req: u64) {
        self.rec(Call::SetMeta(ids, patch, req));
    }
    fn sharpness_candidates(&self, ids: Vec<ImageId>, req: u64) {
        self.rec(Call::SharpnessCandidates {
            ids: ids.clone(),
            req,
        });
        let answer = self.lock().sharp_answer.clone();
        if let Some(f) = answer {
            let items = f(&ids);
            let valid = ids.len().saturating_sub(items.len());
            self.push(CatalogEvent::SharpnessCandidates { req, items, valid });
        }
    }
    fn set_sharpness(&self, id: ImageId, rec: SharpnessRecord) {
        self.rec(Call::SetSharpness { id, rec });
    }
    fn upsert_edit(
        &self,
        id: ImageId,
        state: &ImageEditState,
        at_ms: i64,
        expected_revision: Option<i64>,
        req: u64,
    ) {
        self.rec(Call::UpsertEdit(id, expected_revision, req));
        let mut g = self.lock();
        g.upserted.push(Upserted {
            id,
            expected: expected_revision,
            state: state.clone(),
            at_ms,
        });
        if g.auto_edit_answer && g.fail_edits {
            g.events
                .push_back(CatalogEvent::Error("Katalog belegt".into()));
            g.events.push_back(CatalogEvent::EditFailed {
                req,
                id,
                msg: "Katalog belegt".into(),
            });
        } else if g.auto_edit_answer {
            // Wie `edits::upsert`: nur bei passender Revision (`None` = es
            // gibt noch keine Zeile), sonst `EditConflict` und nichts
            // geschrieben.
            let current = g.edits.get(&id).map_or(0, |e| e.1);
            if expected_revision.unwrap_or(0) != current {
                g.events.push_back(CatalogEvent::EditConflict {
                    req,
                    id,
                    current_revision: current,
                });
                return;
            }
            let revision = current + 1;
            g.edits.insert(id, (Some(state.clone()), revision));
            g.events.push_back(CatalogEvent::EditStored {
                req,
                id,
                revision,
                edit_hash: lumen_catalog::edit_hash::edit_hash(state),
            });
            if g.echo_images_changed {
                g.events.push_back(CatalogEvent::ImagesChanged(vec![id]));
            }
        }
    }
    fn list_presets(&self, req: u64) {
        self.rec(Call::ListPresets(req));
    }
    fn create_preset(
        &self,
        name: String,
        body: PresetBody,
        origin: PresetOrigin,
        req: u64,
    ) -> bool {
        self.lock().created_presets.push((name.clone(), body));
        self.rec(Call::CreatePreset(name, origin, req));
        !self.lock().writer_gone
    }
    fn replace_preset_body(&self, id: PresetId, body: PresetBody, req: u64) -> bool {
        self.lock().replaced_presets.push((id, body));
        self.rec(Call::ReplacePresetBody(id, req));
        !self.lock().writer_gone
    }
    fn delete_preset(&self, id: PresetId, req: u64) -> bool {
        self.rec(Call::DeletePreset(id, req));
        !self.lock().writer_gone
    }
    fn add_marketplace_preset(&self, dl: MarketplacePreset, req: u64) -> bool {
        let remote_id = dl.remote_id.clone();
        self.lock().marketplace_added.push(dl);
        self.rec(Call::AddMarketplacePreset(remote_id, req));
        !self.lock().writer_gone
    }
    fn set_preset_remote(&self, id: PresetId, remote: Option<OwnRemote>, req: u64) -> bool {
        self.rec(Call::SetPresetRemote(id, remote, req));
        !self.lock().writer_gone
    }
    fn remove_images(&self, ids: Vec<ImageId>, req: u64) {
        self.rec(Call::RemoveImages(ids, req));
    }
    fn dismiss_card(&self, card: CardId) {
        self.rec(Call::DismissCard(card));
    }
    fn import_folder(&self, root: PathBuf) -> JobId {
        self.rec(Call::ImportFolder(root));
        self.job()
    }
    fn rescan_folder(&self, id: FolderId) -> JobId {
        self.rec(Call::RescanFolder(id));
        self.job()
    }
    fn remove_folder(&self, id: FolderId, req: u64) {
        self.rec(Call::RemoveFolder(id, req));
    }
    fn prioritize(&self, visible: Vec<ImageId>) {
        self.rec(Call::Prioritize(visible));
    }
    fn set_cpu(&self, budget: CpuBudget) {
        self.rec(Call::SetCpu(budget));
    }
    fn cancel(&self, job: JobId) {
        self.rec(Call::Cancel(job));
    }
    fn take_fingerprint(&self, id: ImageId, _size: u64, _mtime_ns: i64, _sha: [u8; 32]) {
        self.rec(Call::TakeFingerprint(id));
    }
    fn own_writes(&self) -> Arc<OwnWrites> {
        Arc::clone(&self.lock().own)
    }
    fn reconcile(&self, reason: ReconcileReason) {
        self.rec(Call::Reconcile(reason));
    }
    fn sidecar_written(
        &self,
        id: ImageId,
        version: EditVersion,
        _sig: DiskState,
        _saved_at: String,
    ) {
        self.lock().written_versions.push((id, version));
        self.rec(Call::SidecarWritten(id));
    }
    fn sidecar_delete_done(&self, id: ImageId, _sha256: [u8; 32]) {
        self.rec(Call::SidecarDeleteDone(id));
    }
    fn apply_batch(&self, ids: Vec<ImageId>, preset: PresetId, groups: GroupSet, req: u64) -> bool {
        self.rec(Call::ApplyBatch(ids, preset, groups, req));
        !self.lock().writer_gone
    }
    fn batch_undo_status(&self, req: u64) -> bool {
        self.rec(Call::BatchUndoStatus(req));
        !self.lock().writer_gone
    }
    fn undo_batch(&self, req: u64) -> bool {
        self.rec(Call::UndoBatch(req));
        !self.lock().writer_gone
    }
    fn sidecar_failed(&self, id: ImageId) {
        self.rec(Call::SidecarFailed(id));
    }
    fn store_thumb(&self, id: ImageId, t: RenderedThumb) {
        self.lock().stored.push((id, t));
        self.rec(Call::StoreThumb(id));
    }
    fn want_1600(&self, id: ImageId) {
        self.rec(Call::Want1600(id));
    }
    fn rebuild_thumbs(&self, scope: ThumbScope) -> JobId {
        self.rec(Call::RebuildThumbs(scope));
        self.job()
    }
    fn evict_1600(&self, max_bytes: u64) {
        self.rec(Call::Evict1600(max_bytes));
    }
    fn thumbs_path(&self) -> PathBuf {
        self.lock().thumbs_path.clone()
    }
    fn card_scan(&self, card: CardId, target_root: PathBuf) -> JobId {
        self.rec(Call::CardScan(card, target_root));
        self.job()
    }
    fn card_import(&self, plan: CardImportPlan) -> JobId {
        self.rec(Call::CardImport(plan));
        self.job()
    }
    fn free_space(&self, path: PathBuf, req: u64) {
        self.rec(Call::FreeSpace(path, req));
    }
    fn set_photo_root(&self, root: PathBuf, req: u64) {
        self.rec(Call::SetPhotoRoot(root, req));
    }
    fn target_on_card(&self, path: &std::path::Path) -> bool {
        let mut g = self.lock();
        g.target_on_card_calls += 1;
        g.card_targets.iter().any(|k| path.starts_with(k))
    }
    fn card_guard_roots(&self) -> Vec<PathBuf> {
        self.lock().card_targets.clone()
    }
    fn set_xmp_write(&self, on: bool) {
        self.rec(Call::SetXmpWrite(on));
    }
    fn set_xmp_label_lang(&self, lang: LabelLang) {
        self.rec(Call::SetXmpLabelLang(lang));
    }
    fn poll(&self) -> Vec<CatalogEvent> {
        self.lock().events.drain(..).collect()
    }
}

/// `CatalogOpener` fuer die kittests (N11): jedes `open` liefert eine Kopie
/// desselben `FakeCatalog` und zeichnet `(data_dir, mode)` auf.
#[derive(Clone)]
pub struct FakeCatalogOpener {
    fake: FakeCatalog,
    calls: Arc<Mutex<Vec<(PathBuf, OpenMode)>>>,
}

impl FakeCatalogOpener {
    pub fn new(fake: FakeCatalog) -> Self {
        Self {
            fake,
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Bisherige Aufrufe: (Datenordner, Modus).
    pub fn calls(&self) -> Vec<(PathBuf, OpenMode)> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Als `AppDeps::catalog_opener`.
    pub fn boxed(&self) -> Box<dyn CatalogOpener> {
        Box::new(self.clone())
    }
}

impl CatalogOpener for FakeCatalogOpener {
    fn open(&self, roots: &StorageRoots, mode: OpenMode) -> Box<dyn CatalogPort> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((roots.data_dir.clone(), mode));
        self.fake.port()
    }
}
