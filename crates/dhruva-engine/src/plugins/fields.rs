// SPDX-License-Identifier: GPL-3.0-or-later

//! The field store (spec §9.3, G15): gridded data that plugins publish, such
//! as wind and waves, and that the engine draws, samples and hands to other
//! plugins.
//!
//! Every field lives in a file of the spill folder (`<data_dir>/field-cache/`,
//! emptied when the engine starts: a field is not kept across restarts).
//! A field that is read often is also kept in memory, within the RAM budget.
//! A field is written to its file part by part as it arrives, so a field of
//! 16 MB is never held whole while it is received.
//!
//! **Budget** (G15): 256 MiB on disk and 64 MiB in memory on Linux, 128 and
//! 32 MiB on Android; one plugin gets at most half of each. When a new field
//! does not fit, the datasets used least recently go first (a dataset is the
//! fields of one run). A dataset that is shown, see [`FieldStore::set_pinned`],
//! is never evicted. The owner and the readers of an evicted field are
//! queued a [`FieldNotice`].
//!
//! **Threads.** The store's lock is held for bookkeeping only. Disk and
//! sampling work runs on the plugin worker threads and never under the
//! engine's `core` lock, and nothing here is on an alarm path.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use dhruva_plugin_protocol::{
    Bbox, FieldHead, FieldInfo, FieldLevel, FieldMeta, FieldPart, FieldQuantity, Grid, GridHead,
    GridPart, GridSet, HostError, MAX_FIELD_PART_BYTES, MAX_FIELD_POINTS, MAX_FIELD_STEPS,
    MAX_FIELDS_PER_PLUGIN, MAX_LISTED_FIELDS, MAX_SAMPLE_FIELDS, MAX_SAMPLE_POINTS,
    MAX_SHOWN_FIELDS, check_bbox, check_field_head, check_field_point, floats_to_le, le_to_floats,
};

use super::field_render::{FieldLook, looks_of};
use super::lock;

/// A field's id, made by the engine.
pub type FieldId = String;

/// Notices kept for the supervisor; the oldest go first.
const MAX_NOTICES: usize = 1024;
/// Upload numbers the store makes for its own callers start here (a host
/// counts up from 0).
const INTERNAL_UPLOAD_BASE: u32 = 0x8000_0000;

/// The most the field store holds (G15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub disk_bytes: u64,
    pub ram_bytes: u64,
}

impl Budget {
    /// 256 MiB on disk and 64 MiB in memory; on Android half of both.
    pub const fn platform() -> Budget {
        #[cfg(target_os = "android")]
        {
            Budget {
                disk_bytes: 128 << 20,
                ram_bytes: 32 << 20,
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            Budget {
                disk_bytes: 256 << 20,
                ram_bytes: 64 << 20,
            }
        }
    }

    /// What one plugin may hold on disk: half.
    pub fn plugin_disk_bytes(&self) -> u64 {
        self.disk_bytes / 2
    }

    /// What one plugin may keep in memory: half.
    pub fn plugin_ram_bytes(&self) -> u64 {
        self.ram_bytes / 2
    }
}

/// Why a field was announced to its owner and readers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldNoticeKind {
    /// Dropped to make room for other data. The owner and the readers are
    /// told (`field-dropped`).
    Evicted,
    /// The owner removed it, or the owner went away. The readers are told
    /// (`field-dropped`); the owner did it.
    Removed,
    /// The owner replaced its data (the id stays). The readers are told
    /// (`field-replaced`).
    Replaced,
}

/// Something that happened to a field that its owner or a reader should be
/// told (the `fields-changed` event kind): the supervisor takes these and
/// delivers them through `time-guest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldNotice {
    /// The plugin to tell.
    pub plugin: String,
    pub field_id: FieldId,
    pub publisher: String,
    pub dataset: String,
    pub kind: FieldNoticeKind,
}

/// What `values_at` gives for one field.
#[derive(Debug, Clone, PartialEq)]
pub struct PointValue {
    pub field_id: FieldId,
    pub publisher: String,
    pub dataset: String,
    pub quantity: FieldQuantity,
    pub level: FieldLevel,
    pub source: String,
    pub run_time_ms: i64,
    /// One value, or two (u, v) for a vector quantity.
    pub values: Vec<f32>,
}

// ---------------------------------------------------------------- the data

/// The file a field lives in. Removed when the last holder lets go, so a
/// reader that still has it keeps working after a `replace` or an eviction.
struct Spill {
    path: PathBuf,
    file: File,
    /// Reads from the file so far (for tests: a read is a system call).
    reads: AtomicU64,
}

impl Drop for Spill {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What a reader holds of one field: it stays valid whatever the store does.
#[derive(Clone)]
struct Snap {
    id: FieldId,
    publisher: String,
    meta: FieldMeta,
    area: Bbox,
    columns: usize,
    rows: usize,
    generation: u64,
    spill: Arc<Spill>,
    ram: Option<Arc<Vec<f32>>>,
}

impl Snap {
    fn comps(&self) -> usize {
        self.meta.quantity.components()
    }

    fn plane(&self) -> usize {
        self.columns * self.rows
    }

    fn total_values(&self) -> usize {
        self.plane() * self.comps() * self.meta.valid_times_ms.len()
    }

    /// `out.len()` values from `start` (a value index in the stream).
    fn read(&self, start: usize, out: &mut [f32]) -> std::io::Result<()> {
        if let Some(ram) = &self.ram {
            out.copy_from_slice(&ram[start..start + out.len()]);
            return Ok(());
        }
        let mut bytes = vec![0u8; out.len() * 4];
        self.spill.reads.fetch_add(1, Ordering::Relaxed);
        self.spill
            .file
            .read_exact_at(&mut bytes, start as u64 * 4)?;
        for (o, c) in out.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *o = f32::from_le_bytes(*c);
        }
        Ok(())
    }

    fn one(&self, at: usize, failed: &mut bool) -> f32 {
        let mut v = [0.0f32];
        if self.read(at, &mut v).is_err() {
            *failed = true;
            return f32::NAN;
        }
        v[0]
    }
}

struct Field {
    id: FieldId,
    publisher: String,
    meta: FieldMeta,
    area: Bbox,
    columns: u32,
    rows: u32,
    generation: u64,
    bytes: u64,
    spill: Arc<Spill>,
    ram: Option<Arc<Vec<f32>>>,
    /// Plugins other than the publisher that read it.
    readers: BTreeSet<String>,
    last_used: u64,
    /// Being read into memory now, for this generation: its bytes are
    /// counted against the RAM budget from before the read, so two readers
    /// never both make room and keep a copy each.
    warming: Option<u64>,
    /// A read of its file failed: the field layers show an older run of
    /// the same thing instead, if there is one. The field stays until the
    /// store's own room rules drop it, or a replace brings new data.
    unreadable: bool,
}

impl Field {
    fn snap(&self) -> Snap {
        Snap {
            id: self.id.clone(),
            publisher: self.publisher.clone(),
            meta: self.meta.clone(),
            area: self.area,
            columns: self.columns as usize,
            rows: self.rows as usize,
            generation: self.generation,
            spill: self.spill.clone(),
            ram: self.ram.clone(),
        }
    }

    fn info(&self, shown: bool) -> FieldInfo {
        FieldInfo {
            shown,
            id: self.id.clone(),
            publisher: self.publisher.clone(),
            meta: self.meta.clone(),
            area: self.area,
            columns: self.columns,
            rows: self.rows,
        }
    }

    fn ram_bytes(&self) -> u64 {
        if self.ram.is_some() || self.warming.is_some() {
            self.bytes
        } else {
            0
        }
    }
}

/// A file being received.
struct UploadFile {
    path: PathBuf,
    file: File,
    done: bool,
}

impl Drop for UploadFile {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct Upload {
    head: FieldHead,
    /// Bytes the whole field will have; counted against the budget from the
    /// first part.
    expected: u64,
    written: u64,
    next_seq: u32,
    file: Arc<Mutex<UploadFile>>,
}

#[derive(Default)]
struct Inner {
    fields: BTreeMap<u64, Field>,
    by_id: HashMap<FieldId, u64>,
    uploads: HashMap<(String, u32), Upload>,
    pinned: BTreeSet<(String, String)>,
    /// What each plugin asked to have drawn (`fields.show`), by plugin.
    shown: BTreeMap<String, Vec<(FieldId, FieldLook)>>,
    /// The plugins the person switched off.
    hidden: BTreeSet<String>,
    /// The panels whose last tree said that the plugin's drawing goes with
    /// its panel (hint `on-chart` = `while-open`), by plugin. A plugin in
    /// here is drawn while its panel is open, whatever `hidden` says.
    with_panel: BTreeMap<String, BTreeSet<String>>,
    /// The panels whose last tree said that only their plugin's fields are
    /// drawn while it is open (hint `fields` = `mine`), by plugin.
    mine_panels: BTreeMap<String, BTreeSet<String>>,
    /// The plugin whose panel the person has open.
    open_panel: Option<String>,
    /// The ticket of the list that is in force.
    pin_ticket: u64,
    notices: VecDeque<FieldNotice>,
    /// The plugins that changed the list of fields since `take_changes`.
    changed_by: BTreeSet<String>,
    /// The chart buttons that are kept back changed since
    /// `take_buttons_changed`.
    buttons_changed: bool,
    next_id: u64,
    next_file: u64,
    tick: u64,
    generation: u64,
}

impl Inner {
    /// Whether what `plugin` draws is on the chart: the one rule for its
    /// layers, fields, places and chart buttons.
    fn draws(&self, plugin: &str) -> bool {
        if self.with_panel.contains_key(plugin) {
            self.open_panel.as_deref() == Some(plugin)
        } else {
            !self.hidden.contains(plugin)
        }
    }

