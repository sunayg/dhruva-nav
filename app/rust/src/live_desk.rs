// SPDX-License-Identifier: GPL-3.0-or-later

//! What an open Dhruva does for let-in AI apps: it answers where the boat is,
//! how the alarms stand and what weather was downloaded, and queues the
//! proposals they leave as files. Nothing here saves, follows or approves
//! anything, and nothing here is on an alarm path: it reads the engine by
//! one call at a time and holds no engine lock between them.

pub(crate) mod plugins;
#[cfg(test)]
mod plugins_tests;

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Utc};
use dhruva_ai_tools::drafts_box::{
    DraftBox, DraftState, ENDED, EXPIRED, Proposal, Waiting, apps_with_drafts, remove_box,
};
use dhruva_ai_tools::engine_side;
use dhruva_ai_tools::gate::{AppGrant, Grants};
use dhruva_ai_tools::live::words::{
    ANCHOR_DRAGGING, ANCHOR_GPS_LOST, ANCHOR_NOT_ON_THIS_DEVICE, ANCHOR_OFF, ANCHOR_POOR_ACCURACY,
    ANCHOR_WATCHING, FOLLOWING, KNOWN_ALREADY, MOB, NO_ROOM, NO_SUCH_ROUTE, NOT_NOW, STARTING,
    TOO_MANY,
};
use dhruva_ai_tools::live::{AlarmsNow, Ask, BoatNow, DraftNow, FixNow, Live, No, RouteNow, Told};
use dhruva_ai_tools::vpn::apps_in;
use dhruva_engine::{
    ALREADY_KNOWN, AiDraft, AiDraftData, AiDraftEnd, AiDraftRefused, AnchorState, DraftEnd,
    DraftKind, Engine, FixSource, MobState, NavSnapshot, TOO_LARGE,
};
use dhruva_plugin_protocol::{
    LatLon as WireLatLon, MarkData, NamedRouteData, ProposedData, RoutePoint,
};
use uuid::Uuid;

/// The most often position and alarm state are read from the engine.
const SNAPSHOT_EVERY: Duration = Duration::from_millis(200);
/// How often the waiting files are looked through.
const OFFER_EVERY: Duration = Duration::from_secs(10);
/// A follow file is asked for over the socket as soon as it is made. One
/// older than this was left by a closed or closing Dhruva.
const FOLLOW_GRACE_S: i64 = 30;
/// How long the drafts of an app that is not in the list are left alone:
/// they may belong to another data folder.
const STRANGER_KEPT: Duration = Duration::from_secs(7 * 24 * 3600);
/// Ids of ended drafts remembered, and ends still to be written.
const ENDED_KEPT: usize = 2000;
const UNWRITTEN_KEPT: usize = 500;
/// As long as a source or a restore error may be in an answer.
const MAX_TEXT_CHARS: usize = 200;
/// Why a draft made before Dhruva was opened, and only offered just after it
/// is made, has ended.
const CLOSED: &str = "Dhruva was closed.";
const NICE: i32 = 10;
/// The most a window that stops answering spends writing how drafts ended.
const LOST_FLUSH: Duration = Duration::from_millis(100);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the proposals' side remembers. Held while drafts are queued, ended
/// or dropped, so that those never cross.
#[derive(Default)]
struct Book {
    /// (app, draft) of drafts that ended in this process: the engine forgets
    /// an id once its end is taken, and such a file is never offered again.
    ended: HashSet<(Uuid, Uuid)>,
    order: VecDeque<(Uuid, Uuid)>,
    /// Ends that could not be written to their files yet.
    unwritten: VecDeque<AiDraftEnd>,
    offered: Option<Instant>,
    /// The drafts' lock was held too long: nothing more is written in this
    /// round.
    stuck: bool,
    /// Drafts whose end could not be written, each logged once.
    logged: HashSet<Uuid>,
    /// When a follow draft was last put to the engine, which reads `core`.
    followed: Option<Instant>,
}

impl Book {
    fn ended(&mut self, app: Uuid, draft: Uuid) {
        if self.ended.insert((app, draft)) {
            self.order.push_back((app, draft));
        }
        if self.order.len() > ENDED_KEPT
            && let Some(old) = self.order.pop_front()
        {
            self.ended.remove(&old);
        }
    }
}

#[cfg(test)]
type Pause = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct LiveDesk {
    engine: Weak<Engine>,
    data_dir: PathBuf,
    own_dir: Option<PathBuf>,
    snapshot: Mutex<Option<(Instant, NavSnapshot)>>,
    /// Times the engine's state was read.
    reads: AtomicUsize,
    book: Mutex<Book>,
    /// The plugin runs apps started. A leaf lock.
    runs: Mutex<plugins::Runs>,
    /// The number an app is told for the engine's run 0.
    run_base: u64,
    /// This window stopped answering: it shows no AI draft until it answers
    /// again.
    lost: AtomicBool,
    /// Drafts made before this were made while Dhruva was not open here.
    started: DateTime<Utc>,
    /// Its drafts are still to be dropped.
    drop_due: AtomicBool,
    /// A thread is checking drafts.
    checking: Arc<AtomicBool>,
    /// Drafts a person said yes to in this window.
    approving: Mutex<HashSet<Uuid>>,
    /// Checker threads started.
    #[cfg(test)]
    checkers: AtomicUsize,
    shut: Arc<AtomicBool>,
    /// Called when the list has no app left in it.
    on_empty: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Test hook: holds the checker and a worker.
    #[cfg(test)]
    pause: Mutex<Option<Pause>>,
}

impl LiveDesk {
    pub(crate) fn new(
        engine: Weak<Engine>,
        data_dir: &Path,
        own_dir: Option<PathBuf>,
    ) -> Arc<LiveDesk> {
        Arc::new(LiveDesk {
            engine,
            data_dir: data_dir.to_path_buf(),
            own_dir,
            snapshot: Mutex::default(),
            reads: AtomicUsize::new(0),
            book: Mutex::default(),
            runs: Mutex::default(),
            run_base: dhruva_ai_tools::engine_side::run_base(),
            lost: AtomicBool::new(false),
            started: Utc::now(),
            drop_due: AtomicBool::new(false),
            checking: Arc::default(),
            approving: Mutex::default(),
            #[cfg(test)]
            checkers: AtomicUsize::new(0),
            shut: Arc::default(),
            on_empty: OnceLock::new(),
            #[cfg(test)]
            pause: Mutex::default(),
        })
    }

    pub(crate) fn when_empty(&self, then: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_empty.set(Box::new(then));
    }

    /// Dhruva is closing: the checker takes no further draft.
    pub(crate) fn shut(&self) {
        self.shut.store(true, Ordering::SeqCst);
    }

    /// Drop the drafts the list no longer allows, and write how drafts ended.
    pub(crate) fn flush(&self) {
        self.settle(&mut lock(&self.book), None);
    }

    /// The last [`LiveDesk::flush`], done or given up within `limit`. An end
    /// that is not written is lost with this process; an approved draft keeps
    /// its mark and is not offered again.
    pub(crate) fn close_flush(&self, limit: Duration) {
        let until = Instant::now() + limit;
        loop {
            let mut book = match self.book.try_lock() {
                Ok(book) => book,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(TryLockError::WouldBlock) => return,
            };
            self.settle(&mut book, Some(until));
            return;
        }
    }

    /// A person said yes to the draft `id` of `app`, which is applied next.
    /// True if this call made the mark: only then may its caller take it back.
    pub(crate) fn approving(&self, app: Uuid, id: Uuid) -> bool {
        if !lock(&self.approving).insert(id) {
            return false;
        }
        if let Some(own) = &self.own_dir
            && let Err(e) = DraftBox::at(own, app).mark_approving(id)
        {
            eprintln!("dhruva: AI draft {id} is not marked as being approved: {e}");
        }
        true
    }

    /// Whether the file of the follow draft `id` of `app` still waits. One
    /// that does not was taken back.
    pub(crate) fn follow_waits(&self, app: Uuid, id: Uuid) -> bool {
        self.own_dir
            .as_deref()
            .is_none_or(|own| DraftBox::at(own, app).is_waiting(id))
    }

    /// The approve failed.
    pub(crate) fn not_approved(&self, app: Uuid, id: Uuid) {
        if let Some(own) = &self.own_dir
            && let Err(e) = DraftBox::at(own, app).unmark_approving(id)
        {
            eprintln!("dhruva: the approving mark of AI draft {id} stays: {e}");
        }
        lock(&self.approving).remove(&id);
    }

    /// The app `app` was removed from the list: its drafts and files go.
    pub(crate) fn drop_app(&self, app: Uuid) {
        let mut book = lock(&self.book);
        self.settle(&mut book, None);
        // The lock was just waited for in vain: once is enough. The files
        // of an app that is not listed are cleared away later.
        if book.stuck {
            eprintln!("dhruva: drafts of a removed AI app stay for now");
            return;
        }
        if let Some(own) = &self.own_dir
            && let Err(e) = remove_box(own, app)
        {
            eprintln!("dhruva: drafts of a removed AI app stay: {e}");
        }
    }

    /// Who is in now, or `None` when the list can't be read.
    fn apps(&self) -> Option<Vec<AppGrant>> {
        apps_in(&self.data_dir).ok()
    }