    /// Make a change that may put `plugins` on the chart or take them off
    /// it. Gives back those for which it did.
    fn redraw<'a>(
        &mut self,
        plugins: impl IntoIterator<Item = &'a str>,
        change: impl FnOnce(&mut Inner),
    ) -> Vec<String> {
        let before: BTreeMap<&str, bool> =
            plugins.into_iter().map(|p| (p, self.draws(p))).collect();
        self.watched(change);
        let changed: Vec<String> = before
            .into_iter()
            .filter(|(p, was)| self.draws(p) != *was)
            .map(|(p, _)| p.to_string())
            .collect();
        self.changed_by.extend(changed.iter().cloned());
        changed
    }

    /// The plugin that is alone on the chart: its panel is open, and said
    /// `fields` = `mine`.
    fn alone(&self) -> Option<&str> {
        self.open_panel
            .as_deref()
            .filter(|p| self.mine_panels.contains_key(*p))
    }

    /// The plugins whose chart buttons of a level under warning are kept
    /// back: while one is alone, every other that shows fields.
    fn kept_back(&self) -> BTreeSet<String> {
        let Some(alone) = self.alone() else {
            return BTreeSet::new();
        };
        self.shown.keys().filter(|p| *p != alone).cloned().collect()
    }

    /// Make a change, and note what it does to the chart besides the
    /// plugins that come or go as a whole.
    fn watched(&mut self, change: impl FnOnce(&mut Inner)) {
        let alone = self.alone().map(str::to_string);
        let fields = self.on_chart_by();
        let kept_back = self.kept_back();
        change(self);
        if self.kept_back() != kept_back {
            self.buttons_changed = true;
        }
        let now = self.alone().map(str::to_string);
        if now != alone && self.on_chart_by() != fields {
            self.changed_by.extend(alone.into_iter().chain(now));
        }
    }

    /// Every field on the chart, by whom it is shown, and how.
    fn on_chart_by(&self) -> Vec<(u64, String, FieldLook)> {
        self.fields
            .iter()
            .filter_map(|(k, f)| {
                let (by, look) = self.look_of(f)?;
                Some((*k, by.to_string(), look))
            })
            .collect()
    }

    /// On the chart now.
    fn drawn(&self, f: &Field) -> bool {
        self.look_of(f).is_some()
    }

    /// The plugin that has the field on the chart, and with what look. While
    /// one is alone only its list counts; else the publisher's own first,
    /// then another's, by id.
    fn look_of<'a>(&'a self, f: &Field) -> Option<(&'a str, FieldLook)> {
        let of = |plugin: &str| {
            let (plugin, list) = self.shown.get_key_value(plugin)?;
            if !self.draws(plugin) {
                return None;
            }
            let (_, look) = list.iter().find(|(id, _)| *id == f.id)?;
            Some((plugin.as_str(), *look))
        };
        match self.alone() {
            Some(alone) => of(alone),
            None => of(&f.publisher).or_else(|| self.shown.keys().find_map(|p| of(p))),
        }
    }

    /// The datasets the room rules never drop: those pinned, and those with
    /// a field a plugin asked to have drawn (also while it is switched off).
    fn kept(&self) -> BTreeSet<(String, String)> {
        let mut kept = self.pinned.clone();
        kept.extend(
            self.shown
                .values()
                .flatten()
                .filter_map(|(id, _)| self.find(id))
                .map(|f| (f.publisher.clone(), f.meta.dataset.clone())),
        );
        kept
    }

    fn touch_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    fn plugin_bytes(&self, plugin: &str) -> u64 {
        let fields: u64 = self
            .fields
            .values()
            .filter(|f| f.publisher == plugin)
            .map(|f| f.bytes)
            .sum();
        let pending: u64 = self
            .uploads
            .iter()
            .filter(|((p, _), _)| p == plugin)
            .map(|(_, u)| u.expected)
            .sum();
        fields + pending
    }

    fn disk_used(&self) -> u64 {
        self.fields.values().map(|f| f.bytes).sum::<u64>()
            + self.uploads.values().map(|u| u.expected).sum::<u64>()
    }

    fn ram_used(&self) -> u64 {
        self.fields.values().map(Field::ram_bytes).sum()
    }

    fn plugin_ram(&self, plugin: &str) -> u64 {
        self.fields
            .values()
            .filter(|f| f.publisher == plugin)
            .map(Field::ram_bytes)
            .sum()
    }

    fn find(&self, id: &str) -> Option<&Field> {
        self.by_id.get(id).and_then(|k| self.fields.get(k))
    }

    fn same_identity(&self, plugin: &str, m: &FieldMeta) -> Option<&Field> {
        self.fields
            .values()
            .find(|f| f.publisher == plugin && f.meta.same_identity(m))
    }

    fn drop_field(&mut self, key: u64) -> Option<Field> {
        let f = self.fields.remove(&key)?;
        self.by_id.remove(&f.id);
        Some(f)
    }

    fn drop_upload(&mut self, key: &(String, u32)) {
        self.uploads.remove(key);
    }

    fn push_notice(&mut self, n: FieldNotice) {
        if self.notices.len() >= MAX_NOTICES {
            self.notices.pop_front();
        }
        self.notices.push_back(n);
    }

    /// The dataset used least recently that may go: not shown, not one of
    /// `keep`, and (when `only` is given) one of that plugin's.
    fn lru_dataset(
        &self,
        only: Option<&str>,
        keep: &[(String, String)],
    ) -> Option<(String, String)> {
        let kept = self.kept();
        let mut best: Option<((String, String), u64)> = None;
        for f in self.fields.values() {
            if only.is_some_and(|p| p != f.publisher) {
                continue;
            }
            let key = (f.publisher.clone(), f.meta.dataset.clone());
            if kept.contains(&key) || keep.contains(&key) {
                continue;
            }
            // A dataset is as recently used as its freshest field.
            let freshest = self
                .fields
                .values()
                .filter(|g| g.publisher == key.0 && g.meta.dataset == key.1)
                .map(|g| g.last_used)
                .max()
                .unwrap_or(f.last_used);
            if best.as_ref().is_none_or(|(_, t)| freshest < *t) {
                best = Some((key, freshest));
            }
        }
        best.map(|(k, _)| k)
    }

    /// Drop a field and queue the notices its kind calls for.
    fn drop_told(&mut self, key: u64, kind: FieldNoticeKind) {
        let Some(f) = self.drop_field(key) else {
            return;
        };
        let mut tell: BTreeSet<String> = f.readers.clone();
        if kind == FieldNoticeKind::Evicted {
            tell.insert(f.publisher.clone());
        }
        for plugin in tell {
            self.push_notice(FieldNotice {
                plugin,
                field_id: f.id.clone(),
                publisher: f.publisher.clone(),
                dataset: f.meta.dataset.clone(),
                kind,
            });
        }
    }

    /// `by` needs the room.
    fn evict_dataset(&mut self, publisher: &str, dataset: &str, by: &str) {
        self.changed_by.insert(by.to_string());
        let keys: Vec<u64> = self
            .fields
            .iter()
            .filter(|(_, f)| f.publisher == publisher && f.meta.dataset == dataset)
            .map(|(k, _)| *k)
            .collect();
        for k in keys {
            self.drop_told(k, FieldNoticeKind::Evicted);
        }
    }
}

// ---------------------------------------------------------------- the store

/// One field on the chart: whose, what, where and from when to when.
pub(crate) struct Coverage {
    /// The plugin that shows it, which need not be the one that published.
    pub shown_by: String,
    pub quantity: FieldQuantity,
    pub area: Bbox,
    pub first_ms: i64,
    pub last_ms: i64,
}

impl Coverage {
    pub(crate) fn has_data(&self, at_ms: i64) -> bool {
        (self.first_ms..=self.last_ms).contains(&at_ms)
    }
}

/// The engine's field store. Shared by every plugin and by the engine's own
/// drawing and value-at-a-point reads.
pub struct FieldStore {
    dir: PathBuf,
    /// False when the spill folder could not be made: nothing is stored.
    usable: bool,
    budget: Budget,
    inner: Mutex<Inner>,
    internal_upload: AtomicU64,
    /// Tickets given out for views of the shown set.
    pin_seq: AtomicU64,
}

fn host_io(e: &std::io::Error) -> HostError {
    if e.raw_os_error() == Some(libc::ENOSPC) || e.raw_os_error() == Some(libc::EDQUOT) {
        HostError::NoRoom
    } else {
        HostError::Failed("the field could not be written".into())
    }
}

fn invalid(t: &str) -> HostError {
    HostError::InvalidInput(t.into())
}