    /// `until`: when closing, give up on a busy lock then.
    fn settle(&self, book: &mut Book, until: Option<Instant>) -> Option<Vec<AppGrant>> {
        let engine = self.engine.upgrade()?;
        let apps = self.apps();
        // The plugins' facts, read once for drafts and runs. Only needed
        // while a plugin is switched on.
        let switched = apps.iter().flatten().any(|a| !a.plugins.is_empty());
        let facts = if switched {
            engine.assist_plugins()
        } else {
            Vec::new()
        };
        // An unreadable list allows nothing, and no file is touched for it.
        engine.settle_ai_drafts(&|app, kind, plugin| {
            apps.iter().flatten().any(|a| {
                a.id == app
                    && (kind != DraftKind::StartRoute || a.allow.routes)
                    && (kind != DraftKind::PluginRun || Self::keeps_download(a, plugin, &facts))
            })
        });
        self.settle_runs(&engine, apps.as_deref(), &facts);
        // A follow that was taken back (its server got no answer in time).
        if let Some(own) = &self.own_dir {
            engine.drop_ai_follows(&|app, draft| !DraftBox::at(own, app).is_waiting(draft));
        }
        for end in engine.take_ai_ends() {
            book.ended(end.app, end.draft);
            if book.unwritten.len() == UNWRITTEN_KEPT {
                book.unwritten.pop_front();
            }
            book.unwritten.push_back(end);
        }
        if let Some(own) = &self.own_dir {
            book.stuck = false;
            let Book {
                unwritten,
                stuck,
                logged,
                ..
            } = book;
            unwritten.retain(|end| {
                // One busy lock is enough for a round, and a close has no
                // time left after `until`.
                if *stuck || until.is_some_and(|u| Instant::now() >= u) {
                    return true;
                }
                let state = match end.end {
                    DraftEnd::Approved => DraftState::Approved,
                    DraftEnd::Dismissed => DraftState::Dismissed,
                    DraftEnd::Expired => DraftState::Expired,
                    DraftEnd::RouteChanged => DraftState::RouteChanged,
                    DraftEnd::RouteStarted => DraftState::RouteStarted,
                };
                let files = DraftBox::at(own, end.app);
                let written = match until {
                    Some(until) => files.end_by(end.draft, state, &end.saved, None, until),
                    None => files.end(end.draft, state, &end.saved, None),
                };
                match written {
                    Ok(()) => false,
                    // The app's folder is gone with the app.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => false,
                    Err(e) => {
                        *stuck = e.kind() == io::ErrorKind::WouldBlock;
                        if logged.len() == UNWRITTEN_KEPT {
                            logged.clear();
                        }
                        if logged.insert(end.draft) {
                            eprintln!(
                                "dhruva: how AI draft {} ended is not written: {e}",
                                end.draft
                            );
                        }
                        true
                    }
                }
            });
        }
        apps
    }

    /// Queue what the waiting files of the listed apps propose.
    fn offer_all(&self, apps: &[AppGrant]) {
        let Some(own) = &self.own_dir else { return };
        let boxed = apps_with_drafts(own);
        for app in &boxed {
            if self.shut.load(Ordering::SeqCst) {
                return;
            }
            if !apps.iter().any(|a| a.id == *app) {
                // A switched-off app is still listed, and keeps its files.
                // Only a list that was read can say an app is gone.
                let unlisted = Grants::at(&self.data_dir)
                    .list()
                    .is_ok_and(|list| !list.iter().any(|a| a.id == *app));
                if unlisted
                    && unused_since(&own.join("drafts").join(app.to_string()), STRANGER_KEPT)
                {
                    let _ = remove_box(own, *app);
                }
                continue;
            }
            // One app at a time, so that a question does not wait for all.
            let mut book = lock(&self.book);
            if self.lost.load(Ordering::SeqCst) || book.stuck {
                return;
            }
            // The list again: the app may be gone by now.
            let Some(grant) = self.apps().into_iter().flatten().find(|a| a.id == *app) else {
                continue;
            };
            for id in DraftBox::at(own, *app).waiting() {
                if book.stuck || self.shut.load(Ordering::SeqCst) {
                    return;
                }
                // A refusal is written to the file; the rest wait.
                let _ = self.offer(&mut book, &grant, id, false, None);
            }
        }
    }

    /// Queue the draft `id` of `app`, or say why not. `asked`: the MCP server
    /// asked for it over the socket, just after making it. `plugin_asked`:
    /// what a download's plugin asks the person, from
    /// [`LiveDesk::ask_the_plugin`].
    fn offer(
        &self,
        book: &mut Book,
        app: &AppGrant,
        id: Uuid,
        asked: bool,
        plugin_asked: Option<plugins::Asked>,
    ) -> Result<DraftNow, No> {
        let refused = |why: &str| No::Refused(why.to_string());
        if book.ended.contains(&(app.id, id)) {
            return Err(refused(ENDED));
        }
        if self.lost.load(Ordering::SeqCst) {
            return Err(No::Failed);
        }
        let engine = self.engine.upgrade().ok_or(No::Failed)?;
        if let Some(d) = engine.draft(id) {
            if d.source.ai() != Some(app.id) {
                return Err(No::Failed);
            }
            let d = dhruva_engine::DraftSummary::from(&d);
            return Ok(draft_now(&d));
        }
        let own = self.own_dir.as_deref().ok_or(No::Failed)?;
        let files = DraftBox::at(own, app.id);
        // Marked and not by this window: Dhruva stopped while approving it.
        if let Some(why) = files.cant_tell(id) {
            if !lock(&self.approving).contains(&id) {
                end(book, &files, app, id, DraftState::CantTell, why);
            }
            return Err(refused(why));
        }
        let waiting = match files.read(id, &app.key_sha256, Utc::now()) {
            Ok(waiting) => waiting,
            Err(why) => {
                // One that has ended has its end already. And not one that
                // was taken back a moment ago.
                if !asked && why != ENDED && files.waiting().contains(&id) {
                    let state = if why == EXPIRED {
                        DraftState::Expired
                    } else {
                        DraftState::Refused
                    };
                    let asked_for = files.made_to_be_asked(id, &app.key_sha256, Utc::now());
                    let said = if asked_for.is_some_and(|made| made < self.started) {
                        CLOSED
                    } else {
                        &why
                    };
                    end(book, &files, app, id, state, said);
                }
                return Err(No::Refused(why));
            }
        };
        // A route's name is for an app let at routes.
        if let Proposal::Follow { route } = &waiting.proposal
            && app.allow.routes
            && let Ok(route) = engine.get_route(*route)
            && let Err(e) = files.name_route(id, &route.name)
        {
            eprintln!("dhruva: AI draft {id} keeps no route name: {e}");
        }
        let follow = matches!(waiting.proposal, Proposal::Follow { .. });
        let download = match &waiting.proposal {
            Proposal::PluginRun { plugin, .. } => Some(plugin.clone()),
            _ => None,
        };
        // These two are only offered just after they were asked for.
        if (follow || download.is_some()) && !asked {
            if (Utc::now() - waiting.made).num_seconds() >= FOLLOW_GRACE_S {
                let why = if waiting.made < self.started {
                    CLOSED
                } else {
                    EXPIRED
                };
                end(book, &files, app, id, DraftState::Expired, why);
            }
            return Err(refused(EXPIRED));
        }
        if follow {
            if !app.allow.routes {
                return Err(No::NotAllowed);
            }
            if book.followed.is_some_and(|t| t.elapsed() < SNAPSHOT_EVERY) {
                return Err(No::Busy);
            }
            book.followed = Some(Instant::now());
        }
        let mut line = None;
        if let Some(plugin) = &download {
            // The line is for exactly what runs: not for a file that changed
            // since the plugin was asked.
            let asked = plugin_asked.filter(|a| a.proposal == waiting.proposal);
            line = Some(asked.ok_or(No::Busy)?.line);
            self.may_queue(app.id, plugin)?;
        }
        match engine.add_ai_draft(&ai_draft(app, waiting, line)) {
            Ok(d) => Ok(draft_now(&d)),
            Err(why) => Err(match why {
                // Which of the two it is, is the boat's doing.
                AiDraftRefused::Following | AiDraftRefused::Mob if !app.allow.position => {
                    refused(NOT_NOW)
                }
                AiDraftRefused::TooMany => refused(TOO_MANY),
                AiDraftRefused::NotReady => refused(STARTING),
                AiDraftRefused::Following => refused(FOLLOWING),
                AiDraftRefused::Mob => refused(MOB),
                AiDraftRefused::NoSuchRoute => refused(NO_SUCH_ROUTE),
                AiDraftRefused::Plugin(why) => No::Refused(why),
                AiDraftRefused::Expired => {
                    end(book, &files, app, id, DraftState::Expired, EXPIRED);
                    refused(EXPIRED)
                }
                AiDraftRefused::Bad(why) => {
                    // Not the file's fault: it waits. A follow file is taken
                    // back by the server.
                    let kept = follow || download.is_some();
                    if !kept && why != ALREADY_KNOWN && why != TOO_LARGE {
                        end(book, &files, app, id, DraftState::Refused, &why);
                    }
                    No::Refused(engine_reason(&why))
                }
            }),
        }
    }

    /// Drop the AI drafts of a window that stopped answering. Never waits
    /// for the book: busy, it is left to the next round.
    fn drop_drafts(&self) {
        let mut book = match self.book.try_lock() {
            Ok(book) => book,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        if !self.drop_due.load(Ordering::SeqCst) {
            return;
        }
        // How drafts ended first: dropping these records no end.
        self.settle(&mut book, Some(Instant::now() + LOST_FLUSH));
        if let Some(engine) = self.engine.upgrade() {
            engine.settle_ai_drafts(&|_, _, _| false);
        }
        // They are offered again as soon as this window answers.
        book.offered = None;
        self.drop_due.store(false, Ordering::SeqCst);
    }

    /// Position and alarm state, read at most five times a second.
    fn snapshot(&self) -> Result<NavSnapshot, No> {
        let mut last = lock(&self.snapshot);
        if let Some((at, snapshot)) = &*last
            && at.elapsed() < SNAPSHOT_EVERY
        {
            return Ok(snapshot.clone());
        }
        let snapshot = self.engine.upgrade().ok_or(No::Failed)?.nav_snapshot();
        self.reads.fetch_add(1, Ordering::SeqCst);
        *last = Some((Instant::now(), snapshot.clone()));
        Ok(snapshot)
    }

    /// Check the AI drafts that need it, on a thread of its own: a long route
    /// takes up to 30 seconds. Closing does not wait for it.
    fn wake_checker(&self) {
        /// Says the checker has ended, also if it panics.
        struct Checking(Arc<AtomicBool>);
        impl Drop for Checking {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }

        let due = self
            .engine
            .upgrade()
            .is_some_and(|e| e.ai_draft_check_due());
        if !due || self.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        let checking = Checking(self.checking.clone());
        let (engine, shut) = (self.engine.clone(), self.shut.clone());
        #[cfg(test)]
        self.checkers.fetch_add(1, Ordering::SeqCst);
        #[cfg(test)]
        let pause = lock(&self.pause).clone();
        // If it does not start, the closure is dropped, and `checking` with it.
        let _ = thread::Builder::new()
            .name("ai-check".to_string())
            .spawn(move || {
                let _checking = checking;
                // On Linux this is the calling thread alone.
                let _ = rustix::process::setpriority_process(None, NICE);
                #[cfg(test)]
                if let Some(pause) = pause {
                    // The engine stays up while a check is held.
                    let _held = engine.upgrade();
                    pause();
                }
                let closing = || shut.load(Ordering::SeqCst);
                while !closing()
                    && engine
                        .upgrade()
                        .is_some_and(|e| e.check_ai_draft_unless(&closing))
                {}
            });
    }

    #[cfg(test)]
    pub(crate) fn set_pause(&self, pause: Pause) {
        *lock(&self.pause) = Some(pause);
    }

    #[cfg(test)]
    pub(crate) fn offer_again(&self) {
        lock(&self.book).offered = None;
    }
}

impl Live for LiveDesk {
    fn answer(&self, app: &AppGrant, ask: Ask, until: Instant) -> Result<Told, No> {
        #[cfg(test)]
        {
            let pause = lock(&self.pause).clone();
            if let Some(pause) = pause {
                pause();
            }
        }
        let allowed = match &ask {
            Ask::Boat | Ask::Alarms => app.allow.position,
            Ask::Weather(_) => true,
            // A follow draft needs routes: seen once its file is read.
            Ask::Draft { .. } => true,
            // Each plugin needs what it may remember: seen for each.
            Ask::Plugins
            | Ask::PluginOne { .. }
            | Ask::PluginTool { .. }
            | Ask::PluginRun { .. }
            | Ask::PluginResult { .. } => true,
        };
        if !allowed {
            return Err(No::NotAllowed);
        }
        match ask {
            Ask::Boat => Ok(Told::Boat(boat_now(&self.snapshot()?, app.allow.routes))),
            Ask::Alarms => Ok(Told::Alarms(alarms_now(&self.snapshot()?))),
            Ask::Weather(asks) => {
                let engine = self.engine.upgrade().ok_or(No::Failed)?;
                engine_side::weather(&engine, &asks, until)
            }
            Ask::Plugins => self.plugin_list(app.id),
            Ask::PluginOne { plugin } => self.plugin_one(app.id, &plugin),
            Ask::PluginTool { plugin, tool } => self.plugin_tool(app.id, &plugin, &tool),
            Ask::PluginRun { plugin, tool, args } => self.plugin_run(app.id, &plugin, &tool, &args),
            Ask::PluginResult { run } => self.plugin_result(app.id, run),
            Ask::Draft { id } => {
                let asked = self.ask_the_plugin(app, id, until)?;
                let told = {
                    let mut book = lock(&self.book);
                    // The wait may have been long: the server has gone, or
                    // the app is no longer in the list.
                    if Instant::now() >= until {
                        return Err(No::Busy);
                    }
                    let app = self.apps().into_iter().flatten().find(|a| a.id == app.id);
                    let app = app.ok_or(No::NotAllowed)?;
                    self.offer(&mut book, &app, id, true, asked)
                };
                self.wake_checker();
                told.map(Told::Draft)
            }
        }
    }

    fn holding(&self, holds: bool) {
        self.lost.store(!holds, Ordering::SeqCst);
        self.drop_due.store(!holds, Ordering::SeqCst);
        if !holds {
            self.drop_drafts();
        }
    }

    fn while_lost(&self) {
        if self.drop_due.load(Ordering::SeqCst) {
            self.drop_drafts();
        }
    }

    fn mind(&self) {
        let (apps, due) = {
            let mut book = lock(&self.book);
            if self.lost.load(Ordering::SeqCst) {
                return;
            }
            let apps = self.settle(&mut book, None);
            let due = book.offered.is_none_or(|t| t.elapsed() >= OFFER_EVERY);
            if due && apps.is_some() {
                book.offered = Some(Instant::now());
            }
            (apps, due)
        };
        let Some(apps) = apps else { return };
        if due {
            self.offer_all(&apps);
        }
        self.wake_checker();
        if apps.is_empty()
            && let Some(empty) = self.on_empty.get()
        {
            empty();
        }
    }
}

/// Why the engine did not take a draft, as a sentence for the app.
fn engine_reason(why: &str) -> String {
    match why {
        ALREADY_KNOWN => KNOWN_ALREADY.to_string(),
        TOO_LARGE => NO_ROOM.to_string(),
        why => format!("Dhruva could not take it: {why}."),
    }
}

/// Say in its file, and remember, how a draft that was not queued ended.
fn end(book: &mut Book, files: &DraftBox, app: &AppGrant, id: Uuid, state: DraftState, why: &str) {
    if state == DraftState::Refused {
        eprintln!("dhruva: AI draft {id} of {:?} refused: {why}", app.name);
    }
    book.ended(app.id, id);
    if let Err(e) = files.end(id, state, &[], Some(why)) {
        book.stuck |= e.kind() == io::ErrorKind::WouldBlock;
        eprintln!("dhruva: how AI draft {id} ended is not written: {e}");
    }
}

/// Nothing in `folder`, nor the folder, was changed for `long`.
fn unused_since(folder: &Path, long: Duration) -> bool {
    let changed = |path: &Path| fs::symlink_metadata(path).and_then(|m| m.modified());
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    let mut newest = changed(folder).ok();
    for entry in entries {
        let Some(at) = entry.ok().and_then(|e| changed(&e.path()).ok()) else {
            return false;
        };
        newest = newest.max(Some(at));
    }
    newest
        .and_then(|at| SystemTime::now().duration_since(at).ok())
        .is_some_and(|age| age > long)
}

fn ai_draft(app: &AppGrant, w: Waiting, asks: Option<String>) -> AiDraft {
    let wire = |lat_deg, lon_deg| WireLatLon { lat_deg, lon_deg };
    let what = match w.proposal {
        Proposal::Route { name, points } => {
            AiDraftData::New(ProposedData::NewNamedRoute(NamedRouteData {
                name,
                points: points
                    .into_iter()
                    .map(|p| RoutePoint {
                        at: wire(p.lat_deg, p.lon_deg),
                        name: p.name,
                        note: None,
                        eta_ms: None,
                    })
                    .collect(),
            }))
        }
        Proposal::Marks { marks } => AiDraftData::New(ProposedData::NewMarks(
            marks
                .into_iter()
                .map(|p| MarkData {
                    id: String::new(),
                    name: p.name.unwrap_or_default(),
                    at: wire(p.lat_deg, p.lon_deg),
                })
                .collect(),
        )),
        Proposal::Follow { route } => AiDraftData::StartRoute(route),
        Proposal::PluginRun { plugin, tool, args } => AiDraftData::PluginRun {
            plugin,
            tool,
            args: args.to_string(),
            asks: asks.unwrap_or_default(),
        },
    };
    AiDraft {
        id: w.id,
        app: app.id,
        app_name: app.name.clone(),
        made: w.made,
        what,
        note: w.note,
    }
}

fn draft_now(d: &dhruva_engine::DraftSummary) -> DraftNow {
    DraftNow {
        summary: d.summary.clone(),
        warning: d.warning(),
    }
}

/// `names`: the app may use routes.
fn boat_now(s: &NavSnapshot, names: bool) -> BoatNow {
    let fix = s.fix.as_ref().zip(s.fix_age_s).map(|(f, age_s)| FixNow {
        lat_deg: f.pos.lat,
        lon_deg: f.pos.lon,
        age_s,
        accuracy_m: f.accuracy_m,
        sog_kn: s.shown.sog_kn,
        cog_deg: s.shown.cog_deg,
    });
    let route = s.following.as_ref().map(|r| {
        let next = r.status.as_ref().filter(|status| !status.finished);
        RouteNow {
            name: names.then(|| r.name.clone()),
            next_name: next.filter(|_| names).map(|n| n.next_name.clone()),
            // Counted from 1, as a person counts.
            next_point: next.map(|n| n.next_index + 1),
            points: r.points,
            to_next_nm: next.map(|n| n.dtw_nm),
            bearing_deg: next.map(|n| n.btw_deg),
            off_track_nm: next.map(|n| n.xte_nm),
            arrive_ms: next.and_then(|n| n.eta).map(|t| t.timestamp_millis()),
            finished: r.status.as_ref().is_some_and(|status| status.finished),
        }
    });
    BoatNow {
        simulator: from_simulator(s),
        fix,
        route,
    }
}

fn from_simulator(s: &NavSnapshot) -> bool {
    s.fix
        .as_ref()
        .is_some_and(|f| f.source == FixSource::Simulator)
}

/// MOB positions are not given.
fn alarms_now(s: &NavSnapshot) -> AlarmsNow {
    let (anchor, anchor_alarm, anchor_distance_m) = match &s.anchor {
        AnchorState::Disarmed => (ANCHOR_OFF, false, None),
        AnchorState::Watching { distance_m, .. } => (ANCHOR_WATCHING, false, Some(*distance_m)),
        AnchorState::Dragging { distance_m } => (ANCHOR_DRAGGING, true, Some(*distance_m)),
        AnchorState::GpsLost { .. } => (ANCHOR_GPS_LOST, true, None),
        AnchorState::PoorAccuracy { .. } => (ANCHOR_POOR_ACCURACY, true, None),
        AnchorState::NotOnThisDevice => (ANCHOR_NOT_ON_THIS_DEVICE, true, None),
    };
    let (mob, mob_sounding, mob_elapsed_s) = match &s.mob {
        MobState::Inactive => (false, false, None),
        MobState::Active(a) => (true, a.sounding, Some(a.elapsed_s)),
    };
    let problems = [&s.anchor_error, &s.mob_error]
        .into_iter()
        .flatten()
        .map(|p| short(p))
        .collect();
    AlarmsNow {
        known: s.safety_open,
        simulator: from_simulator(s),
        anchor: anchor.to_string(),
        anchor_alarm,
        anchor_distance_m,
        anchor_radius_m: s.anchor_config.map(|c| c.radius_m),
        mob,
        mob_sounding,
        mob_elapsed_s,
        problems,
    }
}

fn short(text: &str) -> String {
    text.chars().take(MAX_TEXT_CHARS).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};