impl FieldStore {
    /// The store, with its spill folder emptied (a link in its place is
    /// removed, not followed). If the folder cannot be made the store is
    /// there but refuses everything with `Unavailable`.
    pub fn new(dir: PathBuf, budget: Budget) -> FieldStore {
        let usable = match reset_dir(&dir) {
            Ok(()) => true,
            Err(e) => {
                eprintln!(
                    "dhruva: the field store is off: cannot use {}: {e}",
                    dir.display()
                );
                false
            }
        };
        FieldStore {
            dir,
            usable,
            budget,
            inner: Mutex::new(Inner::default()),
            internal_upload: AtomicU64::new(0),
            pin_seq: AtomicU64::new(0),
        }
    }

    pub fn budget(&self) -> Budget {
        self.budget
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn need_usable(&self) -> Result<(), HostError> {
        if self.usable {
            Ok(())
        } else {
            Err(HostError::Unavailable("the field store is off".into()))
        }
    }

    // -------------------------------------------------------- shown set

    /// The datasets that are kept safe now, as (publisher, dataset): they
    /// are never evicted. For a layer that is on, that is the run its row
    /// names; a run of another area may be drawn without being here. The engine sets this (empty until a field is drawn).
    pub fn set_pinned(&self, datasets: Vec<(String, String)>) {
        let ticket = self.pin_ticket();
        self.set_pinned_ticket(ticket, datasets);
    }

    /// A number for a view of the shown datasets that is about to be taken.
    /// Take it *before* working the list out.
    pub fn pin_ticket(&self) -> u64 {
        self.pin_seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// [`set_pinned`](Self::set_pinned) for a list worked out after
    /// `ticket` was taken. A list with an older ticket than the one that is
    /// in force is dropped: two publishes at once may finish in either
    /// order, and the one that looked later knows more.
    pub fn set_pinned_ticket(&self, ticket: u64, datasets: Vec<(String, String)>) {
        let mut g = lock(&self.inner);
        if ticket >= g.pin_ticket {
            g.pin_ticket = ticket;
            g.pinned = datasets.into_iter().collect();
        }
    }

    /// The plugins that published, replaced or removed a field, or made
    /// room for one, since the last call.
    pub fn take_changes(&self) -> BTreeSet<String> {
        std::mem::take(&mut lock(&self.inner).changed_by)
    }

    /// Whether the chart buttons that are kept back changed since the last
    /// call.
    pub fn take_buttons_changed(&self) -> bool {
        std::mem::take(&mut lock(&self.inner).buttons_changed)
    }

    /// Take what is waiting to be told to plugins (oldest first).
    pub fn take_notices(&self) -> Vec<FieldNotice> {
        lock(&self.inner).notices.drain(..).collect()
    }

    // -------------------------------------------------------- numbers (tests, status)

    pub fn disk_used(&self) -> u64 {
        lock(&self.inner).disk_used()
    }

    pub fn ram_used(&self) -> u64 {
        lock(&self.inner).ram_used()
    }

    /// The valid times of every field in the store together: sorted, each
    /// once. (The time bar's steps from fields; the shown datasets narrow
    /// them in task B3.)
    pub fn valid_times_ms(&self) -> Vec<i64> {
        let g = lock(&self.inner);
        let mut all: Vec<i64> = g
            .fields
            .values()
            .flat_map(|f| f.meta.valid_times_ms.iter().copied())
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Notices are waiting to be taken.
    pub fn has_notices(&self) -> bool {
        let g = lock(&self.inner);
        !g.notices.is_empty() || !g.changed_by.is_empty() || g.buttons_changed
    }

    pub fn field_count(&self) -> usize {
        lock(&self.inner).fields.len()
    }

    /// Uploads begun and not finished.
    pub fn pending_uploads(&self) -> usize {
        lock(&self.inner).uploads.len()
    }

    /// Bytes counted for one plugin (its fields and what it is sending).
    pub fn plugin_bytes(&self, plugin: &str) -> u64 {
        lock(&self.inner).plugin_bytes(plugin)
    }

    // -------------------------------------------------------- publish

    /// Store a new field made of `grids` (one for each valid time) and give
    /// back its id.
    pub fn publish(
        &self,
        plugin: &str,
        meta: FieldMeta,
        grids: Vec<Grid>,
    ) -> Result<FieldId, HostError> {
        self.put(plugin, None, meta, grids)
    }

    /// Replace the data of a field of `plugin`; the id stays.
    pub fn replace(
        &self,
        plugin: &str,
        id: &str,
        meta: FieldMeta,
        grids: Vec<Grid>,
    ) -> Result<(), HostError> {
        self.put(plugin, Some(id.to_string()), meta, grids)
            .map(|_| ())
    }

    fn put(
        &self,
        plugin: &str,
        replaces: Option<String>,
        meta: FieldMeta,
        grids: Vec<Grid>,
    ) -> Result<FieldId, HostError> {
        let head = head_of(replaces, meta, &grids)?;
        let upload = INTERNAL_UPLOAD_BASE
            + (self.internal_upload.fetch_add(1, Ordering::Relaxed) % 0x4000_0000) as u32;
        let mut stream: Vec<u8> = Vec::new();
        for g in &grids {
            stream.extend_from_slice(&floats_to_le(&g.values));
        }
        drop(grids);
        let mut chunks = stream.chunks(MAX_FIELD_PART_BYTES).peekable();
        let mut parts = 0u32;
        if chunks.peek().is_none() {
            self.upload_part(
                plugin,
                FieldPart {
                    upload,
                    seq: 0,
                    head: Some(head),
                    values_le: Vec::new(),
                },
            )?;
            parts = 1;
        } else {
            let mut head = Some(head);
            for (seq, c) in chunks.enumerate() {
                let r = self.upload_part(
                    plugin,
                    FieldPart {
                        upload,
                        seq: seq as u32,
                        head: head.take(),
                        values_le: c.to_vec(),
                    },
                );
                if let Err(e) = r {
                    self.abort_upload(plugin, upload);
                    return Err(e);
                }
                parts += 1;
            }
        }
        self.upload_commit(plugin, upload, parts)
    }

    /// One part of a field being received. Part 0 carries the head, checks
    /// every rule, makes room and opens the spill file; a half-sent upload
    /// of the same number is dropped.
    pub fn upload_part(&self, plugin: &str, part: FieldPart) -> Result<(), HostError> {
        self.need_usable()?;
        let key = (plugin.to_string(), part.upload);
        if part.values_le.len() > MAX_FIELD_PART_BYTES || !part.values_le.len().is_multiple_of(4) {
            return Err(invalid("a field part is not a whole number of values"));
        }
        if part.seq == 0 {
            return self.begin_upload(plugin, part, key);
        }
        if part.head.is_some() {
            return Err(invalid("only the first part has a head"));
        }
        // Later parts: find the upload, write, count.
        let (file, expected, written) = {
            let g = lock(&self.inner);
            let u = g
                .uploads
                .get(&key)
                .ok_or_else(|| invalid("no field is being sent"))?;
            if part.seq != u.next_seq {
                drop(g);
                self.abort_upload(plugin, part.upload);
                return Err(invalid("field parts out of order"));
            }
            (u.file.clone(), u.expected, u.written)
        };
        let n = part.values_le.len() as u64;
        if written + n > expected {
            self.abort_upload(plugin, part.upload);
            return Err(invalid("more values than the grids need"));
        }
        {
            let mut f = lock(&file);
            if let Err(e) = f.file.write_all(&part.values_le) {
                drop(f);
                self.abort_upload(plugin, part.upload);
                return Err(host_io(&e));
            }
        }
        let mut g = lock(&self.inner);
        let Some(u) = g.uploads.get_mut(&key) else {
            return Err(invalid("the field was dropped while it was sent"));
        };
        u.written += n;
        u.next_seq += 1;
        Ok(())
    }

    fn begin_upload(
        &self,
        plugin: &str,
        part: FieldPart,
        key: (String, u32),
    ) -> Result<(), HostError> {
        let Some(head) = part.head else {
            return Err(invalid("the first part of a field has its head"));
        };
        let per_plugin = self.budget.plugin_disk_bytes();
        check_field_head(&head, per_plugin)?;
        let expected = head
            .total_values()
            .and_then(|n| n.checked_mul(4))
            .ok_or(HostError::TooLarge)?;
        let mut g = lock(&self.inner);
        // Identity and count rules first, so a bad first part never costs
        // the plugin an upload that is fine. The plugin's other half-sent
        // uploads are about to go, so only its fields count.
        let freed = match &head.replaces {
            Some(id) => {
                let Some(f) = g.find(id).filter(|f| f.publisher == plugin) else {
                    return Err(invalid("no such field of yours"));
                };
                if !f.meta.same_identity(&head.meta) {
                    return Err(invalid(
                        "the identity (dataset, quantity, level, part) must stay the same",
                    ));
                }
                f.bytes
            }
            None => {
                if g.same_identity(plugin, &head.meta).is_some() {
                    return Err(invalid("this field exists: use replace"));
                }
                let stored = g.fields.values().filter(|f| f.publisher == plugin).count();
                if stored >= MAX_FIELDS_PER_PLUGIN {
                    return Err(HostError::TooLarge);
                }
                0
            }
        };
        // A plugin sends one field at a time, so a new first part makes its
        // older half-sent uploads stale (one whose abort was lost, or whose
        // next part got "busy"): they stop holding budget and disk.
        let stale: Vec<(String, u32)> = g
            .uploads
            .keys()
            .filter(|(p, _)| p == plugin)
            .cloned()
            .collect();
        for k in stale {
            g.drop_upload(&k);
        }
        let keep = vec![(plugin.to_string(), head.meta.dataset.clone())];
        self.make_room(&mut g, plugin, expected, freed, &keep)?;
        g.next_file += 1;
        let path = self.dir.join(format!("up-{}.part", g.next_file));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| host_io(&e))?;
        let order_key = key.clone();
        g.uploads.insert(
            key,
            Upload {
                head,
                expected,
                written: 0,
                next_seq: 1,
                file: Arc::new(Mutex::new(UploadFile {
                    path,
                    file,
                    done: false,
                })),
            },
        );
        drop(g);
        // The values of part 0.
        let (file, _) = {
            let g = lock(&self.inner);
            match g.uploads.get(&order_key) {
                Some(u) => (u.file.clone(), ()),
                None => return Err(invalid("the field was dropped while it was sent")),
            }
        };
        let n = part.values_le.len() as u64;
        if n > expected {
            self.abort_upload(plugin, order_key.1);
            return Err(invalid("more values than the grids need"));
        }
        if let Err(e) = lock(&file).file.write_all(&part.values_le) {
            self.abort_upload(plugin, order_key.1);
            return Err(host_io(&e));
        }
        if let Some(u) = lock(&self.inner).uploads.get_mut(&order_key) {
            u.written = n;
        }
        Ok(())
    }

    /// Make room for `need` bytes of `plugin`, evicting the datasets used
    /// least recently (never a shown one, never one in `keep`): its own
    /// first if it is over its half, then anyone's if the disk is full.
    /// `freed` bytes of the plugin's are about to be replaced.
    fn make_room(
        &self,
        g: &mut Inner,
        plugin: &str,
        need: u64,
        freed: u64,
        keep: &[(String, String)],
    ) -> Result<(), HostError> {
        let per = self.budget.plugin_disk_bytes();
        if need > per {
            return Err(HostError::TooLarge);
        }
        while g.plugin_bytes(plugin).saturating_sub(freed) + need > per {
            let Some((p, d)) = g.lru_dataset(Some(plugin), keep) else {
                return Err(HostError::TooLarge);
            };
            g.evict_dataset(&p, &d, plugin);
        }
        while g.disk_used().saturating_sub(freed) + need > self.budget.disk_bytes {
            let Some((p, d)) = g.lru_dataset(None, keep) else {
                return Err(HostError::TooLarge);
            };
            g.evict_dataset(&p, &d, plugin);
        }
        Ok(())
    }

    /// Drop a half-sent upload.
    pub fn abort_upload(&self, plugin: &str, upload: u32) {
        let key = (plugin.to_string(), upload);
        lock(&self.inner).drop_upload(&key);
    }

    /// Drop every half-sent upload of a plugin (it stopped or went).
    pub fn abort_uploads(&self, plugin: &str) {
        let mut g = lock(&self.inner);
        let keys: Vec<(String, u32)> = g
            .uploads
            .keys()
            .filter(|(p, _)| p == plugin)
            .cloned()
            .collect();
        for k in keys {
            g.drop_upload(&k);
        }
    }

    /// The last message of a field sent in `parts` parts: check it is all
    /// there, then store it (or replace the field it replaces).
    pub fn upload_commit(
        &self,
        plugin: &str,
        upload: u32,
        parts: u32,
    ) -> Result<FieldId, HostError> {
        self.need_usable()?;
        let key = (plugin.to_string(), upload);
        let up = {
            let mut g = lock(&self.inner);
            let Some(u) = g.uploads.get(&key) else {
                return Err(invalid("no field is being sent"));
            };
            if u.next_seq != parts || u.written != u.expected {
                g.drop_upload(&key);
                return Err(invalid("the field is not complete"));
            }
            let Some(u) = g.uploads.remove(&key) else {
                return Err(invalid("no field is being sent"));
            };
            u
        };
        // The file is complete: move it to its place.
        let final_path;
        let spill_file;
        {
            let mut f = lock(&up.file);
            if let Err(e) = f.file.flush() {
                return Err(host_io(&e));
            }
            let mut g = lock(&self.inner);
            g.next_file += 1;
            final_path = self.dir.join(format!("f{}.f32", g.next_file));
            drop(g);
            if let Err(e) = std::fs::rename(&f.path, &final_path) {
                return Err(host_io(&e));
            }
            f.done = true;
            spill_file = f.file.try_clone().map_err(|e| host_io(&e))?;
        }
        let spill = Arc::new(Spill {
            path: final_path,
            file: spill_file,
            reads: AtomicU64::new(0),
        });
        let head = up.head;
        let mut g = lock(&self.inner);
        g.generation += 1;
        let generation = g.generation;
        let tick = g.touch_tick();
        // The rules again: another upload may have taken the place meanwhile.
        match &head.replaces {
            Some(id) => {
                let key = g
                    .by_id
                    .get(id)
                    .copied()
                    .filter(|k| g.fields.get(k).is_some_and(|f| f.publisher == plugin));
                let Some(key) = key else {
                    return Err(invalid("the field was removed while it was sent"));
                };
                let Some(f) = g.fields.get_mut(&key) else {
                    return Err(invalid("the field was removed while it was sent"));
                };
                f.meta = head.meta;
                f.area = head.area;
                f.columns = head.columns;
                f.rows = head.rows;
                f.generation = generation;
                f.bytes = up.expected;
                f.spill = spill;
                f.ram = None;
                f.warming = None;
                f.unreadable = false;
                f.last_used = tick;
                g.changed_by.insert(plugin.to_string());
                let Some(f) = g.fields.get(&key) else {
                    return Err(invalid("the field was removed while it was sent"));
                };
                let (fid, readers) = (f.id.clone(), f.readers.clone());
                let (publisher, dataset) = (f.publisher.clone(), f.meta.dataset.clone());
                for plugin in readers {
                    g.push_notice(FieldNotice {
                        plugin,
                        field_id: fid.clone(),
                        publisher: publisher.clone(),
                        dataset: dataset.clone(),
                        kind: FieldNoticeKind::Replaced,
                    });
                }
                Ok(fid)
            }
            None => {
                if g.same_identity(plugin, &head.meta).is_some() {
                    return Err(invalid("this field exists: use replace"));
                }
                let mine = g.fields.values().filter(|f| f.publisher == plugin).count();
                if mine >= MAX_FIELDS_PER_PLUGIN {
                    return Err(HostError::TooLarge);
                }
                g.changed_by.insert(plugin.to_string());
                g.next_id += 1;
                let n = g.next_id;
                let id = format!("fld-{n}");
                g.by_id.insert(id.clone(), n);
                g.fields.insert(
                    n,
                    Field {
                        id: id.clone(),
                        publisher: plugin.to_string(),
                        meta: head.meta,
                        area: head.area,
                        columns: head.columns,
                        rows: head.rows,
                        generation,
                        bytes: up.expected,
                        spill,
                        ram: None,
                        readers: BTreeSet::new(),
                        last_used: tick,
                        warming: None,
                        unreadable: false,
                    },
                );
                Ok(id)
            }
        }
    }

    // -------------------------------------------------------- remove

    /// Remove a field `plugin` published.
    pub fn remove(&self, plugin: &str, id: &str) -> Result<(), HostError> {
        let mut g = lock(&self.inner);
        let key = g
            .by_id
            .get(id)
            .copied()
            .filter(|k| g.fields.get(k).is_some_and(|f| f.publisher == plugin));
        match key {
            Some(k) => {
                g.changed_by.insert(plugin.to_string());
                g.drop_told(k, FieldNoticeKind::Removed);
                Ok(())
            }
            None => Err(invalid("no such field of yours")),
        }
    }

    /// Remove every field of `dataset` that `plugin` published.
    pub fn remove_dataset(&self, plugin: &str, dataset: &str) -> Result<(), HostError> {
        {
            let mut g = lock(&self.inner);
            let keys: Vec<u64> = g
                .fields
                .iter()
                .filter(|(_, f)| f.publisher == plugin && f.meta.dataset == dataset)
                .map(|(k, _)| *k)
                .collect();
            if !keys.is_empty() {
                g.changed_by.insert(plugin.to_string());
            }
            for k in keys {
                g.drop_told(k, FieldNoticeKind::Removed);
            }
        }
        Ok(())
    }

    /// Everything of a plugin goes (it was turned off, updated or removed).
    pub fn remove_plugin(&self, plugin: &str) {
        {
            let mut g = lock(&self.inner);
            let keys: Vec<u64> = g
                .fields
                .iter()
                .filter(|(_, f)| f.publisher == plugin)
                .map(|(k, _)| *k)
                .collect();
            if !keys.is_empty() {
                g.changed_by.insert(plugin.to_string());
            }
            for k in keys {
                g.drop_told(k, FieldNoticeKind::Removed);
            }
            g.watched(|g| {
                g.shown.remove(plugin);
                g.mine_panels.remove(plugin);
            });
            let ups: Vec<(String, u32)> = g
                .uploads
                .keys()
                .filter(|(p, _)| p == plugin)
                .cloned()
                .collect();
            for k in ups {
                g.drop_upload(&k);
            }
        }
    }

    // -------------------------------------------------------- list

    /// The fields `reader` may see: its own, and with `may_read_others`
    /// everyone's. Two plugins that publish the same quantity are both
    /// listed.
    /// The field with this id, if there is one.
    pub fn info_of(&self, id: &str) -> Option<FieldInfo> {
        let g = lock(&self.inner);
        g.find(id).map(|f| f.info(g.drawn(f)))
    }

    /// Who published the field, if there is one with this id.
    pub fn publisher_of(&self, id: &str) -> Option<String> {
        lock(&self.inner).find(id).map(|f| f.publisher.clone())
    }

    /// Fields on the chart come first, then the newest run, then by id.
    pub fn list(&self, reader: &str, may_read_others: bool) -> Vec<FieldInfo> {
        let g = lock(&self.inner);
        let mut seen: Vec<&Field> = g
            .fields
            .values()
            .filter(|f| f.publisher == reader || may_read_others)
            .collect();
        let drawn = |f: &Field| g.drawn(f);
        let sources: BTreeSet<(&str, &str)> = seen
            .iter()
            .filter(|f| drawn(f))
            .map(|f| (f.publisher.as_str(), f.meta.source.as_str()))
            .collect();
        seen.sort_by_cached_key(|f| {
            (
                !drawn(f),
                !sources.contains(&(f.publisher.as_str(), f.meta.source.as_str())),
                std::cmp::Reverse(f.meta.run_time_ms),
                f.id.clone(),
            )
        });
        seen.into_iter()
            .take(MAX_LISTED_FIELDS)
            .map(|f| f.info(drawn(f)))
            .collect()
    }

    // ------------------------------------------------------ what is drawn

    /// Replace the list of fields `plugin` has drawn. Every one must be a
    /// field of its own, or with `may_read_others` anyone's, with a look its
    /// quantity has.
    pub fn show(
        &self,
        plugin: &str,
        list: &[(FieldId, FieldLook)],
        may_read_others: bool,
    ) -> Result<(), HostError> {
        if list.len() > MAX_SHOWN_FIELDS {
            return Err(HostError::TooLarge);
        }
        let mut g = lock(&self.inner);
        for (id, look) in list {
            let Some(f) = g
                .find(id)
                .filter(|f| f.publisher == plugin || may_read_others)
            else {
                return Err(invalid("no such field of yours"));
            };
            if !looks_of(f.meta.quantity).contains(look) {
                return Err(invalid("that look does not fit the field"));
            }
        }
        let old = g.shown.get(plugin).map_or(&[][..], Vec::as_slice);
        if old != list {
            g.watched(|g| {
                if list.is_empty() {
                    g.shown.remove(plugin);
                } else {
                    g.shown.insert(plugin.to_string(), list.to_vec());
                }
            });
            g.changed_by.insert(plugin.to_string());
        }
        Ok(())
    }

    /// The person's switch for a plugin.
    pub fn set_hidden(&self, plugin: &str, hidden: bool) {
        lock(&self.inner).redraw([plugin], |g| {
            if hidden {
                g.hidden.insert(plugin.to_string());
            } else {
                g.hidden.remove(plugin);
            }
        });
    }

    /// The person's own switch is off (see [`draws`](Self::draws) for what
    /// is on the chart).
    pub fn is_hidden(&self, plugin: &str) -> bool {
        lock(&self.inner).hidden.contains(plugin)
    }

    /// Whether what `plugin` draws is on the chart.
    pub fn draws(&self, plugin: &str) -> bool {
        lock(&self.inner).draws(plugin)
    }

    /// Whether a panel of `plugin` said that its drawing goes with it.
    pub fn goes_with_panel(&self, plugin: &str) -> bool {
        lock(&self.inner).with_panel.contains_key(plugin)
    }

    /// What the newest tree of a panel said about it: that the plugin's
    /// drawing goes with it (`goes`), and that only the plugin's fields are
    /// drawn while it is open (`mine`). True: the plugin came onto the chart
    /// or left it.
    pub fn set_panel_hints(&self, plugin: &str, panel: &str, goes: bool, mine: bool) -> bool {
        fn set(of: &mut BTreeMap<String, BTreeSet<String>>, plugin: &str, panel: &str, on: bool) {
            if on {
                of.entry(plugin.to_string())
                    .or_default()
                    .insert(panel.to_string());
            } else if let Some(panels) = of.get_mut(plugin) {
                panels.remove(panel);
                if panels.is_empty() {
                    of.remove(plugin);
                }
            }
        }
        let changed = lock(&self.inner).redraw([plugin], |g| {
            set(&mut g.with_panel, plugin, panel, goes);
            set(&mut g.mine_panels, plugin, panel, mine);
        });
        !changed.is_empty()
    }

    /// Forget what the panels of `plugin` said (it was uninstalled, or
    /// another version of it is coming).
    pub fn forget_panels(&self, plugin: &str) {
        lock(&self.inner).redraw([plugin], |g| {
            g.with_panel.remove(plugin);
            g.mine_panels.remove(plugin);
        });
    }

    /// The plugins whose chart buttons under the level warning are kept back
    /// now, for a panel that is alone.
    pub fn buttons_kept_back(&self) -> BTreeSet<String> {
        lock(&self.inner).kept_back()
    }

    /// The plugin whose panel is open. Gives back the plugins that came
    /// onto the chart or left it.
    pub fn set_open_panel(&self, plugin: Option<&str>) -> Vec<String> {
        let mut g = lock(&self.inner);
        if g.open_panel.as_deref() == plugin {
            return Vec::new();
        }
        let old = g.open_panel.clone();
        let touched: Vec<&str> = old.as_deref().into_iter().chain(plugin).collect();
        g.redraw(touched, |g| g.open_panel = plugin.map(str::to_string))
    }

    /// The list `plugin` last gave, whether or not it is switched on.
    pub fn shown_list(&self, plugin: &str) -> Vec<(FieldId, FieldLook)> {
        lock(&self.inner)
            .shown
            .get(plugin)
            .cloned()
            .unwrap_or_default()
    }

    /// The fields on the chart now, and how: asked for, still in the store,
    /// of a plugin that is drawn.
    pub fn on_chart(&self) -> HashMap<FieldId, FieldLook> {
        let g = lock(&self.inner);
        g.fields
            .values()
            .filter_map(|f| Some((f.id.clone(), g.look_of(f)?.1)))
            .collect()
    }

    /// The plugin that has the field on the chart, if one has.
    pub fn shown_by(&self, id: &str) -> Option<String> {
        let g = lock(&self.inner);
        g.look_of(g.find(id)?).map(|(by, _)| by.to_string())
    }

    /// Where and when each field on the chart has data.
    pub(crate) fn coverage(&self) -> Vec<Coverage> {
        let g = lock(&self.inner);
        g.fields
            .values()
            .filter_map(|f| {
                Some(Coverage {
                    shown_by: g.look_of(f)?.0.to_string(),
                    quantity: f.meta.quantity,
                    area: f.area,
                    first_ms: *f.meta.valid_times_ms.first()?,
                    last_ms: *f.meta.valid_times_ms.last()?,
                })
            })
            .collect()
    }

    /// The areas of the fields `plugin` shows on the chart that have data at
    /// `at_ms`; with none, of all it has on the chart.
    pub fn shown_areas(&self, plugin: &str, at_ms: i64) -> Vec<Bbox> {
        let mut all = self.coverage();
        all.retain(|c| c.shown_by == plugin);
        if all.iter().any(|c| c.has_data(at_ms)) {
            all.retain(|c| c.has_data(at_ms));
        }
        all.into_iter().map(|c| c.area).collect()
    }

    /// Every field with its generation (a number that changes when the
    /// field is replaced), for the engine's own use: the field layers.
    pub fn list_with_generation(&self) -> Vec<(FieldInfo, u64)> {
        let g = lock(&self.inner);
        g.fields
            .values()
            .take(MAX_LISTED_FIELDS)
            .map(|f| (f.info(g.drawn(f)), f.generation))
            .collect()
    }

    /// Every committed field (an upload still arriving is not one), with
    /// its generation and whether it can be read (no read of its file has
    /// failed): what the field layers are made from.
    pub fn list_for_layers(&self) -> Vec<(FieldInfo, u64, bool)> {
        let g = lock(&self.inner);
        g.fields
            .values()
            .take(MAX_LISTED_FIELDS)
            .map(|f| (f.info(g.drawn(f)), f.generation, !f.unreadable))
            .collect()
    }

    /// The datasets kept safe from eviction now: (publisher, dataset).
    #[doc(hidden)]
    pub fn pinned_datasets(&self) -> Vec<(String, String)> {
        lock(&self.inner).kept().into_iter().collect()
    }

    /// Is the field still in the store? (For tests.)
    #[doc(hidden)]
    pub fn in_store(&self, id: &str) -> bool {
        lock(&self.inner).find(id).is_some()
    }

    /// Empty a field's file, so every read of it fails. Test hook.
    #[doc(hidden)]
    #[cfg(feature = "test-hooks")]
    pub fn plugin_test_break_field(&self, id: &str) {
        let mut g = lock(&self.inner);
        if let Some(f) = g.by_id.get(id).copied().and_then(|k| g.fields.get_mut(&k)) {
            f.ram = None;
            if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&f.spill.path) {
                let _ = file.set_len(0);
            }
        }
    }

    // -------------------------------------------------------- reading

    /// A snapshot of a field for `reader`: `NotAllowed` for another
    /// plugin's field without permission. A foreign read is remembered, so
    /// the reader is told when the field is evicted.
    fn snap_for(
        &self,
        reader: Option<&str>,
        may_read_others: bool,
        id: &str,
    ) -> Result<Snap, HostError> {
        let mut g = lock(&self.inner);
        let tick = g.touch_tick();
        let key = g.by_id.get(id).copied();
        let Some(f) = key.and_then(|k| g.fields.get_mut(&k)) else {
            return Err(invalid(&format!("no such field: {id}")));
        };
        if let Some(r) = reader
            && f.publisher != r
        {
            if !may_read_others {
                return Err(HostError::NotAllowed);
            }
            f.readers.insert(r.to_string());
        }
        f.last_used = tick;
        Ok(f.snap())
    }

    /// The other half of an antimeridian pair, if there is one.
    fn partner(&self, s: &Snap) -> Option<Snap> {
        let g = lock(&self.inner);
        g.fields
            .values()
            .find(|o| {
                o.id != s.id
                    && o.publisher == s.publisher
                    && o.meta.dataset == s.meta.dataset
                    && o.meta.quantity == s.meta.quantity
                    && o.meta.level == s.meta.level
                    && o.meta.part != s.meta.part
            })
            .map(Field::snap)
    }

    /// Keep a field in memory if it fits the RAM budget (its plugin's half
    /// and the whole), making room by dropping the memory copies used least
    /// recently. The file stays: this only makes reads faster.
    fn warm(&self, s: &Snap) -> Snap {
        if s.ram.is_some() {
            return s.clone();
        }
        let bytes = s.total_values() as u64 * 4;
        {
            let mut g = lock(&self.inner);
            if bytes > self.budget.plugin_ram_bytes() || bytes > self.budget.ram_bytes {
                return s.clone();
            }
            let Some(k) = g.by_id.get(&s.id).copied() else {
                return s.clone();
            };
            // Another reader is loading it: read from the file meanwhile.
            if g.fields
                .get(&k)
                .is_none_or(|f| f.generation != s.generation || f.warming.is_some())
            {
                return s.clone();
            }
            // Drop memory copies, oldest first, of this plugin then of all.
            let mine = s.publisher.clone();
            for scope in [Some(mine.as_str()), None] {
                loop {
                    let over = match scope {
                        Some(p) => g.plugin_ram(p) + bytes > self.budget.plugin_ram_bytes(),
                        None => g.ram_used() + bytes > self.budget.ram_bytes,
                    };
                    if !over {
                        break;
                    }
                    let victim = g
                        .fields
                        .iter()
                        .filter(|(_, f)| f.ram.is_some() && f.id != s.id)
                        .filter(|(_, f)| scope.is_none_or(|p| f.publisher == p))
                        .min_by_key(|(_, f)| f.last_used)
                        .map(|(k, _)| *k);
                    let Some(v) = victim else {
                        return s.clone();
                    };
                    if let Some(f) = g.fields.get_mut(&v) {
                        f.ram = None;
                    }
                }
            }
            // The room is taken now, before the read.
            if let Some(f) = g.fields.get_mut(&k) {
                f.warming = Some(s.generation);
            }
        }
        // Read outside the lock.
        let mut all = vec![0.0f32; s.total_values()];
        let read = s.read(0, &mut all);
        let mut g = lock(&self.inner);
        let Some(f) = g
            .by_id
            .get(&s.id)
            .copied()
            .and_then(|k| g.fields.get_mut(&k))
        else {
            return s.clone();
        };
        if f.warming == Some(s.generation) {
            f.warming = None;
        }
        if read.is_err() || f.generation != s.generation {
            return s.clone();
        }
        let arc = Arc::new(all);
        f.ram = Some(arc.clone());
        let mut out = s.clone();
        out.ram = Some(arc);
        out
    }

    /// How many reads the field's file has had (0 for no such field).
    /// Test hook.
    #[doc(hidden)]
    pub fn file_reads(&self, id: &str) -> u64 {
        let g = lock(&self.inner);
        g.find(id)
            .map_or(0, |f| f.spill.reads.load(Ordering::Relaxed))
    }

    /// Is the field kept in memory now? (For tests.)
    pub fn in_memory(&self, id: &str) -> bool {
        let g = lock(&self.inner);
        g.find(id).is_some_and(|f| f.ram.is_some())
    }

    // -------------------------------------------------------- read-grid

    /// The grids of a field that cover `from_ms` to `to_ms` (and the step
    /// at or before `from_ms` and at or after `to_ms`), each cut to the
    /// points inside `area` plus one more beyond each edge. For the engine's
    /// own use: no plugin is checked or remembered.
    pub fn read_grid(
        &self,
        id: &str,
        area: Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<GridSet, HostError> {
        let s = self.snap_for(None, true, id)?;
        self.read_grid_snap(&s, area, from_ms, to_ms)
    }

    /// `read_grid` for a plugin that asked.
    pub fn read_grid_for(
        &self,
        reader: &str,
        may_read_others: bool,
        id: &str,
        area: Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<GridSet, HostError> {
        let s = self.snap_for(Some(reader), may_read_others, id)?;
        self.read_grid_snap(&s, area, from_ms, to_ms)
    }

    fn read_grid_snap(
        &self,
        s: &Snap,
        area: Bbox,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<GridSet, HostError> {
        let s = self.warm(s);
        let cut = Cut::new(&s, area, from_ms, to_ms)?;
        let all = cut.values(0, cut.total())?;
        let per = cut.plane() * s.comps();
        let grids = (0..cut.steps.len())
            .map(|i| Grid {
                area: cut.area,
                columns: cut.cols as u32,
                rows: cut.rows as u32,
                values: all[i * per..(i + 1) * per].to_vec(),
            })
            .collect();
        Ok(GridSet {
            run_time_ms: s.meta.run_time_ms,
            valid_times_ms: cut
                .steps
                .iter()
                .map(|&i| s.meta.valid_times_ms[i])
                .collect(),
            grids,
        })
    }

    /// One part of the answer to a read, for the wire. `generation` is 0
    /// for part 0 and what part 0 said for the others: a field that was
    /// replaced in between is `Busy`, and the reader starts again.
    #[allow(clippy::too_many_arguments)]
    pub fn read_grid_part(
        &self,
        reader: &str,
        may_read_others: bool,
        id: &str,
        area: Bbox,
        from_ms: i64,
        to_ms: i64,
        part: u32,
        generation: u64,
    ) -> Result<GridPart, HostError> {
        let s = self.snap_for(Some(reader), may_read_others, id)?;
        if part > 0 && generation != s.generation {
            return Err(HostError::Busy);
        }
        let s = self.warm(&s);
        let cut = Cut::new(&s, area, from_ms, to_ms)?;
        let per_part = MAX_FIELD_PART_BYTES / 4;
        let total = cut.total();
        let parts = total.div_ceil(per_part).max(1);
        let part_u = part as usize;
        if part_u >= parts {
            return Err(invalid("that part of the answer does not exist"));
        }
        let start = part_u * per_part;
        let end = (start + per_part).min(total);
        let values = cut.values(start, end)?;
        Ok(GridPart {
            parts: parts as u32,
            generation: s.generation,
            head: (part == 0).then(|| GridHead {
                run_time_ms: s.meta.run_time_ms,
                valid_times_ms: cut
                    .steps
                    .iter()
                    .map(|&i| s.meta.valid_times_ms[i])
                    .collect(),
                area: cut.area,
                columns: cut.cols as u32,
                rows: cut.rows as u32,
            }),
            values_le: floats_to_le(&values),
        })
    }

    // -------------------------------------------------------- sample

    /// Sample fields at one time (see `fields.sample`): bilinear in space,
    /// linear in time, vectors as u and v, directions as angles, NaN
    /// outside the area or the time range. A field that is one of two
    /// antimeridian parts is sampled as the joined field. One entry for
    /// each id; a vector field gives `u0, v0, u1, v1, …`. For the engine's
    /// own use: no plugin is checked.
    pub fn sample(
        &self,
        ids: &[String],
        points: &[(f64, f64)],
        time_ms: i64,
    ) -> Result<Vec<Vec<f32>>, HostError> {
        self.sample_inner(None, true, ids, points, time_ms)
    }

    /// `sample` for a plugin that asked.
    pub fn sample_for(
        &self,
        reader: &str,
        may_read_others: bool,
        ids: &[String],
        points: &[(f64, f64)],
        time_ms: i64,
    ) -> Result<Vec<Vec<f32>>, HostError> {
        self.sample_inner(Some(reader), may_read_others, ids, points, time_ms)
    }

    fn sample_inner(
        &self,
        reader: Option<&str>,
        may_read_others: bool,
        ids: &[String],
        points: &[(f64, f64)],
        time_ms: i64,
    ) -> Result<Vec<Vec<f32>>, HostError> {
        if ids.len() > MAX_SAMPLE_FIELDS || points.len() > MAX_SAMPLE_POINTS {
            return Err(HostError::TooLarge);
        }
        for (lat, lon) in points {
            check_field_point(*lat, *lon)?;
        }
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let s = self.snap_for(reader, may_read_others, id)?;
            let mut group = vec![s];
            if let Some(p) = self.partner(&group[0]) {
                // A reader of one half reads the other: it is the same field.
                if let Some(r) = reader {
                    let mut g = lock(&self.inner);
                    if let Some(f) = g
                        .by_id
                        .get(&p.id)
                        .copied()
                        .and_then(|k| g.fields.get_mut(&k))
                        && f.publisher != r
                    {
                        f.readers.insert(r.to_string());
                    }
                }
                group.push(p);
            }
            group.sort_by_key(|s| s.meta.part);
            let group: Vec<Snap> = group.iter().map(|s| self.warm(s)).collect();
            match sample_group(&group, points, time_ms) {
                Ok(v) => out.push(v),
                Err(e) => {
                    // Marked, so the layers can show an older run instead.
                    let mut g = lock(&self.inner);
                    for s in &group {
                        if let Some(f) = g
                            .by_id
                            .get(&s.id)
                            .copied()
                            .and_then(|k| g.fields.get_mut(&k))
                            && f.generation == s.generation
                        {
                            f.unreadable = true;
                        }
                    }
                    return Err(e);
                }
            }
        }
        Ok(out)
    }

    /// Every value the pinned datasets have at one point and time. One entry for each field (the two halves of
    /// an antimeridian pair count as one); fields with no data there are
    /// left out. Empty while nothing is pinned ([`FieldStore::set_pinned`]).
    pub fn values_at(
        &self,
        lat_deg: f64,
        lon_deg: f64,
        time_ms: i64,
    ) -> Result<Vec<PointValue>, HostError> {
        let pinned = lock(&self.inner).kept();
        let shown = |publisher: &str, meta: &FieldMeta| {
            pinned.contains(&(publisher.to_string(), meta.dataset.clone()))
        };
        self.values_of(&shown, lat_deg, lon_deg, time_ms)
    }

    /// [`values_at`](Self::values_at) for the fields that `want` takes, by
    /// publisher and meta. `want` is called with the store locked.
    pub(super) fn values_of(
        &self,
        want: &dyn Fn(&str, &FieldMeta) -> bool,
        lat_deg: f64,
        lon_deg: f64,
        time_ms: i64,
    ) -> Result<Vec<PointValue>, HostError> {
        check_field_point(lat_deg, lon_deg)?;
        let firsts: Vec<(FieldId, FieldMeta, String)> = {
            let g = lock(&self.inner);
            let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();
            g.fields
                .values()
                .filter(|f| want(&f.publisher, &f.meta))
                .filter(|f| {
                    // One entry for a pair: the lowest part's.
                    seen.insert((
                        f.publisher.clone(),
                        f.meta.dataset.clone(),
                        format!("{:?}|{:?}", f.meta.quantity, f.meta.level),
                    ))
                })
                .map(|f| (f.id.clone(), f.meta.clone(), f.publisher.clone()))
                .collect()
        };
        let mut out = Vec::new();
        for (id, meta, publisher) in firsts {
            // One field that cannot be read is left out; the others stay.
            let v = match self.sample(std::slice::from_ref(&id), &[(lat_deg, lon_deg)], time_ms) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("dhruva: value here: field {id:?} skipped: {e:?}");
                    continue;
                }
            };
            let values = v.into_iter().next().unwrap_or_default();
            if values.is_empty() || values.iter().all(|x| x.is_nan()) {
                continue;
            }
            out.push(PointValue {
                field_id: id,
                publisher,
                dataset: meta.dataset,
                quantity: meta.quantity,
                level: meta.level,
                source: meta.source,
                run_time_ms: meta.run_time_ms,
                values,
            });
        }
        Ok(out)
    }
}

/// Empty the spill folder and make sure it exists. A link in its place is
/// removed, not followed.
fn reset_dir(dir: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(m) if m.file_type().is_symlink() => std::fs::remove_file(dir)?,
        Ok(m) if m.is_dir() => {
            for e in std::fs::read_dir(dir)? {
                let e = e?;
                let p = e.path();
                let ty = e.file_type()?;
                if ty.is_dir() {
                    std::fs::remove_dir_all(&p)?;
                } else {
                    std::fs::remove_file(&p)?;
                }
            }
        }
        Ok(_) => std::fs::remove_file(dir)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::create_dir_all(dir)
}

/// The head of a field made of in-memory grids, with every shape rule: all
/// grids have the area, columns and rows of the first, and the values of
/// each match them.
fn head_of(
    replaces: Option<String>,
    meta: FieldMeta,
    grids: &[Grid],
) -> Result<FieldHead, HostError> {
    let Some(first) = grids.first() else {
        return Err(invalid("a field needs at least one grid"));
    };
    if meta.valid_times_ms.len() > MAX_FIELD_STEPS {
        return Err(HostError::TooLarge);
    }
    if grids.len() != meta.valid_times_ms.len() {
        return Err(invalid("one grid for each valid time"));
    }
    let comps = meta.quantity.components() as u64;
    for g in grids {
        check_bbox(&g.area, "a grid area")?;
        if g.columns < 2 || g.rows < 2 {
            return Err(invalid("a grid needs at least 2 columns and 2 rows"));
        }
        let n = u64::from(g.columns) * u64::from(g.rows);
        if n > MAX_FIELD_POINTS {
            return Err(HostError::TooLarge);
        }
        if g.values.len() as u64 != n * comps {
            return Err(invalid("values do not match columns and rows"));
        }
        if g.columns != first.columns || g.rows != first.rows || g.area != first.area {
            return Err(invalid(
                "all grids of a field have the same area, columns and rows",
            ));
        }
    }
    Ok(FieldHead {
        replaces,
        meta,
        area: first.area,
        columns: first.columns,
        rows: first.rows,
    })
}

// ---------------------------------------------------------------- cutting

/// The part of a field a read gives: some steps, a block of rows and
/// columns. Values are made on demand by value index, so a part of a big
/// answer costs about that part.
struct Cut<'a> {
    s: &'a Snap,
    steps: Vec<usize>,
    c_lo: usize,
    r_lo: usize,
    cols: usize,
    rows: usize,
    area: Bbox,
}