    use chrono::{TimeDelta, Utc};
    use dhruva_ai_tools::drafts_box::{BoxPoint, DraftBox, DraftState, Proposal};
    use dhruva_ai_tools::gate::{Allow, AppGrant, AppKey, Grants};
    use dhruva_ai_tools::live::{Ask, Live, No, Reached, Told, WeatherAsk, ask_dhruva};
    use dhruva_ai_tools::vpn::{Switch, save_switch};
    use dhruva_core::LatLon;
    use dhruva_engine::plugins::forecast::ForecastValue;
    use dhruva_engine::{
        AnchorState, DraftCheck, DraftKind, Engine, EngineConfig, EngineEvent, FixSource, MobState,
        PositionFix, Route, SimConfig, Waypoint,
    };
    use dhruva_plugin_protocol::{Bbox, FieldLevel, FieldMeta, FieldQuantity, Grid};
    use tempfile::TempDir;
    use uuid::Uuid;

    use dhruva_ai_tools::engine_side::weather_value;

    use super::LiveDesk;

    pub(crate) const ALL: Allow = Allow {
        routes: true,
        position: true,
    };
    const NONE: Allow = Allow {
        routes: false,
        position: false,
    };
    pub(crate) const WAIT: Duration = Duration::from_secs(20);

    pub(crate) fn key(n: u8) -> AppKey {
        AppKey::from_bytes([n; 32])
    }

    pub(crate) fn open_engine(dir: &Path) -> Arc<Engine> {
        let mut cfg = EngineConfig::new(dir.to_path_buf(), vec![]);
        cfg.no_tides = true;
        let e = Arc::new(Engine::open(cfg).unwrap());
        assert!(e.wait_for_data_open(WAIT));
        e
    }

    pub(crate) struct Rig {
        pub dir: TempDir,
        pub engine: Arc<Engine>,
        pub desk: Arc<LiveDesk>,
    }

    impl Rig {
        pub(crate) fn new() -> Rig {
            let dir = TempDir::new().unwrap();
            let engine = open_engine(&dir.path().join("engine"));
            let desk = LiveDesk::new(
                Arc::downgrade(&engine),
                &dir.path().join("data"),
                Some(dir.path().join("own")),
            );
            Rig { dir, engine, desk }
        }

        pub(crate) fn data(&self) -> PathBuf {
            self.dir.path().join("data")
        }

        pub(crate) fn own(&self) -> PathBuf {
            self.dir.path().join("own")
        }

        pub(crate) fn app(&self, n: u8, allow: Allow) -> AppGrant {
            Grants::at(&self.data())
                .add(&format!("App {n}"), &key(n).sha256(), allow)
                .unwrap()
        }

        /// A proposal left by the MCP server `ago` before now.
        pub(crate) fn put(&self, app: &AppGrant, p: &Proposal, ago: TimeDelta) -> Uuid {
            DraftBox::at(&self.own(), app.id)
                .put(&app.key_sha256, p, None, Utc::now() - ago)
                .unwrap()
        }

        fn queued(&self) -> Vec<Uuid> {
            self.engine.draft_summaries().iter().map(|d| d.id).collect()
        }

        /// How the draft `id` of `app` stands in its files.
        fn state(&self, app: &AppGrant, id: Uuid) -> DraftState {
            DraftBox::at(&self.own(), app.id)
                .lines(&app.key_sha256, Utc::now())
                .into_iter()
                .find(|l| l.id == id)
                .unwrap()
                .state
        }

        fn answer(&self, app: &AppGrant, ask: Ask) -> Result<Told, No> {
            self.desk.answer(app, ask, Instant::now() + WAIT)
        }
    }

    pub(crate) fn point(lat_deg: f64, lon_deg: f64) -> BoxPoint {
        BoxPoint {
            lat_deg,
            lon_deg,
            name: None,
        }
    }

    pub(crate) fn route(name: &str) -> Proposal {
        Proposal::Route {
            name: name.to_string(),
            points: vec![point(15.4, 73.7), point(15.5, 73.7)],
        }
    }

    fn marks() -> Proposal {
        Proposal::Marks {
            marks: vec![point(15.4, 73.7)],
        }
    }

    fn saved_route(e: &Engine) -> Route {
        let waypoint = |name: &str, lat| Waypoint {
            id: Uuid::new_v4(),
            name: name.to_string(),
            pos: LatLon { lat, lon: 73.8 },
            sym: None,
            note: None,
            created: None,
            eta: None,
        };
        let r = Route {
            id: Uuid::new_v4(),
            name: "Harbour Bay".to_string(),
            points: vec![waypoint("Start", 15.41), waypoint("Bay", 15.5)],
        };
        e.save_route(&r).unwrap();
        r
    }

    /// Publish an hourly wind (or other two-part) field over India's west
    /// coast, 48 hours from `from_ms`.
    pub(crate) fn publish_wind(e: &Engine, source: &str, from_ms: i64) {
        publish(e, source, FieldQuantity::WindMps, from_ms);
    }

    pub(crate) fn publish(e: &Engine, source: &str, quantity: FieldQuantity, from_ms: i64) {
        let grid = || Grid {
            area: Bbox {
                south_deg: 10.0,
                west_deg: 70.0,
                north_deg: 20.0,
                east_deg: 80.0,
            },
            columns: 3,
            rows: 3,
            values: vec![2.0; 9 * quantity.components()],
        };
        let meta = FieldMeta {
            dataset: format!("{source}-{quantity:?}").replace(' ', "-"),
            quantity,
            level: FieldLevel::Surface,
            part: 0,
            run_time_ms: from_ms,
            valid_times_ms: (0..48).map(|h| from_ms + h * 3_600_000).collect(),
            source: source.into(),
        };
        e.plugin_fields()
            .expect("the engine has a plugin system")
            .publish("org.test", meta, (0..48).map(|_| grid()).collect())
            .unwrap();
    }

    fn fix(lat: f64, lon: f64) -> PositionFix {
        PositionFix {
            pos: LatLon { lat, lon },
            sog_kn: Some(4.0),
            cog_deg: Some(90.0),
            accuracy_m: Some(5.0),
            time: Utc::now(),
            source: FixSource::Device,
        }
    }

    #[test]
    fn position_and_alarms_need_position_and_follow_needs_routes() {
        let r = Rig::new();
        let off = r.app(1, NONE);
        assert_eq!(r.answer(&off, Ask::Boat), Err(No::NotAllowed));
        assert_eq!(r.answer(&off, Ask::Alarms), Err(No::NotAllowed));
        // A new route needs nothing.
        let new = r.put(&off, &route("New"), TimeDelta::zero());
        let told = r.answer(&off, Ask::Draft { id: new });
        assert!(
            matches!(&told, Ok(Told::Draft(d)) if d.summary.starts_with("New route")),
            "{told:?}"
        );

        let saved = saved_route(&r.engine);
        let follow = Proposal::Follow { route: saved.id };
        let id = r.put(&off, &follow, TimeDelta::zero());
        assert_eq!(r.answer(&off, Ask::Draft { id }), Err(No::NotAllowed));
        assert_eq!(r.queued(), [new]);
        // Its files are not told the route's name either.
        let lines = DraftBox::at(&r.own(), off.id).lines(&off.key_sha256, Utc::now());
        let line = lines.iter().find(|l| l.id == id).unwrap();
        assert_eq!(line.what, "Follow a saved route");

        let on = r.app(2, ALL);
        assert!(matches!(r.answer(&on, Ask::Boat), Ok(Told::Boat(_))));
        let told = r.answer(&on, Ask::Alarms);
        assert!(
            matches!(&told, Ok(Told::Alarms(a)) if a.known && a.anchor == "off" && !a.mob),
            "{told:?}"
        );
        let id = r.put(&on, &follow, TimeDelta::zero());
        let told = r.answer(&on, Ask::Draft { id });
        assert!(
            matches!(&told, Ok(Told::Draft(d)) if d.summary.starts_with("Start following")),
            "{told:?}"
        );
        // Asked again, it is the same draft.
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(r.answer(&on, Ask::Draft { id }), told);
        assert_eq!(r.queued().len(), 2);

        // While a route is followed none is queued.
        r.engine.activate_route(saved.id).unwrap();
        let other = r.app(3, ALL);
        let id = r.put(&other, &follow, TimeDelta::zero());
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(
            r.answer(&other, Ask::Draft { id }),
            Err(No::Refused(
                "A route is being followed. A person must stop it first.".into()
            ))
        );
    }

    #[test]
    fn without_position_a_refused_follow_tells_of_no_mob_and_no_route() {
        for mob in [true, false] {
            let r = Rig::new();
            let routes_only = r.app(
                1,
                Allow {
                    routes: true,
                    position: false,
                },
            );
            let saved = saved_route(&r.engine);
            if mob {
                r.engine.push_fix(fix(15.4, 73.8));
                assert!(matches!(r.engine.mark_mob(), MobState::Active(_)));
            } else {
                r.engine.activate_route(saved.id).unwrap();
            }
            let follow = Proposal::Follow { route: saved.id };
            let id = r.put(&routes_only, &follow, TimeDelta::zero());
            assert_eq!(
                r.answer(&routes_only, Ask::Draft { id }),
                Err(No::Refused(
                    "Dhruva can't take this proposal now. Look at Dhruva.".into()
                )),
                "mob: {mob}"
            );
            assert!(r.queued().is_empty());
        }
    }

    #[test]
    fn alarms_say_when_the_position_comes_from_the_simulator() {
        let r = Rig::new();
        let app = r.app(1, ALL);
        r.engine.set_simulator(Some(SimConfig {
            start: LatLon {
                lat: 15.4,
                lon: 73.8,
            },
            sog_kn: 5.0,
            cog_deg: 0.0,
        }));
        let start = Instant::now();
        loop {
            match r.answer(&app, Ask::Alarms) {
                Ok(Told::Alarms(a)) if a.simulator => break,
                other => assert!(start.elapsed() < WAIT, "{other:?}"),
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn names_are_left_out_without_routes() {
        let r = Rig::new();
        let saved = saved_route(&r.engine);
        r.engine.activate_route(saved.id).unwrap();
        r.engine.push_fix(fix(15.4, 73.8));
        let without = r.app(
            1,
            Allow {
                routes: false,
                position: true,
            },
        );
        let with = r.app(2, ALL);
        let boat = |app| match r.answer(app, Ask::Boat) {
            Ok(Told::Boat(b)) => b,
            other => panic!("{other:?}"),
        };
        let b = boat(&without);
        let f = b.fix.unwrap();
        assert_eq!(
            (f.lat_deg, f.lon_deg, f.accuracy_m),
            (15.4, 73.8, Some(5.0))
        );
        assert!(f.age_s < 5 && !b.simulator);
        let route = b.route.unwrap();
        assert_eq!((route.name, route.next_name), (None, None));
        assert_eq!((route.points, route.next_point), (2, Some(1)));
        assert!(route.to_next_nm.is_some() && route.bearing_deg.is_some());
        let route = boat(&with).route.unwrap();
        assert_eq!(route.name.as_deref(), Some("Harbour Bay"));
        assert_eq!(route.next_name.as_deref(), Some("Start"));
    }

    #[test]
    fn many_calls_read_core_five_times_a_second_at_most() {
        let r = Rig::new();
        let app = r.app(1, ALL);
        let start = Instant::now();
        let mut calls = 0;
        while start.elapsed() < Duration::from_secs(1) {
            assert!(r.answer(&app, Ask::Alarms).is_ok());
            calls += 1;
        }
        let most = start.elapsed().as_millis() as usize / 200 + 1;
        let reads = r.desk.reads.load(Ordering::SeqCst);
        assert!(
            calls > 100 && reads <= most,
            "{reads} reads for {calls} calls"
        );
    }

    #[test]
    fn a_draft_made_while_closed_shows_after_opening_and_keeps_its_time() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &route("Made earlier"), TimeDelta::hours(1));
        r.desk.mind();
        let d = r.engine.draft_summaries();
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].id, d[0].source_name.as_str()), (id, "App 1"));
        let age = Utc::now().timestamp_millis() - d[0].created_ms;
        assert!((3_590_000..3_700_000).contains(&age), "{age}");
        assert_eq!(r.state(&app, id), DraftState::Waiting);
        // The checker thread looks at it.
        let start = Instant::now();
        while r.engine.draft_summaries()[0].warning().as_deref() == Some("Not checked yet.") {
            assert!(start.elapsed() < WAIT, "not checked");
            thread::sleep(Duration::from_millis(20));
            r.desk.mind();
        }
    }

    #[test]
    fn a_bad_file_does_not_stop_opening_or_the_good_ones() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let good = r.put(&app, &marks(), TimeDelta::zero());
        let bad = Uuid::new_v4();
        let file = r.own().join(format!("drafts/{}/{bad}.json", app.id));
        fs::write(&file, "rubbish").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        r.desk.mind();
        assert_eq!(r.queued(), [good]);
        let lines = DraftBox::at(&r.own(), app.id).lines(&app.key_sha256, Utc::now());
        let refused = lines.iter().find(|l| l.id == bad).unwrap();
        assert_eq!(refused.state, DraftState::Refused);
        assert_eq!(refused.why.as_deref(), Some("The file is damaged."));
    }

    #[test]
    fn removing_an_app_drops_its_drafts_and_files() {
        let r = Rig::new();
        let (here, there, stays) = (r.app(1, NONE), r.app(2, NONE), r.app(3, NONE));
        for app in [&here, &there, &stays] {
            r.put(app, &marks(), TimeDelta::zero());
        }
        r.desk.mind();
        assert_eq!(r.queued().len(), 3);
        let folder = |app: &AppGrant| r.own().join(format!("drafts/{}", app.id));

        Grants::at(&r.data()).remove(here.id).unwrap();
        r.desk.drop_app(here.id);
        assert_eq!(r.queued().len(), 2);
        assert!(!folder(&here).exists());

        // Removed in another window: that one deletes the folder.
        Grants::at(&r.data()).remove(there.id).unwrap();
        r.desk.mind();
        assert_eq!(r.queued().len(), 1);
        assert!(folder(&stays).exists());
    }

    fn switch(r: &Rig, on: bool) {
        save_switch(&r.data(), &Switch { on, device: None }).unwrap();
    }

    fn app_over_vpn(r: &Rig, n: u8) -> AppGrant {
        Grants::at(&r.data())
            .add_vpn("Phone", &key(n).sha256(), ALL)
            .unwrap()
    }

    #[test]
    fn switched_off_an_app_on_another_device_has_no_draft() {
        let r = Rig::new();
        let here = r.app(1, ALL);
        let there = app_over_vpn(&r, 2);
        switch(&r, true);
        let kept = r.put(&here, &marks(), TimeDelta::zero());
        let gone = r.put(&there, &marks(), TimeDelta::zero());
        r.desk.mind();
        assert_eq!(r.queued().len(), 2);

        switch(&r, false);
        r.desk.mind();
        assert_eq!(r.queued(), [kept]);

        // Switched off while a proposal is on its way: no draft comes of it.
        let late = r.put(&there, &route("Late"), TimeDelta::zero());
        assert_eq!(
            r.answer(&there, Ask::Draft { id: late }),
            Err(No::NotAllowed)
        );
        r.desk.offer_again();
        r.desk.mind();
        assert_eq!(r.queued(), [kept]);

        // Switched on again, the waiting files are offered again.
        switch(&r, true);
        r.desk.offer_again();
        r.desk.mind();
        let queued = r.queued();
        assert_eq!(queued.len(), 3);
        assert!(queued.contains(&gone) && queued.contains(&late));
    }

    #[test]
    fn switched_off_a_listed_apps_files_are_not_taken_for_a_strangers() {
        let r = Rig::new();
        let there = app_over_vpn(&r, 2);
        r.put(&there, &marks(), TimeDelta::zero());
        let folder = r.own().join(format!("drafts/{}", there.id));
        age_folder(&folder, 8);
        r.desk.mind();
        assert!(r.queued().is_empty());
        assert!(folder.exists());
    }

    #[test]
    fn a_list_that_cannot_be_read_takes_no_folder_for_a_strangers() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        r.put(&app, &marks(), TimeDelta::zero());
        let folder = r.own().join(format!("drafts/{}", app.id));
        age_folder(&folder, 8);
        // The list breaks after who is in was read.
        fs::write(r.data().join("connected_apps.json"), "rubbish").unwrap();
        r.desk.offer_all(&[]);
        assert!(folder.exists());
    }

    fn age_folder(folder: &Path, days: u64) {
        let then = SystemTime::now() - Duration::from_secs(days * 86_400);
        let old = |p: &Path| fs::File::open(p).unwrap().set_modified(then).unwrap();
        for entry in fs::read_dir(folder).unwrap() {
            old(&entry.unwrap().path());
        }
        old(folder);
    }

    #[test]
    fn another_data_folders_drafts_are_left_alone() {
        let r = Rig::new();
        r.app(1, NONE);
        let stranger = AppGrant {
            plugins: Vec::new(),
            id: Uuid::new_v4(),
            ..r.app(2, NONE)
        };
        let id = r.put(&stranger, &marks(), TimeDelta::zero());
        let folder = r.own().join(format!("drafts/{}", stranger.id));
        r.desk.mind();
        assert!(r.queued().is_empty());
        assert_eq!(r.state(&stranger, id), DraftState::Waiting);

        age_folder(&folder, 6);
        r.desk.offer_again();
        r.desk.mind();
        assert!(folder.exists());

        age_folder(&folder, 8);
        r.desk.offer_again();
        r.desk.mind();
        assert!(!folder.exists());
    }

    #[test]
    fn an_unreadable_list_hides_drafts_and_keeps_the_files() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &marks(), TimeDelta::zero());
        r.desk.mind();
        assert_eq!(r.queued(), [id]);
        let list = r.data().join("connected_apps.json");
        let good = fs::read(&list).unwrap();
        fs::write(&list, "rubbish").unwrap();
        r.desk.offer_again();
        r.desk.mind();
        assert!(r.queued().is_empty());
        assert_eq!(r.state(&app, id), DraftState::Waiting);
        fs::write(&list, good).unwrap();
        r.desk.offer_again();
        r.desk.mind();
        assert_eq!(r.queued(), [id]);
    }

    fn approve(e: &Engine, id: Uuid) {
        let hash = e.draft(id).unwrap().hash;
        e.approve_draft(id, hash).unwrap();
    }

    #[test]
    fn approving_writes_the_saved_ids_and_survives_a_restart() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &route("Trip"), TimeDelta::zero());
        r.desk.mind();
        approve(&r.engine, id);
        r.desk.flush();
        let lines = DraftBox::at(&r.own(), app.id).lines(&app.key_sha256, Utc::now());
        assert_eq!(lines[0].state, DraftState::Approved);
        assert_eq!(lines[0].saved, [r.engine.list_routes().unwrap()[0].id]);

        // Dhruva opens again.
        let again = LiveDesk::new(Arc::downgrade(&r.engine), &r.data(), Some(r.own()));
        again.mind();
        assert!(r.queued().is_empty());
    }

    /// The engine forgets an ended id once it is taken: this process must not.
    #[test]
    fn an_end_that_cannot_be_written_is_not_offered_again_and_is_tried_again() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &marks(), TimeDelta::zero());
        r.desk.mind();
        // A folder where the lock file goes: nothing can be written, by root
        // either.
        let lock = r.own().join("drafts/.lock");
        fs::remove_file(&lock).unwrap();
        fs::create_dir(&lock).unwrap();
        approve(&r.engine, id);
        r.desk.flush();
        r.desk.offer_again();
        r.desk.mind();
        assert!(r.queued().is_empty());
        assert_eq!(
            r.answer(&app, Ask::Draft { id }),
            Err(No::Refused("That proposal has already ended.".into()))
        );
        fs::remove_dir(&lock).unwrap();
        r.desk.mind();
        assert_eq!(r.state(&app, id), DraftState::Approved);
    }

    #[test]
    fn a_follow_file_from_a_closed_dhruva_is_never_offered() {
        let r = Rig::new();
        let app = r.app(1, ALL);
        let saved = saved_route(&r.engine);
        let follow = Proposal::Follow { route: saved.id };
        let old = r.put(&app, &follow, TimeDelta::minutes(1));
        r.desk.mind();
        assert!(r.queued().is_empty());
        assert_eq!(r.state(&app, old), DraftState::Expired);
        let line = |id| {
            let lines = DraftBox::at(&r.own(), app.id).lines(&app.key_sha256, Utc::now());
            lines.into_iter().find(|l| l.id == id).unwrap()
        };
        assert_eq!(line(old).why.as_deref(), Some("Dhruva was closed."));
        assert_eq!(line(old).what, "Follow the saved route “Harbour Bay”");
        // Also after the 15 minutes it would have waited.
        let long_ago = r.put(&app, &follow, TimeDelta::hours(2));
        r.desk.offer_again();
        r.desk.mind();
        assert_eq!(line(long_ago).why.as_deref(), Some("Dhruva was closed."));
        // A proposal that waits a day is just too old.
        let marks = r.put(&app, &marks(), TimeDelta::hours(25));
        r.desk.offer_again();
        r.desk.mind();
        assert_eq!(line(marks).why.as_deref(), Some("It is too old."));

        // One just made waits for the server to ask for it.
        let new = r.put(&app, &follow, TimeDelta::zero());
        r.desk.offer_again();
        r.desk.mind();
        assert!(r.queued().is_empty());
        assert_eq!(r.state(&app, new), DraftState::Waiting);
        assert!(r.answer(&app, Ask::Draft { id: new }).is_ok());
        assert_eq!(r.queued(), [new]);
        let lines = DraftBox::at(&r.own(), app.id).lines(&app.key_sha256, Utc::now());
        let waits = lines.into_iter().find(|l| l.id == new).unwrap();
        assert_eq!(waits.what, "Follow the saved route “Harbour Bay”");
    }

    /// Closing does not wait for the rest of a check.
    #[test]
    fn a_check_is_given_up_when_dhruva_closes() {
        let r = Rig::new();
        let app = r.app(1, ALL);
        let id = r.put(&app, &route("Out"), TimeDelta::zero());
        let asked = Arc::new(AtomicBool::new(false));
        let (desk, seen) = (Arc::downgrade(&r.desk), asked.clone());
        r.engine.set_check_pause(Some(Arc::new(move || {
            if let Some(desk) = desk.upgrade() {
                desk.shut();
            }
            seen.store(true, Ordering::SeqCst);
        })));
        assert!(r.engine.wait_for_first_chart_scan(WAIT));
        r.desk.mind();
        let began = Instant::now();
        while !asked.load(Ordering::SeqCst) || r.desk.checking.load(Ordering::SeqCst) {
            assert!(began.elapsed() < WAIT, "the checker did not end");
            thread::sleep(Duration::from_millis(5));
        }
        let drafts = r.engine.draft_summaries();
        let draft = drafts.iter().find(|d| d.id == id).unwrap();
        assert_eq!(draft.check, Some(dhruva_engine::DraftCheck::NotYet));
    }

    /// Holds `drafts/.lock` as another process would.
    fn hold_drafts_lock(own: &Path) -> fs::File {
        let file = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(own.join("drafts/.lock"))
            .unwrap();
        file.lock().unwrap();
        file
    }

    #[test]
    fn closing_with_a_held_lock_and_20_ends_waiting_is_quick() {
        use crate::connected_apps::ConnectedApps;

        let dir = TempDir::new().unwrap();
        let engine = open_engine(&dir.path().join("engine"));
        let (data, own) = (dir.path().join("data"), dir.path().join("own"));
        let app = Grants::at(&data).add("A", &key(1).sha256(), ALL).unwrap();
        let files = DraftBox::at(&own, app.id);
        for i in 0..20 {
            let p = route(&format!("R{i}"));
            files.put(&app.key_sha256, &p, None, Utc::now()).unwrap();
        }
        let apps = ConnectedApps::with_own_dir(&data, Some(own.clone()));
        apps.attach(&engine);
        apps.sync();
        let start = Instant::now();
        while engine.draft_summaries().len() < 20 {
            assert!(start.elapsed() < WAIT, "not queued");
            thread::sleep(Duration::from_millis(20));
        }
        let held = hold_drafts_lock(&own);
        // The person approves one and dismisses the rest.
        let ids: Vec<Uuid> = engine.draft_summaries().iter().map(|d| d.id).collect();
        let yes = ids[0];
        apps.approving(app.id, yes);
        engine
            .approve_draft(yes, engine.draft(yes).unwrap().hash)
            .unwrap();
        for id in &ids[1..] {
            engine.dismiss_draft(*id).unwrap();
        }
        let start = Instant::now();
        drop(apps);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
        drop(held);

        // Dhruva opens again: the approved one is not offered.
        let again = LiveDesk::new(Arc::downgrade(&engine), &data, Some(own));
        again.mind();
        assert!(!engine.draft_summaries().iter().any(|d| d.id == yes));
    }

    #[test]
    fn a_busy_lock_is_waited_for_once_in_a_round() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let ids: Vec<Uuid> = (0..5)
            .map(|i| r.put(&app, &route(&format!("R{i}")), TimeDelta::zero()))
            .collect();
        r.desk.mind();
        let held = hold_drafts_lock(&r.own());
        for id in &ids {
            r.engine.dismiss_draft(*id).unwrap();
        }
        let start = Instant::now();
        r.desk.flush();
        // One wait of 2 s, not five.
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "{:?}",
            start.elapsed()
        );
        drop(held);
        r.desk.flush();
        for id in ids {
            assert_eq!(r.state(&app, id), DraftState::Dismissed);
        }
    }

    /// Dhruva killed between saving what was approved and writing the end.
    #[test]
    fn a_draft_that_was_being_approved_when_dhruva_died_is_not_offered_again() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let trip = r.put(&app, &route("Trip"), TimeDelta::zero());
        let rock = r.put(&app, &marks(), TimeDelta::zero());
        for id in [trip, rock] {
            DraftBox::at(&r.own(), app.id).mark_approving(id).unwrap();
        }
        // Said before Dhruva has looked, and after.
        let lines = || DraftBox::at(&r.own(), app.id).lines(&app.key_sha256, Utc::now());
        for _ in 0..2 {
            let mut said: Vec<(DraftState, Option<String>)> =
                lines().into_iter().map(|l| (l.state, l.why)).collect();
            said.sort_by(|a, b| a.1.cmp(&b.1));
            let why = |what| Some(format!("Can't tell: look at the {what} in Dhruva."));
            assert_eq!(
                said,
                [
                    (DraftState::CantTell, why("marks")),
                    (DraftState::CantTell, why("routes"))
                ]
            );
            r.desk.mind();
            assert!(r.queued().is_empty());
        }
        assert_eq!(
            r.answer(&app, Ask::Draft { id: trip }),
            Err(No::Refused("That proposal has already ended.".into()))
        );
    }

    #[test]
    fn a_failed_approve_takes_the_mark_away_and_no_mark_stops_no_approve() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &route("Trip"), TimeDelta::zero());
        r.desk.mind();
        let mark = r.own().join(format!("drafts/{}/{id}.approving", app.id));
        r.desk.approving(app.id, id);
        assert!(mark.exists());
        r.desk.not_approved(app.id, id);
        assert!(!mark.exists());
        assert_eq!(r.state(&app, id), DraftState::Waiting);

        // The mark can't be written: a folder is in its place.
        fs::create_dir(&mark).unwrap();
        r.desk.approving(app.id, id);
        approve(&r.engine, id);
        r.desk.flush();
        assert_eq!(r.state(&app, id), DraftState::Approved);
    }

    /// The MCP server gets no answer in time and takes the file back, while
    /// Dhruva queues the draft late.
    #[test]
    fn a_follow_that_timed_out_is_dropped_from_dhruva() {
        let r = Rig::new();
        let app = r.app(1, ALL);
        let saved = saved_route(&r.engine);
        let id = r.put(
            &app,
            &Proposal::Follow { route: saved.id },
            TimeDelta::zero(),
        );
        let files = DraftBox::at(&r.own(), app.id);
        let (taken, key) = (files, app.id);
        r.engine.set_propose_pause(Some(Arc::new({
            let own = r.own();
            move || DraftBox::at(&own, key).take_back(id).unwrap()
        })));
        assert!(r.answer(&app, Ask::Draft { id }).is_ok());
        assert_eq!(r.queued(), [id]);
        assert!(!taken.is_waiting(id));
        r.desk.mind();
        assert!(r.queued().is_empty());
    }

    #[test]
    fn a_window_that_stops_answering_drops_its_ai_drafts() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &marks(), TimeDelta::zero());
        r.desk.mind();
        assert_eq!(r.queued(), [id]);
        r.desk.holding(false);
        assert!(r.queued().is_empty());
        r.desk.offer_again();
        r.desk.mind();
        assert!(r.queued().is_empty());
        assert_eq!(r.state(&app, id), DraftState::Waiting);
        r.desk.holding(true);
        r.desk.mind();
        assert_eq!(r.queued(), [id]);
    }

    #[test]
    fn a_window_that_stops_answering_does_not_wait_for_the_book() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &marks(), TimeDelta::zero());
        r.desk.mind();
        let book = super::lock(&r.desk.book);
        let desk = r.desk.clone();
        let (done, ended) = std::sync::mpsc::channel();
        thread::spawn(move || {
            desk.holding(false);
            done.send(()).unwrap();
        });
        ended.recv_timeout(Duration::from_secs(2)).expect("waited");
        assert_eq!(r.queued(), [id]);
        drop(book);
        // The next round does what was left.
        r.desk.while_lost();
        assert!(r.queued().is_empty());
        assert_eq!(r.state(&app, id), DraftState::Waiting);
    }

    #[test]
    fn a_close_with_no_time_left_writes_no_end() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &marks(), TimeDelta::zero());
        r.desk.mind();
        r.engine.dismiss_draft(id).unwrap();
        r.desk.close_flush(Duration::ZERO);
        assert_eq!(r.state(&app, id), DraftState::Waiting);
        r.desk.flush();
        assert_eq!(r.state(&app, id), DraftState::Dismissed);
    }

    #[test]
    fn removing_an_app_waits_for_a_busy_lock_once() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &marks(), TimeDelta::zero());
        r.desk.mind();
        let held = hold_drafts_lock(&r.own());
        r.engine.dismiss_draft(id).unwrap();
        let start = Instant::now();
        r.desk.drop_app(app.id);
        assert!(
            start.elapsed() < Duration::from_millis(3500),
            "{:?}",
            start.elapsed()
        );
        drop(held);
    }

    #[test]
    fn only_the_call_that_marked_a_draft_may_take_the_mark_back() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let id = r.put(&app, &marks(), TimeDelta::zero());
        r.desk.mind();
        assert!(r.desk.approving(app.id, id));
        assert!(!r.desk.approving(app.id, id));
        r.desk.not_approved(app.id, id);
        assert!(r.desk.approving(app.id, id));
    }

    #[test]
    fn a_follow_that_was_taken_back_can_not_be_approved() {
        use crate::connected_apps::ConnectedApps;

        let dir = TempDir::new().unwrap();
        let engine = open_engine(&dir.path().join("engine"));
        let (data, own) = (dir.path().join("data"), dir.path().join("own"));
        let app = Grants::at(&data).add("A", &key(1).sha256(), ALL).unwrap();
        let apps = ConnectedApps::with_own_dir(&data, Some(own.clone()));
        apps.attach(&engine);
        let saved = saved_route(&engine);
        let files = DraftBox::at(&own, app.id);
        let p = Proposal::Follow { route: saved.id };
        let id = files.put(&app.key_sha256, &p, None, Utc::now()).unwrap();
        apps.may_approve(app.id, id, DraftKind::StartRoute, None)
            .unwrap();
        files.take_back(id).unwrap();
        let err = apps
            .may_approve(app.id, id, DraftKind::StartRoute, None)
            .unwrap_err();
        assert_eq!(err.message, "That proposal is gone.");
        assert_eq!(err.kind, crate::api::BridgeErrorKind::NotFound);
    }

    #[test]
    fn with_plugins_off_there_is_no_weather_to_give() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        r.engine.plugins_set_master(false);
        let ask = WeatherAsk {
            lat_deg: 15.4,
            lon_deg: 73.7,
            time_ms: Utc::now().timestamp_millis(),
        };
        let Ok(Told::Weather(got)) = r.answer(&app, Ask::Weather(vec![ask])) else {
            panic!("no weather answer")
        };
        assert!(!got.available && got.values.is_empty());
        assert!(!got.plugins_on);
    }

    #[test]
    fn with_plugins_on_and_none_installed_it_is_not_the_switch() {
        let mut r = Rig::new();
        let mut cfg = EngineConfig::new(r.dir.path().join("with-plugins"), vec![]);
        cfg.no_tides = true;
        cfg.plugins_disabled = false;
        cfg.plugin_launcher = Some(Arc::new(dhruva_engine::plugins::InProcessLauncher::new()));
        r.engine = Arc::new(Engine::open(cfg).unwrap());
        assert!(r.engine.wait_for_data_open(WAIT));
        assert!(r.engine.plugins_master_on());
        r.desk = LiveDesk::new(
            Arc::downgrade(&r.engine),
            &r.dir.path().join("data"),
            Some(r.dir.path().join("own")),
        );
        let app = r.app(1, NONE);
        let ask = WeatherAsk {
            lat_deg: 15.4,
            lon_deg: 73.7,
            time_ms: Utc::now().timestamp_millis(),
        };
        let Ok(Told::Weather(got)) = r.answer(&app, Ask::Weather(vec![ask])) else {
            panic!("no weather answer")
        };
        assert!(!got.available && got.plugins_on);
    }

    #[test]
    fn no_checker_starts_when_there_is_nothing_to_check() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        r.put(&app, &route("Trip"), TimeDelta::zero());
        r.put(&app, &marks(), TimeDelta::zero());
        // A check that panics, outside the engine's own catch.
        r.desk.set_pause(Arc::new(|| panic!("a bug")));
        let start = Instant::now();
        while r.desk.checkers.load(Ordering::SeqCst) < 2 {
            assert!(start.elapsed() < WAIT, "the panic left `checking` set");
            r.desk.mind();
            thread::sleep(Duration::from_millis(20));
        }
        *super::lock(&r.desk.pause) = None;
        while r
            .engine
            .draft_summaries()
            .iter()
            .any(|d| d.check == Some(DraftCheck::NotYet))
        {
            assert!(start.elapsed() < WAIT, "not checked");
            r.desk.mind();
            thread::sleep(Duration::from_millis(20));
        }
        thread::sleep(Duration::from_millis(100));
        let started = r.desk.checkers.load(Ordering::SeqCst);
        for _ in 0..5 {
            r.desk.mind();
        }
        assert_eq!(r.desk.checkers.load(Ordering::SeqCst), started);
    }

    #[test]
    fn the_engines_reasons_are_sentences() {
        use dhruva_engine::{ALREADY_KNOWN, TOO_LARGE};

        assert_eq!(
            super::engine_reason(ALREADY_KNOWN),
            "Dhruva already knows that proposal. Look at my_drafts."
        );
        assert!(super::engine_reason(TOO_LARGE).starts_with("That proposal is too big"));
        assert_eq!(
            super::engine_reason("no marks were proposed"),
            "Dhruva could not take it: no marks were proposed."
        );
    }

    #[test]
    fn weather_takes_25_places_at_most() {
        let r = Rig::new();
        let app = r.app(1, NONE);
        let one = WeatherAsk {
            lat_deg: 15.4,
            lon_deg: 73.8,
            time_ms: 1_800_000_000_000,
        };
        let many = |n| Ask::Weather(vec![one.clone(); n]);
        // Nothing has been downloaded here.
        let told = r.answer(&app, many(25));
        assert!(
            matches!(&told, Ok(Told::Weather(w)) if w.values.is_empty() && w.unreadable == 0),
            "{told:?}"
        );
        assert_eq!(
            r.answer(&app, many(26)),
            Err(No::Refused(
                "Ask for at most 25 places and times at once.".into()
            ))
        );
    }

    #[test]
    fn weather_is_in_the_units_the_app_shows() {
        let value = |quantity, values: &[f32]| {
            weather_value(&ForecastValue {
                ask: 3,
                quantity,
                level: FieldLevel::HeightM(10.0),
                publisher: "NOAA".into(),
                source: "GFS".into(),
                run_time_ms: 7,
                values: values.to_vec(),
            })
        };
        let kn = 1852.0 / 3600.0;
        // Blowing towards the west: from the east.
        let wind = value(FieldQuantity::WindMps, &[-10.0 * kn, 0.0]);
        assert_eq!(
            (
                wind.what.as_str(),
                wind.value,
                wind.from_deg,
                wind.towards_deg
            ),
            ("wind_speed_kn", 10.0, Some(90.0), None)
        );
        assert_eq!((wind.ask, wind.level.as_str(), wind.run_ms), (3, "10 m", 7));
        assert_eq!(wind.source, "GFS (NOAA)");
        // A current is said by where it goes.
        let current = value(FieldQuantity::CurrentMps, &[0.0, -2.0 * kn]);
        assert_eq!(
            (current.value, current.from_deg, current.towards_deg),
            (2.0, None, Some(180.0))
        );
        let calm = value(FieldQuantity::WindMps, &[0.1, 0.0]);
        assert_eq!(calm.from_deg, None);
        let waves = value(FieldQuantity::WaveDirMeanFromDeg, &[270.0]);
        assert_eq!(
            (waves.what.as_str(), waves.value, waves.from_deg),
            ("wave_from_deg_true", 270.0, Some(270.0))
        );
        let pressure = value(FieldQuantity::PressureMslPa, &[101_300.0]);
        assert_eq!(
            (pressure.what.as_str(), pressure.value),
            ("pressure_msl_hpa", 1013.0)
        );
        let air = value(FieldQuantity::AirTemperatureK, &[300.15]);
        assert_eq!((air.what.as_str(), air.value), ("air_temperature_c", 27.0));
        let rain = value(FieldQuantity::RainRateKgM2S, &[0.001]);
        assert_eq!((rain.what.as_str(), rain.value), ("rain_mm_per_h", 3.6));
        let gust = value(FieldQuantity::GustMps, &[20.0 * kn]);
        assert_eq!((gust.what.as_str(), gust.value), ("gust_speed_kn", 20.0));
    }

    /// Run `act`; the event that `wanted` accepts must come within a second.
    fn soon(
        events: &Receiver<EngineEvent>,
        what: &str,
        act: impl FnOnce(),
        wanted: impl Fn(&EngineEvent) -> bool,
    ) {
        let start = Instant::now();
        act();
        loop {
            let left = Duration::from_secs(1).saturating_sub(start.elapsed());
            match events.recv_timeout(left) {
                Ok(e) if wanted(&e) => return,
                Ok(_) => {}
                Err(_) => panic!("{what} is late"),
            }
        }
    }

    #[test]
    fn alarm_mob_and_arrival_on_time_with_a_busy_open_desk() {
        use crate::connected_apps::ConnectedApps;

        let dir = TempDir::new().unwrap();
        let later_s = Arc::new(AtomicUsize::new(0));
        let mut cfg = EngineConfig::new(dir.path().join("engine"), vec![]);
        cfg.no_tides = true;
        let start = Utc::now();
        let clock = later_s.clone();
        cfg.clock = Some(Arc::new(move || {
            start + chrono::Duration::seconds(clock.load(Ordering::SeqCst) as i64)
        }));
        let engine = Arc::new(Engine::open(cfg).unwrap());
        assert!(engine.wait_for_data_open(WAIT));
        let at = |east_m: f64| LatLon {
            lat: 15.4,
            lon: 73.8 + east_m / (111_320.0 * 15.4_f64.to_radians().cos()),
        };
        let device = |p: LatLon| fix(p.lat, p.lon);
        engine.set_boat_gps(true).unwrap();
        engine.push_fix(device(at(0.0)));
        engine.arm_anchor(Some(at(0.0)), 30.0).unwrap();
        let waypoint = |pos| Waypoint {
            id: Uuid::new_v4(),
            name: "W".to_string(),
            pos,
            sym: None,
            note: None,
            created: None,
            eta: None,
        };
        let followed = Route {
            id: Uuid::new_v4(),
            name: "R".to_string(),
            points: vec![waypoint(at(1000.0)), waypoint(at(5000.0))],
        };
        engine.save_route(&followed).unwrap();
        engine.activate_route(followed.id).unwrap();

        let data = dir.path().join("data");
        let own = dir.path().join("own");
        let grants = Grants::at(&data);
        // Long routes to check, and callers of both kinds of question.
        let apps_in: Vec<AppGrant> = (1..=4)
            .map(|n| {
                grants
                    .add(&format!("App {n}"), &key(n).sha256(), ALL)
                    .unwrap()
            })
            .collect();
        for app in &apps_in {
            for i in 0..10 {
                let points = (0..500)
                    .map(|j| point(15.0 + f64::from(j) * 0.001, 73.0 + f64::from(i) * 0.01))
                    .collect();
                let p = Proposal::Route {
                    name: "Long".into(),
                    points,
                };
                DraftBox::at(&own, app.id)
                    .put(&app.key_sha256, &p, None, Utc::now())
                    .unwrap();
            }
        }
        // A forecast to read, and both the sample and the check held.
        publish_wind(&engine, "wind", start.timestamp_millis());
        let release = Arc::new(AtomicBool::new(false));
        let hold = |held: &Arc<AtomicBool>| {
            let (held, release) = (held.clone(), release.clone());
            // Only the first: the second worker goes on answering.
            let first = AtomicBool::new(true);
            Arc::new(move || {
                if !first.swap(false, Ordering::SeqCst) {
                    return;
                }
                held.store(true, Ordering::SeqCst);
                let began = Instant::now();
                while !release.load(Ordering::SeqCst) && began.elapsed() < WAIT {
                    thread::sleep(Duration::from_millis(5));
                }
                held.store(false, Ordering::SeqCst);
            })
        };
        let (checking, sampling) = (Arc::default(), Arc::default());
        engine.set_check_pause(Some(hold(&checking)));
        let fields = engine.plugin_fields().unwrap();
        fields.plugin_test_on_sample(Some(hold(&sampling)));
        let apps = ConnectedApps::with_own_dir(&data, Some(own));
        apps.attach(&engine);
        apps.sync();
        assert!(apps.desk_open());

        let stop = Arc::new(AtomicBool::new(false));
        let told = Arc::new(AtomicUsize::new(0));
        let callers: Vec<_> = (0..40_u32)
            .map(|n| {
                let (stop, told, data) = (stop.clone(), told.clone(), data.clone());
                let app = apps_in[n as usize % 4].id;
                let key = key((n % 4) as u8 + 1);
                thread::spawn(move || {
                    let ask = match n % 3 {
                        0 => Ask::Boat,
                        1 => Ask::Alarms,
                        _ => Ask::Weather(vec![WeatherAsk {
                            lat_deg: 15.4,
                            lon_deg: 73.8,
                            time_ms: start.timestamp_millis(),
                        }]),
                    };
                    while !stop.load(Ordering::SeqCst) {
                        let until = Instant::now() + Duration::from_secs(5);
                        if let Reached::Told(_) = ask_dhruva(&data, app, &key, &ask, until) {
                            told.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                })
            })
            .collect();
        let began = Instant::now();
        while told.load(Ordering::SeqCst) < 50
            || !checking.load(Ordering::SeqCst)
            || !sampling.load(Ordering::SeqCst)
        {
            assert!(
                began.elapsed() < WAIT,
                "the desk is not busy: {} told, checking {checking:?}, sampling {sampling:?}",
                told.load(Ordering::SeqCst)
            );
            thread::yield_now();
        }

        let events = engine.subscribe();
        soon(
            &events,
            "anchor alarm",
            || {
                for _ in 0..3 {
                    later_s.fetch_add(3, Ordering::SeqCst);
                    engine.push_fix(device(at(200.0)));
                }
            },
            |e| matches!(e, EngineEvent::Anchor(AnchorState::Dragging { .. })),
        );
        soon(
            &events,
            "route arrival",
            || engine.push_fix(device(at(1000.0))),
            |e| matches!(e, EngineEvent::Follow(Some(s)) if s.next_index == 1),
        );
        soon(
            &events,
            "MOB",
            || {
                engine.mark_mob();
            },
            |e| matches!(e, EngineEvent::Mob(MobState::Active(_))),
        );
        assert!(
            checking.load(Ordering::SeqCst) && sampling.load(Ordering::SeqCst),
            "a check and a sample were in progress all along"
        );

        release.store(true, Ordering::SeqCst);
        stop.store(true, Ordering::SeqCst);
        for caller in callers {
            caller.join().unwrap();
        }
    }

    #[test]
    fn closing_dhruva_does_not_wait_for_a_worker() {
        use crate::connected_apps::ConnectedApps;

        let dir = TempDir::new().unwrap();
        let engine = open_engine(&dir.path().join("engine"));
        let data = dir.path().join("data");
        let own = dir.path().join("own");
        let app = Grants::at(&data).add("A", &key(1).sha256(), ALL).unwrap();
        DraftBox::at(&own, app.id)
            .put(&app.key_sha256, &route("R"), None, Utc::now())
            .unwrap();
        let apps = ConnectedApps::with_own_dir(&data, Some(own));
        // The check and a question both hang.
        let (held_tx, held) = channel();
        let (release, released) = channel::<()>();
        let released = Mutex::new(released);
        let held_tx = Mutex::new(held_tx);
        apps.set_test_pause(Arc::new(move || {
            held_tx.lock().unwrap().send(()).unwrap();
            let _ = released.lock().unwrap().recv_timeout(WAIT);
        }));
        apps.attach(&engine);
        apps.sync();
        let asking = {
            let data = data.clone();
            thread::spawn(move || {
                let until = Instant::now() + WAIT;
                ask_dhruva(&data, app.id, &key(1), &Ask::Boat, until)
            })
        };
        held.recv_timeout(WAIT).unwrap();
        held.recv_timeout(WAIT).unwrap();

        let start = Instant::now();
        drop(apps);
        drop(engine);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "{:?}",
            start.elapsed()
        );
        assert!(!data.join("ai-open.sock").exists());
        drop(release);
        asking.join().unwrap();
    }

    /// With 40 apps' drafts waiting, opening and a restored anchor watch are
    /// as quick as with none.
    #[test]
    fn opening_with_forty_apps_of_drafts_is_not_slower() {
        use crate::connected_apps::ConnectedApps;

        let dir = TempDir::new().unwrap();
        let engine_dir = dir.path().join("engine");
        {
            let e = open_engine(&engine_dir);
            e.set_boat_gps(true).unwrap();
            e.push_fix(fix(15.4, 73.8));
            e.arm_anchor(
                Some(LatLon {
                    lat: 15.4,
                    lon: 73.8,
                }),
                30.0,
            )
            .unwrap();
        }
        let data = dir.path().join("data");
        let own = dir.path().join("own");
        let grants = Grants::at(&data);
        for n in 0..40_u8 {
            let app = grants
                .add(&format!("App {n}"), &key(n).sha256(), ALL)
                .unwrap();
            for i in 0..20 {
                DraftBox::at(&own, app.id)
                    .put(&app.key_sha256, &route(&format!("R{i}")), None, Utc::now())
                    .unwrap();
            }
        }
        let open = |apps: Option<&ConnectedApps>| {
            let start = Instant::now();
            let engine = open_engine(&engine_dir);
            if let Some(apps) = apps {
                apps.attach(&engine);
            }
            while matches!(engine.anchor_state(), AnchorState::Disarmed) {
                assert!(start.elapsed() < WAIT, "the watch did not come back");
                thread::sleep(Duration::from_millis(5));
            }
            (start.elapsed(), engine)
        };
        let (without, engine) = open(None);
        drop(engine);
        let apps = ConnectedApps::with_own_dir(&data, Some(own));
        let (with, engine) = open(Some(&apps));
        assert!(
            with <= without + Duration::from_millis(250),
            "{with:?} against {without:?}"
        );
        drop(apps);
        drop(engine);
    }

    #[test]
    fn a_second_window_shows_no_ai_draft_until_the_first_closes() {
        use crate::connected_apps::ConnectedApps;

        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        let own = dir.path().join("own");
        let app = Grants::at(&data).add("A", &key(1).sha256(), ALL).unwrap();
        DraftBox::at(&own, app.id)
            .put(&app.key_sha256, &marks(), None, Utc::now())
            .unwrap();
        let window = |n: u8| {
            let engine = open_engine(&dir.path().join(format!("engine{n}")));
            let apps = ConnectedApps::with_own_dir(&data, Some(own.clone()));
            apps.attach(&engine);
            apps.sync();
            (apps, engine)
        };
        let shows = |e: &Engine| {
            let start = Instant::now();
            while e.draft_summaries().is_empty() {
                assert!(start.elapsed() < WAIT, "no draft");
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(e.draft_summaries()[0].kind, DraftKind::Marks);
        };
        let first = window(1);
        shows(&first.1);
        let second = window(2);
        thread::sleep(Duration::from_millis(2500));
        assert!(second.1.draft_summaries().is_empty());
        drop(first);
        shows(&second.1);
    }

    #[test]
    fn a_window_opened_before_any_app_was_let_in_takes_over() {
        use crate::connected_apps::ConnectedApps;

        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        let own = dir.path().join("own");
        let window = |n: u8| {
            let engine = open_engine(&dir.path().join(format!("engine{n}")));
            let apps = ConnectedApps::with_own_dir(&data, Some(own.clone()));
            apps.attach(&engine);
            apps.sync();
            (apps, engine)
        };
        let first = window(1);
        let second = window(2);
        assert!(!second.0.desk_open());
        // Let in through the first window only.
        let app = Grants::at(&data).add("A", &key(1).sha256(), ALL).unwrap();
        first.0.sync();
        DraftBox::at(&own, app.id)
            .put(&app.key_sha256, &marks(), None, Utc::now())
            .unwrap();
        // The second window sees the list by itself.
        let start = Instant::now();
        while !second.0.desk_open() {
            assert!(start.elapsed() < Duration::from_secs(8), "not watching");
            thread::sleep(Duration::from_millis(20));
        }
        drop(first);
        let start = Instant::now();
        while second.1.draft_summaries().is_empty() {
            assert!(start.elapsed() < WAIT, "no draft");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