impl<'a> Cut<'a> {
    fn new(s: &'a Snap, area: Bbox, from_ms: i64, to_ms: i64) -> Result<Cut<'a>, HostError> {
        if from_ms > to_ms {
            return Err(invalid("from-ms is above to-ms"));
        }
        check_bbox(&area, "the area")?;
        // Steps: all inside the range, and the one at or before `from` and
        // the one at or after `to` where they exist.
        let t = &s.meta.valid_times_ms;
        let mut picked: Vec<usize> = (0..t.len())
            .filter(|&i| t[i] >= from_ms && t[i] <= to_ms)
            .collect();
        if let Some(i) = (0..t.len()).rev().find(|&i| t[i] <= from_ms) {
            picked.push(i);
        }
        if let Some(i) = (0..t.len()).find(|&i| t[i] >= to_ms) {
            picked.push(i);
        }
        picked.sort_unstable();
        picked.dedup();
        if picked.is_empty() {
            // Every step is after `to` or before `from`: the nearest one.
            picked.push(if t[0] > to_ms { 0 } else { t.len() - 1 });
        }
        let a = s.area;
        let (cols, rows) = (s.columns as i64, s.rows as i64);
        let dx = (a.east_deg - a.west_deg) / (cols - 1) as f64;
        let dy = (a.north_deg - a.south_deg) / (rows - 1) as f64;
        let c_lo = ((area.west_deg - a.west_deg) / dx - 1e-9).ceil() as i64 - 1;
        let c_hi = ((area.east_deg - a.west_deg) / dx + 1e-9).floor() as i64 + 1;
        let r_lo = ((a.north_deg - area.north_deg) / dy - 1e-9).ceil() as i64 - 1;
        let r_hi = ((a.north_deg - area.south_deg) / dy + 1e-9).floor() as i64 + 1;
        let (mut c_lo, mut c_hi) = (c_lo.max(0), c_hi.min(cols - 1));
        let (mut r_lo, mut r_hi) = (r_lo.max(0), r_hi.min(rows - 1));
        if c_lo > c_hi || r_lo > r_hi {
            return Err(invalid("the area does not touch the field"));
        }
        if c_hi == c_lo {
            if c_hi < cols - 1 {
                c_hi += 1;
            } else {
                c_lo -= 1;
            }
        }
        if r_hi == r_lo {
            if r_hi < rows - 1 {
                r_hi += 1;
            } else {
                r_lo -= 1;
            }
        }
        Ok(Cut {
            s,
            steps: picked,
            c_lo: c_lo as usize,
            r_lo: r_lo as usize,
            cols: (c_hi - c_lo + 1) as usize,
            rows: (r_hi - r_lo + 1) as usize,
            area: Bbox {
                west_deg: a.west_deg + c_lo as f64 * dx,
                east_deg: a.west_deg + c_hi as f64 * dx,
                north_deg: a.north_deg - r_lo as f64 * dy,
                south_deg: a.north_deg - r_hi as f64 * dy,
            },
        })
    }

    fn plane(&self) -> usize {
        self.cols * self.rows
    }

    /// Values in the whole cut.
    fn total(&self) -> usize {
        self.steps.len() * self.s.comps() * self.plane()
    }

    /// The values `start..end` of the cut, in the order of a grid set: step
    /// by step, each with its planes, row by row.
    fn values(&self, start: usize, end: usize) -> Result<Vec<f32>, HostError> {
        let s = self.s;
        let comps = s.comps();
        let plane = self.plane();
        let mut out = vec![0.0f32; end - start];
        let mut i = start;
        while i < end {
            let plane_no = i / plane;
            let within = i % plane;
            let row = within / self.cols;
            let col = within % self.cols;
            let run = (self.cols - col).min(end - i);
            let step = self.steps[plane_no / comps];
            let comp = plane_no % comps;
            let src =
                ((step * comps + comp) * s.rows + (self.r_lo + row)) * s.columns + self.c_lo + col;
            s.read(src, &mut out[i - start..i - start + run])
                .map_err(|_| HostError::Failed("a field could not be read".into()))?;
            i += run;
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------- sampling

/// How a time falls between the steps of a field: the two steps and the
/// weight of the second, or `None` outside the range.
fn time_weights(times: &[i64], t: i64) -> Option<(usize, usize, f64)> {
    let (first, last) = (*times.first()?, *times.last()?);
    if t < first || t > last {
        return None;
    }
    let hi = times.partition_point(|&x| x < t);
    if times[hi] == t {
        return Some((hi, hi, 0.0));
    }
    let lo = hi - 1;
    // Times are checked to 1970..9999 on publish; saturating all the same.
    let w = t.saturating_sub(times[lo]) as f64 / times[hi].saturating_sub(times[lo]) as f64;
    Some((lo, hi, w))
}

fn contains(a: &Bbox, lat: f64, lon: f64) -> bool {
    lat >= a.south_deg && lat <= a.north_deg && lon >= a.west_deg && lon <= a.east_deg
}

/// The most bytes one read of a field file that is not in memory brings in
/// (rows of the steps a sample needs): what a sample holds besides its
/// answer, whatever the size of the field.
const WINDOW_BYTES: usize = 1 << 20;

/// Sample one field, or the two halves of an antimeridian pair (sorted by
/// part), at `points` and `time_ms`: `comps` values a point.
fn sample_group(
    group: &[Snap],
    points: &[(f64, f64)],
    time_ms: i64,
) -> Result<Vec<f32>, HostError> {
    let comps = group[0].comps();
    let mut out = vec![f32::NAN; points.len() * comps];
    let mut failed = false;
    // The points of each half: (index, lat, lon).
    let mut halves: Vec<Vec<(usize, f64, f64)>> = vec![Vec::new(); group.len()];
    for (i, &(lat, lon)) in points.iter().enumerate() {
        // The half the point is in. A point at 180 is also at -180.
        let mut pick = group.iter().position(|s| contains(&s.area, lat, lon));
        let mut lon = lon;
        if pick.is_none() && lon == 180.0 {
            lon = -180.0;
            pick = group.iter().position(|s| contains(&s.area, lat, lon));
        }
        if let Some(k) = pick {
            halves[k].push((i, lat, lon));
        }
    }
    for (s, pts) in group.iter().zip(&halves) {
        if pts.is_empty() {
            continue;
        }
        if s.ram.is_some() {
            let mut get = |at: usize| s.one(at, &mut failed);
            for &(i, lat, lon) in pts {
                let v = sample_point(s, lat, lon, time_ms, &mut get);
                out[i * comps..(i + 1) * comps].copy_from_slice(&v[..comps]);
            }
        } else if sample_from_file(s, pts, time_ms, &mut out).is_err() {
            failed = true;
        }
    }
    if failed {
        return Err(HostError::Failed("a field could not be read".into()));
    }
    Ok(out)
}

/// The cell a point (inside the area) falls in: its top-left row and
/// column, and how far into the cell it is.
fn cell(s: &Snap, lat: f64, lon: f64) -> (usize, usize, f64, f64) {
    let a = s.area;
    let x = (lon - a.west_deg) / (a.east_deg - a.west_deg) * (s.columns - 1) as f64;
    let y = (a.north_deg - lat) / (a.north_deg - a.south_deg) * (s.rows - 1) as f64;
    let c0 = (x.floor() as usize).min(s.columns - 2);
    let r0 = (y.floor() as usize).min(s.rows - 2);
    (r0, c0, x - c0 as f64, y - r0 as f64)
}

/// Sample points of a field that is not in memory: the rows the points
/// need, for the one or two steps of `time_ms`, are read a band at a time
/// (one read for each step and component of a band, at most
/// [`WINDOW_BYTES`] a band), never a read for each value.
fn sample_from_file(
    s: &Snap,
    pts: &[(usize, f64, f64)],
    time_ms: i64,
    out: &mut [f32],
) -> std::io::Result<()> {
    let comps = s.comps();
    // Outside the steps: NaN, as `out` already holds.
    let Some((t0, t1, wt)) = time_weights(&s.meta.valid_times_ms, time_ms) else {
        return Ok(());
    };
    let steps: &[usize] = if wt > 0.0 { &[t0, t1] } else { &[t0] };
    // Points by the row of their cell.
    let mut order: Vec<(usize, usize)> = pts
        .iter()
        .enumerate()
        .map(|(k, &(_, lat, lon))| (cell(s, lat, lon).0, k))
        .collect();
    order.sort_unstable();
    let row_bytes = s.columns * 4 * comps * steps.len();
    let band_rows = (WINDOW_BYTES / row_bytes.max(1)).max(2);
    let mut i = 0;
    while i < order.len() {
        let lo = order[i].0;
        let mut j = i;
        // A cell takes its row and the next.
        while j < order.len() && order[j].0 + 2 - lo <= band_rows {
            j += 1;
        }
        let hi = order[j - 1].0 + 1;
        // (first value index, values) for each step and component.
        let mut chunks: Vec<(usize, Vec<f32>)> = Vec::with_capacity(steps.len() * comps);
        for &step in steps {
            for comp in 0..comps {
                let start = ((step * comps + comp) * s.rows + lo) * s.columns;
                let mut buf = vec![0.0f32; (hi - lo + 1) * s.columns];
                s.read(start, &mut buf)?;
                chunks.push((start, buf));
            }
        }
        let mut missed = false;
        let mut get = |at: usize| match chunks
            .iter()
            .find(|(start, b)| at >= *start && at < start + b.len())
        {
            Some((start, b)) => b[at - start],
            None => {
                missed = true;
                f32::NAN
            }
        };
        for &(_, k) in &order[i..j] {
            let (idx, lat, lon) = pts[k];
            let v = sample_point(s, lat, lon, time_ms, &mut get);
            out[idx * comps..(idx + 1) * comps].copy_from_slice(&v[..comps]);
        }
        debug_assert!(!missed, "a sample fell outside the rows read");
        i = j;
    }
    Ok(())
}

/// One point of one field (inside its area): bilinear, linear in time.
/// `get` gives the value at an index of the field's stream.
fn sample_point(
    s: &Snap,
    lat: f64,
    lon: f64,
    time_ms: i64,
    get: &mut dyn FnMut(usize) -> f32,
) -> [f32; 2] {
    let nan = [f32::NAN, f32::NAN];
    let Some((t0, t1, wt)) = time_weights(&s.meta.valid_times_ms, time_ms) else {
        return nan;
    };
    let (r0, c0, fx, fy) = cell(s, lat, lon);
    let comps = s.comps();
    let angle = s.meta.quantity.is_angle();
    // (step, row, col, weight) of up to eight samples.
    let mut taps: Vec<(usize, usize, usize, f64)> = Vec::with_capacity(8);
    for (step, wst) in [(t0, 1.0 - wt), (t1, wt)] {
        if wst <= 0.0 {
            continue;
        }
        for (dr, wr) in [(0, 1.0 - fy), (1, fy)] {
            for (dc, wc) in [(0, 1.0 - fx), (1, fx)] {
                let w = wst * wr * wc;
                if w > 0.0 {
                    taps.push((step, r0 + dr, c0 + dc, w));
                }
            }
        }
    }
    let mut out = [f32::NAN; 2];
    for (comp, slot) in out.iter_mut().enumerate().take(comps) {
        let (mut sum, mut sin, mut cos, mut bad) = (0.0f64, 0.0f64, 0.0f64, false);
        for &(step, r, c, w) in &taps {
            let at = ((step * comps + comp) * s.rows + r) * s.columns + c;
            let v = get(at);
            if v.is_nan() {
                bad = true;
                break;
            }
            if angle {
                let rad = f64::from(v).to_radians();
                sin += w * rad.sin();
                cos += w * rad.cos();
            } else {
                sum += w * f64::from(v);
            }
        }
        *slot = if bad {
            f32::NAN
        } else if angle {
            if sin.abs() < 1e-9 && cos.abs() < 1e-9 {
                f32::NAN
            } else {
                // 0 to 360, never 360 itself (a tiny negative angle rounds
                // up to 360 as an f32).
                let d = sin.atan2(cos).to_degrees().rem_euclid(360.0) as f32;
                if d >= 360.0 { 0.0 } else { d }
            }
        } else {
            sum as f32
        };
    }
    // A vector with one part missing has no direction: both are missing.
    if comps == 2 && (out[0].is_nan() || out[1].is_nan()) {
        return nan;
    }
    out
}

/// The values of floats from bytes, for the engine's reply path.
pub fn floats(b: &[u8]) -> Result<Vec<f32>, HostError> {
    le_to_floats(b).ok_or_else(|| invalid("not a whole number of values"))
}
