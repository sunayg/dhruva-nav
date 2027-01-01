// SPDX-License-Identifier: GPL-3.0-or-later

/// The app's view of the Rust engine. Widgets only ever see [EngineApi], so
/// tests can swap in a fake without loading the native library.
library;

import 'dart:io' show File, Platform;

import 'package:flutter/foundation.dart';

import 'cancel_at_once.dart';
import '../src/rust/api.dart';
import '../src/rust/api.dart' as rust;

export '../src/rust/api.dart';

/// Dart equivalent of every bridge method (see `app/rust/src/api.rs`).
abstract class EngineApi {
  /// True while the simulator is on. The engine has no query for this, so
  /// [setSimulator] records it here. Drives the SIMULATOR banner.
  final ValueNotifier<bool> simulating = ValueNotifier(false);

  /// The running simulator's settings (null when off), kept with
  /// [simulating] so the settings screen can show them.
  SimConfigDto? simConfig;

  Stream<EngineEventDto> events();

  // Chart import (issues #81, #173). Plans write nothing. `importStart`
  // turns a plan into a job that the Android import service copies; the
  // end comes as an `ImportEnded` event.
  Future<ImportPlanDto> importPlan(
    String root,
    String name,
    String source,
    List<SourceEntryDto> entries,
  );
  Future<ImportPlanDto> importUpdatePlan(
    String root,
    String folder,
    String source,
    List<SourceEntryDto> entries,
  );
  Future<ImportPlanDto> importFilesPlan(
    String root,
    List<SourceEntryDto> entries,
  );
  Future<void> importStart(String id);

  /// Stop import [id] and keep what is copied, so it can resume.
  Future<void> importStop(String id);

  /// Cancel import [id]: the copy is thrown away.
  Future<void> importCancel(String id);

  /// The import running, or the stopped one that waits to resume.
  Future<ImportStateDto?> importState();

  /// Plan the rest of the stopped import [id] from a new listing.
  Future<ImportPlanDto> importResumePlan(
    String id,
    List<SourceEntryDto> entries,
  );

  /// What the stopped import [id] was to copy, as its journal keeps it.
  Future<List<SourceEntryDto>> importStoppedEntries(String id);

  /// Delete the stopped import [id] and what it copied. Returns the bytes
  /// freed.
  Future<int> importDiscard(String id);

  /// Forget a plan that was never started. Never touches a running or a
  /// stopped import.
  Future<void> importAbort(String id);

  /// What import [id] gave; null unless it is the latest import that was
  /// moved into place.
  ImportReportDto? importReport(String id);
  Future<List<LibrarySetDto>> librarySets();
  Future<int> removeLibrarySet(String path);

  // Chart downloads (issue #36). All logic is in the engine. Only
  // [refreshChartSources], [checkPack], [downloadPack], [resumeDownload]
  // and [checkUpdates] use the network, and only when a person tapped.
  // Errors are [BridgeError]s: noInternet, noAnswer, serverError, noRoom,
  // badArchive, meteredUpdate, busy (the message is shown as it is).

  /// The chart sources: the newer list from "Refresh list", else the
  /// built-in one. No network.
  Future<List<SourceDto>> chartSources();

  /// At most 6 places for what the user typed ("Search a place"), best
  /// first, from the list built into Dhruva. No network. Words after a
  /// comma narrow by what the place is in ("newport, wales").
  Future<List<PlaceDto>> searchPlaces(String query);

  /// Fetch the newest source list. True when it was newer and is now
  /// used; a broken list is badFile and the old list stays.
  Future<bool> refreshChartSources();

  /// The size check before a download.
  Future<PackCheckDto> checkPack(String sourceId, String packId);

  /// Queue a pack's download; returns the job id at once. [metered]: the
  /// user agreed to use mobile data. [replace]: the user said yes to
  /// "Replace?"; without it, a pack whose folder holds other downloaded
  /// charts is refused with replaceNeeded (the message is the folder).
  /// [waitForWifi]: "Wait for Wi-Fi". The job is listed paused and runs
  /// when the user taps Resume; only this job waits (#121).
  Future<String> downloadPack(
    String sourceId,
    String packId, {
    required bool metered,
    bool replace = false,
    bool waitForWifi = false,
  });
  Future<void> pauseDownload(String id);

  /// Pause a job because Android's time limit for the service ran out.
  Future<void> pauseForTimeout(String id);

  /// Pause a job because Android refused the background service.
  Future<void> pauseForServiceRefused(String id);

  /// Run a paused or failed job again. [replace] as in [downloadPack].
  Future<void> resumeDownload(
    String id, {
    required bool metered,
    bool replace = false,
  });
  Future<void> cancelDownload(String id);

  /// Every job: queued, running, paused, failed and recently finished.
  /// Changes arrive as `download` events.
  Future<List<DownloadJobDto>> downloads();

  /// Pack folders a download made.
  Future<List<InstalledPackDto>> installedPacks();

  /// "Check for updates": one result per installed pack. Downloads
  /// nothing.
  Future<List<PackUpdateDto>> checkUpdates();

  /// Tell the engine whether the network is metered (mobile data).
  Future<void> setMetered(bool metered);

  // Charts.

  /// One chart tile. A tile that is not `complete` (a chart failed to
  /// draw into it) is shown but must not be kept: ask again next time.
  Future<TileDto> renderTile(int z, int x, int y, ColourModeDto mode);
  List<String> chartDirs();
  Future<List<ChartErrorDto>> setChartDirs(List<String> dirs);

  /// The platform's Charts folders now (an SD card put in or taken out).
  /// True if the list changed. With [rescan] the engine scans the charts
  /// again; otherwise the caller rescans (`setChartDirs`) right after.
  Future<bool> setLibraryDirs(List<String> dirs, {bool rescan = false});

  /// Open every chart again and save a new chart list (the rare forced
  /// rebuild); returns every file or folder that failed.
  Future<List<ChartErrorDto>> rebuildChartList();
  List<ChartInfoDto> charts();
  List<ChartErrorDto> chartErrors();

  // Vector charts (S-52). The engine chooses what is drawn; the app only
  // paints the draw lists.

  /// Encoded draw list of one tile; null when no vector chart is drawn
  /// there. A tile off the world is invalidInput. Async (ruling R24): a
  /// cache miss is built off the UI thread.
  Future<Uint8List?> vectorTile(int z, int x, int y, double pxPerMm);

  /// The vector chart objects drawn at ([lat], [lon]), for "what is
  /// this?" on a tap: points and lines within [radiusPx] (pixels at map
  /// zoom [zoom]) and the areas holding it, with decoded attributes. The
  /// cell is null when nothing was found. Async: it may load a cell.
  Future<ObjectsAtDto> objectsAt(
    double lat,
    double lon,
    double zoom,
    double radiusPx,
    double pxPerMm,
  );

  /// The outline of the CM93 area [key] as it would lie with the offset
  /// ([eastM], [northM]) metres; null when the area is not known.
  Future<List<LatLonDto>?> cm93AreaOutline(
    String key,
    double eastM,
    double northM,
  );

  /// Saves the offset of the CM93 area [key], in metres east and north
  /// (each within ±10,000). Throws when it cannot be saved.
  Future<void> setCm93Offset(String key, double eastM, double northM);

  /// The colour table of [mode], 4 bytes (R, G, B, A) per colour id.
  Uint8List s52Colours(ColourModeDto mode);

  /// The colour ids of water shallower than the safety depth.
  List<int> s52ShallowColours();

  /// The symbol atlas of [mode], as PNG bytes.
  Uint8List s52Atlas(ColourModeDto mode);

  /// Every symbol, indexed by id.
  List<S52SymbolDto> s52Symbols();
  S52SettingsDto s52Settings();

  /// Depths out of order, below 0, above 1000 m or not finite are
  /// invalidInput. Sends chartsChanged.
  Future<void> setS52Settings(S52SettingsDto s);

  /// [setS52Settings] from the user's "Save depths": the depths count as
  /// confirmed even when unchanged, which clears [s52RestoreError]. A
  /// plain [setS52Settings] that leaves the depths as they are does not.
  Future<void> saveS52Depths(S52SettingsDto s);

  /// Why the S-52 settings saved before the last shutdown could not be
  /// read: the defaults are in use until the user saves. Null when fine.
  String? s52RestoreError();

  /// A raster tile with its vector charts painted over (headless images).
  Future<Uint8List> renderTileWithVectors(
    int z,
    int x,
    int y,
    ColourModeDto mode,
    double pxPerMm,
  );

  // Chart groups and quilt settings. Errors are BridgeError (invalidInput).
  Future<List<ChartGroupDto>> listChartGroups();

  /// Insert or update by id. A blank name, or one another group has
  /// (ignoring case and spaces at the ends), is invalidInput.
  Future<void> saveChartGroup(ChartGroupDto g);

  /// Deleting the active group makes all charts active.
  Future<void> deleteChartGroup(String id);
  String? activeChartGroup();

  /// Null is all charts; an unknown id is invalidInput.
  Future<void> setActiveChartGroup(String? id);

  /// One automatic group per chart folder; empty with the switch off.
  List<ChartGroupDto> listAutoChartGroups();
  bool autoChartGroupsOn();

  /// Off while an auto group is active makes all charts active.
  Future<void> setAutoChartGroupsOn(bool on);

  /// Saves a hand-made copy; an unknown id is invalidInput.
  Future<ChartGroupDto> copyAutoChartGroup(String id);

  /// Why the active auto group was dropped; returned once.
  GroupNoticeDto? takeGroupNotice();

  /// What clearing the old chart orders and groups has to say, one at a
  /// time, each once.
  ChartNoticeDto? takeChartNotice();

  /// Switches a chart on or off, saved.
  Future<void> setChartOn(String path, bool on);

  /// The chart folders in the order they draw, top first.
  List<String> chartFolderOrder();

  /// Saves a new folder order. [folders] is the moved list: the folders the
  /// sheet shows, in their new order. A folder with no chart is
  /// invalidInput and nothing changes.
  Future<void> setChartFolderOrder(List<String> folders);

  /// The bands of the chart stack, top first: runs of folders drawn the same
  /// way. The `band` of the two tile calls below indexes this list.
  List<ChartBandDto> chartBands();

  /// PNG of one raster band for one tile; null when it draws nothing there.
  /// A band out of range is invalidInput. See [renderTile] for `complete`.
  Future<TileDto?> renderBandTile(
    int band,
    int z,
    int x,
    int y,
    ColourModeDto mode,
  );

  /// Draw list of one vector band for one tile; null when it draws nothing
  /// there. A band out of range, or a tile off the world, is invalidInput.
  Future<Uint8List?> vectorBandTile(
    int band,
    int z,
    int x,
    int y,
    double pxPerMm,
  );

  /// Switches every chart in [folder] on or off, saved, as [setChartOn].
  Future<void> setFolderOn(String folder, bool on);

  /// Names a chart folder, saved; a blank name goes back to its own. The
  /// name is used in the sheet, the messages and its automatic group.
  Future<void> renameChartFolder(String folder, String name);

  /// The name shown for [folder]: the given one, or its own.
  String chartFolderName(String folder);

  /// Whether any chart is switched off (for the all-hidden card).
  bool anyChartSwitched();

  /// The charts switched off (those hidden in Settings aside). Cheap.
  List<String> switchedOffCharts();

  /// Every chart touching the view, top drawn first, the charts of a folder
  /// together.
  List<ChartHereDto> chartsHere(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  );

  /// The charts drawn but seen nowhere in the view (chart path to the folder
  /// that covers most of it). Sampled; empty when it cannot be told cheaply.
  Future<Map<String, String>> chartsUnder(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  );

  /// The place of each chart of [folder] that has one, by the chart's path.
  Future<Map<String, String>> chartPlaces(String folder);

  /// Whether any `type=overlay` pack is selected.
  bool overlayPacksOn();

  /// PNG of the overlay packs for one tile; null when none covers it. See
  /// [renderTile] for `complete`.
  Future<TileDto?> renderOverlayTile(int z, int x, int y, ColourModeDto mode);

  /// OpenCPN's chart zoom modifier, -5 to 5; outside that is invalidInput.
  int chartDetail();
  Future<void> setChartDetail(int d);
  List<String> hiddenCharts();
  Future<void> setChartHidden(String path, bool hidden);

  /// Whether a visible chart of the group (all charts for null) covers the
  /// point; an unknown id covers nothing.
  Future<bool> groupCovers(String? id, double lat, double lon);

  /// Why the map may show no chart in the view (at its centre and tile zoom
  /// [z]), in the active group.
  Future<ViewCoverageDto> viewCoverage(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  );

  /// Where to look instead when none of [folder]'s charts would draw in
  /// [area] at tile zoom [z]; null to stay.
  Future<PackViewDto?> packView(String folder, PackBoxDto area, int z);

  /// The card the chart shows at this view, if any: no charts loaded, or
  /// none here (the engine says from which zoom one is expected). Null while
  /// the charts are being read.
  Future<ChartCardKind?> chartCard(double lat, double lon, int z);

  /// A fresh id for a new chart group (made in Rust: no uuid package).
  String newChartGroupId();

  // Position.
  void pushFix(PositionFixDto fix);
  void setSimulator(SimConfigDto? cfg);
  PositionFixDto? lastFix();

  /// Whether [lastFix] is too old to be where the boat is now.
  bool positionIsOld();

  /// There is no [lastFix] at all though a route is followed or a MOB is on,
  /// for as long as makes a position old.
  bool positionMissing();

  /// Which colours to show now. The engine keeps no state for this: keep the
  /// `hand` choice and `savePlace` of the answer, and ask again after
  /// `checkInMs`.
  ColoursNowDto coloursNow(ColoursAskDto ask);

  /// The smoothed speed and course shown with the last fix.
  MotionDto lastMotion();

  /// The app is on screen (`true`) or not.
  void setAppVisible(bool visible);

  /// What the GPS source should do now.
  GpsRequestDto gpsRequest();

  /// Median seconds between device fixes (null until known).
  double? fixIntervalS();

  // Boat GPS.
  /// False on a phone or tablet: its own GPS is carried, so it never runs
  /// the anchor watch.
  bool anchorAllowed();
  bool? boatGps();
  void setBoatGps(bool v);

  // Magnetic variation.
  VariationDto variationAt(double lat, double lon);

  /// Range (nm) and initial true bearing between two places, worked out in
  /// the engine (Earth radius 3440.065 nm).
  RangeBearingDto rangeBearing(LatLonDto from, LatLonDto to);

  /// A true bearing at a place as a magnetic one (worked out in the engine
  /// with the variation there). Null in the blackout zone, unless the
  /// variation is manual.
  double? magneticBearing(double lat, double lon, double trueDeg);
  ModelInfoDto magneticModel();

  /// Use a `WMM.COF` the user picked. A bad file throws a [BridgeError] of
  /// kind `badFile` whose message names it.
  Future<ModelInfoDto> loadMagneticModel(String path);

  /// Back to the built-in model; deletes the user's file.
  Future<ModelInfoDto> removeMagneticModel();

  /// Null: automatic (from the model).
  double? manualVariation();

  /// East positive; null for automatic.
  Future<void> setManualVariation(double? varDeg);

  // Anchor watch.
  void armAnchor(LatLonDto? at, double radiusM);
  void disarmAnchor();
  AnchorStateDto anchorState();
  String? anchorRestoreError();
  AnchorConfigDto? anchorConfig();

  // Waypoints and routes.
  Future<void> saveWaypoint(WaypointDto w);

  /// What the chart draws for the marks in a box: every mark up to 300,
  /// clusters above that, grouped on cells [cellPx] wide at [zoom]. MOB
  /// marks are never clustered; the chart draws the followed route above
  /// the marks and their clusters. `west > east`
  /// means the box crosses 180°. There is no call for the whole list: the
  /// chart loads what is in view and the Marks page pages and searches in
  /// the engine.
  Future<MarksInViewDto> marksInView(
    double south,
    double west,
    double north,
    double east,
    double zoom,
    double cellPx,
  );

  /// One page of marks, with how many marks match [query] (a
  /// case-insensitive name search) in all. The newest first; with [near]
  /// the nearest first, else with [byName] by name.
  Future<MarkListDto> listMarksPage(
    int offset,
    int limit, {
    String? query,
    LatLonDto? near,
    bool byName = false,
  });
  Future<void> deleteWaypoint(String id);
  Future<void> saveRoute(RouteDto r);

  /// A route with its points. Async: a route can have 10,000 points.
  Future<RouteDto> getRoute(String id);

  /// One page of route summaries (no points) and the number of routes.
  Future<RouteListDto> listRoutesPage(int offset, int limit);
  Future<void> deleteRoute(String id);

  /// Give a route a new name (trimmed; blank is refused). A followed route
  /// keeps its place.
  Future<void> renameRoute(String id, String name);

  /// A name for a new route, after the marks at its ends, else [fallback];
  /// with a number if it is taken.
  Future<String> suggestRouteName(
    LatLonDto from,
    LatLonDto to,
    String fallback,
  );
  Future<void> activateRoute(String id);
  void deactivateRoute();
  FollowStatusDto? followStatus();
  String? activeRouteId();

  /// Index of the followed route's next point, with or without a fix.
  int? activeRouteNext();

  /// Make point [to] of the followed route the next one. Throws when
  /// [routeId] or its next point [from] is no longer what is followed, and
  /// during a MOB.
  Future<void> goToRoutePoint(String routeId, int from, int to);

  /// The followed route as the engine has it: its own copy, with the
  /// points it follows (they can differ from [getRoute]'s). Async: a route
  /// can be big.
  Future<RouteDto?> activeRoute();

  // Man overboard. Every call is sync, so a press is never queued behind
  // an async call.
  /// Press MOB. Never throws: a failed save shows in `saveError`.
  MobStateDto markMob();
  void silenceMob();
  void setMobTarget(String id);
  void moveMobMark(String id, LatLonDto to);

  /// Take back the last move of a mark. A mark first placed by hand goes
  /// back to pending. Throws when there is nothing to take back.
  void undoMobMove(String id);
  MobStateDto mobState();
  String? mobRestoreError();

  // The main data file (marks, routes, tracks). Safety features never
  // wait on it; the app shows why it is unusable.
  /// Why the main data file cannot be used, or null while it is open.
  DataStoreErrorDto? dataStoreError();

  /// Keep the damaged file as a `.bad` copy and start a new one.
  Future<void> startNewDataFile();

  /// A one-off note (a missing data file was replaced), once.
  String? takeDataNotice();

  /// A note about a followed route that came back after a restart.
  String? followNote();

  /// Clear the MOB, keeping its marks. [utcOffsetMin] is the device's offset
  /// from UTC (east positive): the saved marks are named in local time.
  Future<MobClearReportDto> clearMob(int utcOffsetMin);
  void resumeSuspendedRoute();
  void discardSuspendedRoute();

  // Tracks.
  Future<String> startTrack(String name);
  void stopTrack();
  String? recordingTrack();

  /// A track records, but no fix it could record has come for 15 s, or none
  /// at all.
  bool recordingPaused();

  /// Give a track a new name (trimmed; blank is refused). Recording goes on.
  Future<void> renameTrack(String id, String name);

  /// The newest [max] points of the track being recorded, oldest first;
  /// empty when none records.
  Future<List<TrackPointDto>> recordingPath(int max);
  // These three are async: a track can have millions of points, and a
  // sync call would freeze the UI isolate (and the MOB hold with it).
  Future<TrackDto> getTrack(String id);
  Future<List<TrackSummaryDto>> listTracks();
  Future<void> deleteTrack(String id);

  // GPX. All four calls are async: they read or write whole files. Paths,
  // not bytes. An unusable file is a [BridgeError] of kind `badFile`
  // whose message names it.

  /// What the file holds, with duplicates flagged (`skipReason`).
  Future<GpxPreviewDto> gpxPreview(String path);

  /// Import the items of [sel] (indexes from the preview). The engine
  /// sends `dataChanged` when something was imported.
  Future<GpxImportReportDto> gpxImport(String path, GpxSelectionDto sel);

  /// How many track points an export of [sel] holds, and whether that is
  /// more than Dhruva itself reads from one file (the engine owns the
  /// limit).
  Future<GpxExportCheckDto> gpxExportCheck(ExportSelectionDto sel);

  /// Write [sel] as GPX 1.1 to [path]. Returns how many marks or points
  /// were left out because their position could not be written.
  Future<int> gpxExport(ExportSelectionDto sel, String path);

  // Tides.

  /// The tide data sources: the user's files first, then the built-in
  /// ones. A source being (re)loaded has `loading` set.
  List<TideSourceDto> tideSources();

  /// Copy tide files (TCD, or IDX with its HARMONIC file) into the data
  /// folder and load them. Async: it copies files. The first failure is
  /// thrown after the other files were handled.
  Future<void> addTideFiles(List<String> paths);
  void removeTideSource(String key);
  void moveTideSource(String key, bool up);
  void setBuiltinTidesEnabled(String key, bool on);

  /// Stations in the box with their state at [atMs] (UTC ms), at most
  /// [max]. Async (ruling 9): never on the UI thread. A box with
  /// `west > east` crosses 180 degrees.
  Future<List<TideStationStateDto>> tideStationsIn(
    double south,
    double west,
    double north,
    double east,
    int atMs,
    int max,
  );

  /// The curve (a point every 10 minutes) and events of a station from
  /// [fromMs] to [toMs] (UTC ms). Async (ruling 9). A failure is a
  /// [BridgeError] whose message is the engine's text, e.g.
  /// "No prediction for 2200 in this data" (ruling 14). `pointsMs` is
  /// the bridge's strict Int64List: read the times through `.inner`.
  Future<TidePredictionDto> tidePrediction(String id, int fromMs, int toMs);

  /// The station at [atMs] with its next turn; throws when there is no
  /// prediction then.
  Future<TideNowDto> tideNow(String id, int atMs);

  /// The UTC start and end of a calendar day in the station's own zone.
  TideDayDto tideStationDay(String id, int year, int month, int day);

  // Plugins. The engine runs plugin code in a separate host process and
  // keeps everything a plugin gives (layers, panels, notices, drafts); the
  // app only shows it. Safety features never wait on any of this.
  //
  // Rule of the bridge (issue #50): a call that only reads memory, or sends
  // a message to the plugin system, is sync; one that reads or writes the
  // plugin database, a plugin file or a package is a Future.

  /// Every installed plugin and what it is doing. Reads manifests and
  /// measures data folders, so it is async.
  Future<List<PluginInfoDto>> plugins();

  /// Why plugins are off as a whole (no host, a bad plugin database, a
  /// phone that cannot run plugins), if they are.
  String? pluginsOffReason();

  /// Check a package (the bytes of a plugin file) and describe it for the
  /// install screen. A bad package is a [BridgeError] of kind badFile. The
  /// offer waits 10 minutes.
  Future<InstallOfferDto> pluginInspect(Uint8List package);

  /// Install or update what [pluginInspect] offered. [acceptNewKey] is
  /// needed only when the offer's trust is [TrustDto.differentKey], after
  /// the person has seen the warning. A version that is not newer never
  /// installs.
  Future<void> pluginInstall(
    int token, {
    required bool turnOn,
    bool acceptNewKey = false,
  });
  Future<void> pluginRemove(String id);
  Future<void> pluginSetOn(String id, bool on);

  /// Turn a plugin on again after strikes or a safe start.
  Future<void> pluginTurnOn(String id);

  /// Whether the master switch is on. Reads the plugin database.
  Future<bool> pluginsMasterOn();

  /// Whether "Plugins may use the internet" is on. Reads the plugin
  /// database.
  Future<bool> pluginsInternetOn();

  /// The master switch: off, no plugin runs.
  Future<void> pluginsSetMaster(bool on);

  /// "Plugins may use the internet".
  Future<void> pluginsSetInternet(bool on);
  Future<void> pluginRevoke(String id, PermissionDto p, bool revoked);
  Future<void> pluginMuteNotices(String id, bool muted);

  /// The settings page a running plugin described (a JSON schema), if any.
  String? pluginSettingsSchema(String id);

  /// The saved settings as JSON; what was never saved shows the page's
  /// defaults.
  Future<String> pluginSettings(String id);
  Future<void> pluginSetSettings(String id, String json);

  /// The current tree of a panel. Ask when a plugins event of kind
  /// [PluginEventKind.panelChanged] comes.
  UiNodeDto? pluginPanel(String id, String panel);

  /// The panels the running plugins offer; the Menu has a row for each.
  /// Ask again on a plugins event of kind [PluginEventKind.stateChanged].
  List<PluginPanelInfoDto> pluginPanels();

  /// A person acted in a panel widget.
  Future<void> pluginUi(String id, String panel, String node, UiActionDto a);

  /// A person pressed a panel button that says it saves a route (hint
  /// `saves`), showing [label]. The engine decides whether it counts.
  Future<void> pluginPressSave(
    String id,
    String panel,
    String node,
    String label,
  );
  Future<List<PluginLayerInfoDto>> pluginLayers();

  /// One tile of a plugin layer as a draw list whose colour ids index
  /// [pluginPalette]; null when it has nothing. The engine runs it on a
  /// pool of its own, so it never holds up chart tiles. Fails with
  /// invalidInput "plugin layers are busy" when too many wait: ask again,
  /// never keep it as an empty tile.
  Future<Uint8List?> pluginLayerTile(
    String plugin,
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
  );

  /// 16 colours (RGBA, 4 bytes each) a plugin draw list indexes.
  Uint8List pluginPalette(ColourModeDto mode);

  /// Tell the plugin system which colour mode is shown.
  void pluginSetColourMode(ColourModeDto mode);

  /// The row of a plugin layer under Layers; [opacity] is 0.1 to 1.
  Future<void> setPluginLayer(
    String plugin,
    String layer,
    bool on,
    double opacity,
  );

  // Field layers and the chart time (design §5.3). A
  // fieldsChanged event says when to read [fieldLayers] and [chartTimeSteps]
  // again: a field came, went or changed, or a layer was switched.

  /// The field layers plugins publish, drawn or not.
  Future<List<FieldLayerDto>> fieldLayers();

  /// The wash of a field layer's tile at [timeMs] (the chart time the tile
  /// is shown for; it is drawn at exactly that time, even if the chart time
  /// moves on before it is made): a PNG; null when it has none. May fail
  /// with invalidInput "plugin layers are busy": ask again.
  Future<FieldTileDto?> fieldWashTile(
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
    ColourModeDto mode,
    int timeMs,
  );

  /// The barbs, arrows, lines or numbers of a field layer's tile, a draw
  /// list whose colour ids index [fieldPalette]; else as [fieldWashTile].
  Future<FieldTileDto?> fieldMarksTile(
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
    ColourModeDto mode,
    int timeMs,
  );

  /// The colours of the marks' draw lists, RGBA.
  Uint8List fieldPalette(ColourModeDto mode);

  /// The sizes barbs and arrows are made with: the theme's.
  void setFieldMarkSizes(FieldMarkSizesDto sizes);

  /// The sprites of barbs and arrows, [scale] pixels to a logical one, for
  /// tiles asked at [pxPerMm].
  FieldGlyphsDto fieldGlyphs(ColourModeDto mode, double scale, double pxPerMm);

  /// The colour steps of a shaded layer, in the unit people read.
  Future<List<FieldLegendBandDto>> fieldLegend(
    String layer,
    ColourModeDto mode,
  );

  /// The moment the chart shows. Always now where there is no plugin
  /// system.
  ChartTimeDto chartTime();

  /// Move the chart time; null is now. It does nothing where there is no
  /// plugin system: read [chartTime] for what holds.
  void setChartTime(int? utcMs);

  /// The steps of the layers that are on, sorted.
  Future<List<int>> chartTimeSteps();

  /// What the shown fields say at a point (SI units).
  Future<List<PointValueDto>> fieldsAt(double lat, double lon);

  /// The buttons plugins put on the chart, in the order to show them. A
  /// chartButtonsChanged event says when to read them again.
  List<ChartButtonDto> pluginChartButtons();

  /// A person pressed a button on the chart.
  Future<void> pluginPressChartButton(String plugin, String id);

  /// The buttons running plugins have on a tapped place, in the order to
  /// show them.
  List<PlaceButtonDto> pluginPlaceButtons();

  /// A person pressed one of them, at [at] ([name]: the mark's, if they
  /// tapped one).
  Future<void> pluginPressPlace(
    String plugin,
    String command,
    LatLonDto at,
    String? name,
  );

  /// The box round what [plugin] has drawn in [layer]; `west > east`
  /// crosses 180 degrees. Null for a layer that is empty, unknown, switched
  /// off or not drawn.
  BoundsDto? pluginLayerBounds(String plugin, String layer);

  /// The row of a plugin's list that a tap at [at] means: the nearest
  /// feature of the layer the list names, within [radiusPx] at [zoom].
  Future<PanelPickDto?> pluginPickAt(
    LatLonDto at,
    double zoom,
    double radiusPx,
  );

  /// The times a panel is about (hints `time-from` and `time-to` on its
  /// root): while it is open the time bar runs between them. Null for a
  /// panel that says none, or a plugin that does not run.
  TimeSpanDto? pluginTimeSpan(String plugin, String panel);

  /// The chart time that a tap at [at] means: when the point of the panel's
  /// timed layer (hint `time-at`) within [radiusPx] at [zoom] is shown. The
  /// way between two points whose ranges follow on counts as the nearer
  /// one's.
  Future<int?> pluginTimeNear(
    String plugin,
    String panel,
    LatLonDto at,
    double zoom,
    double radiusPx,
  );

  /// The places of plugin panels that can be dragged on the chart (hint
  /// `chart`): not greyed out, of a running plugin, with their layer drawn.
  Future<List<PluginPlaceDto>> pluginPlaces();

  /// The value of the first of [fieldIds] with data at [boat], else at
  /// [mid], at the chart time.
  Future<FieldHereDto?> fieldHere(
    String plugin,
    List<String> fieldIds,
    LatLonDto? boat,
    LatLonDto mid,
  );

  /// The person's one switch for a plugin's fields, layers and buttons.
  /// True for a plugin whose drawing goes with its panel: it has none.
  bool pluginShown(String plugin);
  Future<void> setPluginShown(String plugin, bool on);

  /// Which plugin's panel the person has open (null: none).
  void setOpenPluginPanel(String? plugin);

  /// Whether what a plugin draws is on the chart now.
  bool pluginOnChart(String plugin);

  /// Whether a plugin's drawing goes with its panel.
  bool pluginGoesWithPanel(String plugin);

  /// The boxes of the fields a plugin has on the chart.
  List<GeoBoxDto> shownAreas(String plugin);

  /// Whether anything [plugin] draws on the chart touches the view, or it
  /// draws nothing. [west] to [east] run eastwards and may pass 180.
  bool pluginInView(
    String plugin,
    double west,
    double south,
    double east,
    double north,
  );

  /// The plugins whose shown fields have no data at [timeMs] for a place.
  List<FieldGapDto> fieldGaps(double lat, double lon, int timeMs);

  /// Proposals waiting for a yes, newest first. A quick read: the drafts
  /// have no points ([DraftDto.points] is empty, [DraftDto.pointCount] says
  /// how many); [draftPoints] gives the points of one.
  List<DraftDto> drafts();

  /// The points of one waiting draft. Empty if the draft is gone.
  Future<List<DraftPointDto>> draftPoints(String id);

  /// Apply a draft; [hash] is the [DraftDto.hash] the person saw.
  Future<void> approveDraft(String id, Uint8List hash);

  /// Save the route of a draftToSave event.
  Future<void> savePressedDraft(String id);

  /// Take back the last route [savePressedDraft] saved.
  Future<void> undoSavedDraft(String id);
  void dismissDraft(String id);

  /// The person picked a file for a plugin that asked ([req] of the
  /// pickFile event), or cancelled ([path] null).
  Future<void> pluginFilePicked(int req, String? path);
  void pluginCancelJob(String id, int job);

  /// The jobs people started in plugin panels, at most one a plugin: those
  /// that wait or run first, then the newest. Read again on a jobsChanged
  /// event.
  List<PluginJobDto> pluginJobs();

  /// The person is done with a job that ended: it leaves [pluginJobs].
  void pluginDismissJob(String id, int job);

  /// The app is in front (true) or in the background. Plugins pause in the
  /// background; none of it counts as a fault.
  void setForeground(bool fg);
}

/// [EngineApi] over the real engine through flutter_rust_bridge.
class BridgeEngineApi extends EngineApi {
  BridgeEngineApi._(this._engine);

  final DhruvaEngine _engine;

  /// Open the engine off the UI thread. `RustLib.init` must have run.
  ///
  /// [pluginHost] overrides where the plugin-host program is; leave it out
  /// to use the one that ships with the app ([defaultPluginHost]).
  /// [e2eChartSources] is for the end-to-end tests only (null in the app).
  static Future<BridgeEngineApi> open({
    required String dataDir,
    required List<String> chartDirs,
    bool storageLimited = false,
    List<String> libraryDirs = const [],
    String? pluginHost,
    String? e2eChartSources,
    int e2eFirstScanHoldS = 0,
  }) async => BridgeEngineApi._(
    e2eChartSources == null
        ? await DhruvaEngine.open(
            dataDir: dataDir,
            chartDirs: chartDirs,
            storageLimited: storageLimited,
            libraryDirs: libraryDirs,
            pluginHost: pluginHost ?? defaultPluginHost(),
          )
        // End-to-end tests only: see `e2eChartSources` in main.dart.
        : await DhruvaEngine.openForE2ETests(
            dataDir: dataDir,
            chartDirs: chartDirs,
            storageLimited: storageLimited,
            libraryDirs: libraryDirs,
            pluginHost: pluginHost ?? defaultPluginHost(),
            sourcesJson: e2eChartSources,
            firstScanHoldS: e2eFirstScanHoldS,
          ),
  );

  /// The plugin-host program next to the app: on Linux
  /// `<folder of the app>/lib/dhruva-plugin-host`. On Android the host is an
  /// isolated service the app starts itself, so there is no path: any
  /// non-null value turns plugins on and the engine ignores it. Null where
  /// plugins are off.
  static String? defaultPluginHost() {
    if (Platform.isLinux) {
      final dir = File(Platform.resolvedExecutable).parent.path;
      return '$dir/lib/dhruva-plugin-host';
    }
    if (Platform.isAndroid) return androidPluginHost;
    return null;
  }

  /// What `open` passes on Android, where the host has no file path.
  static const androidPluginHost = 'android-service';

  /// If the engine cannot start forwarding events (a BridgeError, or a
  /// Rust panic), the stream ends at once: the anchor watch treats that as
  /// unmonitored and sounds.
  ///
  /// A cancel finishes at once ([cancelAtOnce]): the bridge's own stream
  /// would wait for the engine's next event, which may never come.
  @override
  Stream<EngineEventDto> events() {
    try {
      // Called now, not on listen: the engine subscription is made here
      // and buffers until listened to.
      return cancelAtOnce(_engine.events());
    } catch (e) {
      debugPrint('Dhruva: no engine events: $e');
      return const Stream.empty();
    }
  }

  @override
  Future<ImportPlanDto> importPlan(
    String root,
    String name,
    String source,
    List<SourceEntryDto> entries,
  ) => _engine.importPlan(
    root: root,
    name: name,
    source: source,
    entries: entries,
  );
  @override
  Future<ImportPlanDto> importUpdatePlan(
    String root,
    String folder,
    String source,
    List<SourceEntryDto> entries,
  ) => _engine.importUpdatePlan(
    root: root,
    folder: folder,
    source: source,
    entries: entries,
  );
  @override
  Future<ImportPlanDto> importFilesPlan(
    String root,
    List<SourceEntryDto> entries,
  ) => _engine.importFilesPlan(root: root, entries: entries);
  @override
  Future<void> importStart(String id) => _engine.importStart(id: id);
  @override
  Future<void> importStop(String id) => _engine.importStop(id: id);
  @override
  Future<void> importCancel(String id) => _engine.importCancel(id: id);
  @override
  Future<ImportStateDto?> importState() => _engine.importState();
  @override
  Future<ImportPlanDto> importResumePlan(
    String id,
    List<SourceEntryDto> entries,
  ) => _engine.importResumePlan(id: id, entries: entries);
  @override
  Future<List<SourceEntryDto>> importStoppedEntries(String id) =>
      _engine.importStoppedEntries(id: id);
  @override
  Future<int> importDiscard(String id) async =>
      (await _engine.importDiscard(id: id)).toInt();
  @override
  Future<void> importAbort(String id) => _engine.importAbort(id: id);
  @override
  ImportReportDto? importReport(String id) => _engine.importReport(id: id);
  @override
  Future<List<LibrarySetDto>> librarySets() => _engine.librarySets();
  @override
  Future<int> removeLibrarySet(String path) async =>
      (await _engine.removeLibrarySet(path: path)).toInt();

  @override
  Future<List<SourceDto>> chartSources() => _engine.chartSources();
  @override
  Future<List<PlaceDto>> searchPlaces(String query) =>
      _engine.searchPlaces(query: query);
  @override
  Future<bool> refreshChartSources() => _engine.refreshChartSources();
  @override
  Future<PackCheckDto> checkPack(String sourceId, String packId) =>
      _engine.checkPack(sourceId: sourceId, packId: packId);
  @override
  Future<String> downloadPack(
    String sourceId,
    String packId, {
    required bool metered,
    bool replace = false,
    bool waitForWifi = false,
  }) => _engine.downloadPack(
    sourceId: sourceId,
    packId: packId,
    metered: metered,
    replace: replace,
    waitForWifi: waitForWifi,
  );
  @override
  Future<void> pauseDownload(String id) => _engine.pauseDownload(id: id);

  @override
  Future<void> pauseForTimeout(String id) => _engine.pauseForTimeout(id: id);

  @override
  Future<void> pauseForServiceRefused(String id) =>
      _engine.pauseForServiceRefused(id: id);
  @override
  Future<void> resumeDownload(
    String id, {
    required bool metered,
    bool replace = false,
  }) => _engine.resumeDownload(id: id, metered: metered, replace: replace);
  @override
  Future<void> cancelDownload(String id) => _engine.cancelDownload(id: id);
  @override
  Future<List<DownloadJobDto>> downloads() => _engine.downloads();
  @override
  Future<List<InstalledPackDto>> installedPacks() => _engine.installedPacks();
  @override
  Future<List<PackUpdateDto>> checkUpdates() => _engine.checkUpdates();
  @override
  Future<void> setMetered(bool metered) => _engine.setMetered(metered: metered);

  @override
  Future<TileDto> renderTile(int z, int x, int y, ColourModeDto mode) =>
      _engine.renderTile(z: z, x: x, y: y, mode: mode);
  @override
  List<String> chartDirs() => _engine.chartDirs();
  @override
  Future<List<ChartErrorDto>> setChartDirs(List<String> dirs) =>
      _engine.setChartDirs(dirs: dirs);
  @override
  Future<bool> setLibraryDirs(List<String> dirs, {bool rescan = false}) =>
      _engine.setLibraryDirs(dirs: dirs, rescan: rescan);
  @override
  Future<List<ChartErrorDto>> rebuildChartList() => _engine.rebuildChartList();
  @override
  List<ChartInfoDto> charts() => _engine.charts();
  @override
  List<ChartErrorDto> chartErrors() => _engine.chartErrors();

  /// The bridge sends z as a u8 and x, y as u32, keeping only the low
  /// bits, so a wrong tile could arrive as a right one. Check here, as the
  /// engine does.
  static void _checkTile(int z, int x, int y) {
    if (z < 0 || z > 22 || x < 0 || y < 0 || x >= 1 << z || y >= 1 << z) {
      throw BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'tile $z/$x/$y is off the world',
      );
    }
  }

  @override
  List<String> chartFolderOrder() => _engine.chartFolderOrder();

  @override
  Future<void> setChartFolderOrder(List<String> folders) =>
      _engine.setChartFolderOrder(folders: folders);

  @override
  List<ChartBandDto> chartBands() => _engine.chartBands();

  @override
  Future<TileDto?> renderBandTile(
    int band,
    int z,
    int x,
    int y,
    ColourModeDto mode,
  ) => _engine.renderBandTile(band: band, z: z, x: x, y: y, mode: mode);

  @override
  Future<Uint8List?> vectorBandTile(
    int band,
    int z,
    int x,
    int y,
    double pxPerMm,
  ) async {
    _checkTile(z, x, y);
    return _engine.vectorBandTile(
      band: band,
      z: z,
      x: x,
      y: y,
      pxPerMm: pxPerMm,
    );
  }

  @override
  Future<Uint8List?> vectorTile(int z, int x, int y, double pxPerMm) async {
    _checkTile(z, x, y);
    return _engine.vectorTile(z: z, x: x, y: y, pxPerMm: pxPerMm);
  }

  @override
  Future<ObjectsAtDto> objectsAt(
    double lat,
    double lon,
    double zoom,
    double radiusPx,
    double pxPerMm,
  ) async => _engine.objectsAt(
    lat: lat,
    lon: lon,
    zoom: zoom,
    radiusPx: radiusPx,
    pxPerMm: pxPerMm,
  );

  @override
  Future<List<LatLonDto>?> cm93AreaOutline(
    String key,
    double eastM,
    double northM,
  ) => _engine.cm93AreaOutline(key: key, eastM: eastM, northM: northM);

  @override
  Future<void> setCm93Offset(String key, double eastM, double northM) =>
      _engine.setCm93Offset(key: key, eastM: eastM, northM: northM);

  @override
  Uint8List s52Colours(ColourModeDto mode) => _engine.s52Colours(mode: mode);

  @override
  List<int> s52ShallowColours() => _engine.s52ShallowColours();
  @override
  Uint8List s52Atlas(ColourModeDto mode) => _engine.s52Atlas(mode: mode);
  @override
  List<S52SymbolDto> s52Symbols() => _engine.s52Symbols();
  @override
  S52SettingsDto s52Settings() => _engine.s52Settings();
  @override
  Future<void> setS52Settings(S52SettingsDto s) => _engine.setS52Settings(s: s);
  @override
  Future<void> saveS52Depths(S52SettingsDto s) => _engine.saveS52Depths(s: s);
  @override
  String? s52RestoreError() => _engine.s52RestoreError();

  @override
  Future<Uint8List> renderTileWithVectors(
    int z,
    int x,
    int y,
    ColourModeDto mode,
    double pxPerMm,
  ) async {
    _checkTile(z, x, y);
    return _engine.renderTileWithVectors(
      z: z,
      x: x,
      y: y,
      mode: mode,
      pxPerMm: pxPerMm,
    );
  }

  @override
  Future<List<ChartGroupDto>> listChartGroups() => _engine.listChartGroups();
  @override
  Future<void> saveChartGroup(ChartGroupDto g) => _engine.saveChartGroup(g: g);
  @override
  Future<void> deleteChartGroup(String id) => _engine.deleteChartGroup(id: id);
  @override
  String? activeChartGroup() => _engine.activeChartGroup();
  @override
  Future<void> setActiveChartGroup(String? id) =>
      _engine.setActiveChartGroup(id: id);
  @override
  List<ChartGroupDto> listAutoChartGroups() => _engine.listAutoChartGroups();
  @override
  bool autoChartGroupsOn() => _engine.autoChartGroupsOn();
  @override
  Future<void> setAutoChartGroupsOn(bool on) =>
      _engine.setAutoChartGroupsOn(on_: on);
  @override
  Future<ChartGroupDto> copyAutoChartGroup(String id) =>
      _engine.copyAutoChartGroup(id: id);
  @override
  GroupNoticeDto? takeGroupNotice() => _engine.takeGroupNotice();
  @override
  ChartNoticeDto? takeChartNotice() => _engine.takeChartNotice();
  @override
  Future<void> setChartOn(String path, bool on) =>
      _engine.setChartOn(path: path, on_: on);
  @override
  Future<void> setFolderOn(String folder, bool on) =>
      _engine.setFolderOn(folder: folder, on_: on);
  @override
  Future<void> renameChartFolder(String folder, String name) =>
      _engine.renameChartFolder(folder: folder, name: name);

  @override
  String chartFolderName(String folder) =>
      _engine.chartFolderName(folder: folder);
  @override
  bool anyChartSwitched() => _engine.anyChartSwitched();
  @override
  List<String> switchedOffCharts() => _engine.switchedOffCharts();
  @override
  List<ChartHereDto> chartsHere(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) => _engine.chartsHere(
    lat: lat,
    lon: lon,
    south: south,
    west: west,
    north: north,
    east: east,
    z: z,
  );
  @override
  Future<Map<String, String>> chartsUnder(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) => _engine.chartsUnder(
    lat: lat,
    lon: lon,
    south: south,
    west: west,
    north: north,
    east: east,
    z: z,
  );
  @override
  Future<Map<String, String>> chartPlaces(String folder) =>
      _engine.chartPlaces(folder: folder);
  @override
  bool overlayPacksOn() => _engine.overlayPacksOn();
  @override
  Future<TileDto?> renderOverlayTile(int z, int x, int y, ColourModeDto mode) =>
      _engine.renderOverlayTile(z: z, x: x, y: y, mode: mode);
  @override
  int chartDetail() => _engine.chartDetail();
  @override
  Future<void> setChartDetail(int d) async {
    // The bridge sends an i8 and keeps only the low 8 bits, so 256 would
    // arrive as 0. Check here, as the engine does.
    if (d < -5 || d > 5) {
      throw BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'chart detail $d is outside -5..=5',
      );
    }
    await _engine.setChartDetail(d: d);
  }

  @override
  List<String> hiddenCharts() => _engine.hiddenCharts();
  @override
  Future<void> setChartHidden(String path, bool hidden) =>
      _engine.setChartHidden(path: path, hidden: hidden);
  @override
  Future<bool> groupCovers(String? id, double lat, double lon) =>
      _engine.groupCovers(id: id, lat: lat, lon: lon);
  @override
  Future<ViewCoverageDto> viewCoverage(
    double lat,
    double lon,
    double south,
    double west,
    double north,
    double east,
    int z,
  ) => _engine.viewCoverage(
    lat: lat,
    lon: lon,
    south: south,
    west: west,
    north: north,
    east: east,
    z: z,
  );
  @override
  Future<PackViewDto?> packView(String folder, PackBoxDto area, int z) =>
      _engine.packView(folder: folder, area: area, z: z);
  @override
  Future<ChartCardKind?> chartCard(double lat, double lon, int z) =>
      _engine.chartCard(lat: lat, lon: lon, z: z);
  @override
  String newChartGroupId() => rust.newChartGroupId();

  @override
  void pushFix(PositionFixDto fix) => _engine.pushFix(fix: fix);

  /// Throws [BridgeError] (invalidInput) for a speed below 0, a course
  /// outside 0 to 360 or a start off the globe; nothing changes then.
  @override
  void setSimulator(SimConfigDto? cfg) {
    _engine.setSimulator(cfg: cfg);
    simConfig = cfg;
    simulating.value = cfg != null;
  }

  @override
  PositionFixDto? lastFix() => _engine.lastFix();

  @override
  bool positionIsOld() => _engine.positionIsOld();

  @override
  bool positionMissing() => _engine.positionMissing();

  @override
  ColoursNowDto coloursNow(ColoursAskDto ask) => _engine.coloursNow(ask: ask);

  @override
  MotionDto lastMotion() => _engine.lastMotion();

  @override
  void setAppVisible(bool visible) => _engine.setAppVisible(visible: visible);

  @override
  GpsRequestDto gpsRequest() => _engine.gpsRequest();

  @override
  double? fixIntervalS() => _engine.fixIntervalS();

  @override
  bool anchorAllowed() => _engine.anchorAllowed();
  @override
  bool? boatGps() => _engine.boatGps();
  @override
  void setBoatGps(bool v) => _engine.setBoatGps(v: v);

  @override
  VariationDto variationAt(double lat, double lon) =>
      _engine.variationAt(lat: lat, lon: lon);
  @override
  RangeBearingDto rangeBearing(LatLonDto from, LatLonDto to) =>
      _engine.rangeBearing(from: from, to: to);
  @override
  double? magneticBearing(double lat, double lon, double trueDeg) =>
      _engine.magneticBearing(lat: lat, lon: lon, trueDeg: trueDeg);
  @override
  ModelInfoDto magneticModel() => _engine.magneticModel();
  @override
  Future<ModelInfoDto> loadMagneticModel(String path) =>
      _engine.loadMagneticModel(path: path);
  @override
  Future<ModelInfoDto> removeMagneticModel() => _engine.removeMagneticModel();
  @override
  double? manualVariation() => _engine.manualVariation();
  @override
  Future<void> setManualVariation(double? varDeg) =>
      _engine.setManualVariation(varDeg: varDeg);

  @override
  void armAnchor(LatLonDto? at, double radiusM) =>
      _engine.armAnchor(at: at, radiusM: radiusM);
  @override
  void disarmAnchor() => _engine.disarmAnchor();
  @override
  AnchorStateDto anchorState() => _engine.anchorState();
  @override
  String? anchorRestoreError() => _engine.anchorRestoreError();
  @override
  AnchorConfigDto? anchorConfig() => _engine.anchorConfig();

  @override
  Future<void> saveWaypoint(WaypointDto w) => _engine.saveWaypoint(w: w);
  @override
  Future<MarksInViewDto> marksInView(
    double south,
    double west,
    double north,
    double east,
    double zoom,
    double cellPx,
  ) => _engine.marksInView(
    south: south,
    west: west,
    north: north,
    east: east,
    zoom: zoom,
    cellPx: cellPx,
  );
  @override
  Future<MarkListDto> listMarksPage(
    int offset,
    int limit, {
    String? query,
    LatLonDto? near,
    bool byName = false,
  }) => _engine.listMarksPage(
    offset: offset,
    limit: limit,
    query: query,
    near: near,
    byName: byName,
  );
  @override
  Future<void> deleteWaypoint(String id) => _engine.deleteWaypoint(id: id);
  @override
  Future<void> saveRoute(RouteDto r) => _engine.saveRoute(r: r);
  @override
  Future<RouteDto> getRoute(String id) => _engine.getRoute(id: id);
  @override
  Future<RouteListDto> listRoutesPage(int offset, int limit) =>
      _engine.listRoutesPage(offset: offset, limit: limit);
  @override
  Future<void> deleteRoute(String id) => _engine.deleteRoute(id: id);
  @override
  Future<void> renameRoute(String id, String name) =>
      _engine.renameRoute(id: id, name: name);
  @override
  Future<String> suggestRouteName(
    LatLonDto from,
    LatLonDto to,
    String fallback,
  ) => _engine.suggestRouteName(from: from, to: to, fallback: fallback);
  @override
  Future<void> activateRoute(String id) => _engine.activateRoute(id: id);
  @override
  void deactivateRoute() => _engine.deactivateRoute();
  @override
  FollowStatusDto? followStatus() => _engine.followStatus();
  @override
  String? activeRouteId() => _engine.activeRouteId();
  @override
  int? activeRouteNext() => _engine.activeRouteNext();
  @override
  Future<void> goToRoutePoint(String routeId, int from, int to) =>
      _engine.goToRoutePoint(route: routeId, from: from, to: to);
  @override
  Future<RouteDto?> activeRoute() => _engine.activeRoute();

  @override
  MobStateDto markMob() => _engine.markMob();
  @override
  void silenceMob() => _engine.silenceMob();
  @override
  void setMobTarget(String id) => _engine.setMobTarget(id: id);
  @override
  void moveMobMark(String id, LatLonDto to) =>
      _engine.moveMobMark(id: id, to: to);
  @override
  void undoMobMove(String id) => _engine.undoMobMove(id: id);
  @override
  MobStateDto mobState() => _engine.mobState();
  @override
  String? mobRestoreError() => _engine.mobRestoreError();
  @override
  DataStoreErrorDto? dataStoreError() => _engine.dataStoreError();
  @override
  Future<void> startNewDataFile() => _engine.startNewDataFile();
  @override
  String? takeDataNotice() => _engine.takeDataNotice();
  @override
  String? followNote() => _engine.followNote();
  @override
  Future<MobClearReportDto> clearMob(int utcOffsetMin) =>
      _engine.clearMob(utcOffsetMin: utcOffsetMin);
  @override
  void resumeSuspendedRoute() => _engine.resumeSuspendedRoute();
  @override
  void discardSuspendedRoute() => _engine.discardSuspendedRoute();

  @override
  Future<String> startTrack(String name) => _engine.startTrack(name: name);
  @override
  void stopTrack() => _engine.stopTrack();
  @override
  String? recordingTrack() => _engine.recordingTrack();
  @override
  bool recordingPaused() => _engine.recordingPaused();
  @override
  Future<void> renameTrack(String id, String name) =>
      _engine.renameTrack(id: id, name: name);
  @override
  Future<List<TrackPointDto>> recordingPath(int max) =>
      _engine.recordingPath(max: max);
  @override
  Future<TrackDto> getTrack(String id) => _engine.getTrack(id: id);
  @override
  Future<List<TrackSummaryDto>> listTracks() => _engine.listTracks();
  @override
  Future<void> deleteTrack(String id) => _engine.deleteTrack(id: id);

  @override
  Future<GpxPreviewDto> gpxPreview(String path) =>
      _engine.gpxPreview(path: path);
  @override
  Future<GpxImportReportDto> gpxImport(String path, GpxSelectionDto sel) =>
      _engine.gpxImport(path: path, sel: sel);
  @override
  Future<GpxExportCheckDto> gpxExportCheck(ExportSelectionDto sel) =>
      _engine.gpxExportCheck(sel: sel);
  @override
  Future<int> gpxExport(ExportSelectionDto sel, String path) =>
      _engine.gpxExport(sel: sel, path: path);

  @override
  List<TideSourceDto> tideSources() => _engine.tideSources();
  @override
  Future<void> addTideFiles(List<String> paths) =>
      _engine.addTideFiles(paths: paths);
  @override
  void removeTideSource(String key) => _engine.removeTideSource(key: key);
  @override
  void moveTideSource(String key, bool up) =>
      _engine.moveTideSource(key: key, up: up);
  @override
  void setBuiltinTidesEnabled(String key, bool on) =>
      _engine.setBuiltinTidesEnabled(key: key, on_: on);

  /// The bridge sends `max` as an i32 and keeps only the low 32 bits, so
  /// check the range here.
  @override
  Future<List<TideStationStateDto>> tideStationsIn(
    double south,
    double west,
    double north,
    double east,
    int atMs,
    int max,
  ) {
    if (max < 0 || max > 0x7fffffff) {
      throw BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'bad station count $max',
      );
    }
    return _engine.tideStationsIn(
      south: south,
      west: west,
      north: north,
      east: east,
      atMs: atMs,
      max: max,
    );
  }

  @override
  Future<TidePredictionDto> tidePrediction(String id, int fromMs, int toMs) =>
      _engine.tidePrediction(id: id, fromMsUtc: fromMs, toMsUtc: toMs);

  @override
  Future<TideNowDto> tideNow(String id, int atMs) =>
      _engine.tideNow(id: id, atMsUtc: atMs);

  @override
  TideDayDto tideStationDay(String id, int year, int month, int day) {
    if (year < -0x80000000 ||
        year > 0x7fffffff ||
        month < 1 ||
        month > 12 ||
        day < 1 ||
        day > 31) {
      throw BridgeError(
        kind: BridgeErrorKind.invalidInput,
        message: 'bad date $year-$month-$day',
      );
    }
    return _engine.tideStationDay(id: id, year: year, month: month, day: day);
  }

  @override
  Future<List<PluginInfoDto>> plugins() => _engine.plugins();
  @override
  String? pluginsOffReason() => _engine.pluginsOffReason();
  @override
  Future<InstallOfferDto> pluginInspect(Uint8List package) =>
      _engine.pluginInspect(package: package);
  @override
  Future<void> pluginInstall(
    int token, {
    required bool turnOn,
    bool acceptNewKey = false,
  }) => _engine.pluginInstall(
    token: token,
    turnOn: turnOn,
    acceptNewKey: acceptNewKey,
  );
  @override
  Future<void> pluginRemove(String id) => _engine.pluginRemove(id: id);
  @override
  Future<void> pluginSetOn(String id, bool on) =>
      _engine.pluginSetOn(id: id, on_: on);
  @override
  Future<void> pluginTurnOn(String id) => _engine.pluginTurnOn(id: id);
  @override
  Future<bool> pluginsMasterOn() => _engine.pluginsMasterOn();

  @override
  Future<bool> pluginsInternetOn() => _engine.pluginsInternetOn();

  @override
  Future<void> pluginsSetMaster(bool on) => _engine.pluginsSetMaster(on_: on);
  @override
  Future<void> pluginsSetInternet(bool on) =>
      _engine.pluginsSetInternet(on_: on);
  @override
  Future<void> pluginRevoke(String id, PermissionDto p, bool revoked) =>
      _engine.pluginRevoke(id: id, permission: p, revoked: revoked);
  @override
  Future<void> pluginMuteNotices(String id, bool muted) =>
      _engine.pluginMuteNotices(id: id, muted: muted);
  @override
  String? pluginSettingsSchema(String id) =>
      _engine.pluginSettingsSchema(id: id);
  @override
  Future<String> pluginSettings(String id) => _engine.pluginSettings(id: id);
  @override
  Future<void> pluginSetSettings(String id, String json) =>
      _engine.pluginSetSettings(id: id, json: json);
  @override
  UiNodeDto? pluginPanel(String id, String panel) =>
      _engine.pluginPanel(id: id, panel: panel);
  @override
  Future<void> pluginUi(String id, String panel, String node, UiActionDto a) =>
      _engine.pluginUi(id: id, panel: panel, node: node, action: a);

  @override
  Future<void> pluginPressSave(
    String id,
    String panel,
    String node,
    String label,
  ) => _engine.pluginPressSave(
    plugin: id,
    panel: panel,
    node: node,
    label: label,
  );
  @override
  List<PluginPanelInfoDto> pluginPanels() => _engine.pluginPanels();

  @override
  Future<List<PluginLayerInfoDto>> pluginLayers() => _engine.pluginLayers();

  @override
  Future<Uint8List?> pluginLayerTile(
    String plugin,
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
  ) async {
    _checkTile(z, x, y);
    return _engine.pluginLayerTile(
      plugin: plugin,
      layer: layer,
      z: z,
      x: x,
      y: y,
      pxPerMm: pxPerMm,
    );
  }

  @override
  Uint8List pluginPalette(ColourModeDto mode) =>
      _engine.pluginPalette(mode: mode);
  @override
  void pluginSetColourMode(ColourModeDto mode) =>
      _engine.pluginSetColourMode(mode: mode);
  @override
  Future<void> setPluginLayer(
    String plugin,
    String layer,
    bool on,
    double opacity,
  ) => _engine.setPluginLayer(
    plugin: plugin,
    layer: layer,
    on_: on,
    opacity: opacity,
  );
  @override
  Future<List<FieldLayerDto>> fieldLayers() => _engine.fieldLayers();
  @override
  Future<FieldTileDto?> fieldWashTile(
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
    ColourModeDto mode,
    int timeMs,
  ) async {
    _checkTile(z, x, y);
    return _engine.fieldWashTile(
      layer: layer,
      z: z,
      x: x,
      y: y,
      pxPerMm: pxPerMm,
      mode: mode,
      timeMs: timeMs,
    );
  }

  @override
  Future<FieldTileDto?> fieldMarksTile(
    String layer,
    int z,
    int x,
    int y,
    double pxPerMm,
    ColourModeDto mode,
    int timeMs,
  ) async {
    _checkTile(z, x, y);
    return _engine.fieldMarksTile(
      layer: layer,
      z: z,
      x: x,
      y: y,
      pxPerMm: pxPerMm,
      mode: mode,
      timeMs: timeMs,
    );
  }

  @override
  Uint8List fieldPalette(ColourModeDto mode) =>
      _engine.fieldPalette(mode: mode);
  @override
  void setFieldMarkSizes(FieldMarkSizesDto sizes) =>
      _engine.setFieldMarkSizes(sizes: sizes);
  @override
  FieldGlyphsDto fieldGlyphs(
    ColourModeDto mode,
    double scale,
    double pxPerMm,
  ) => _engine.fieldGlyphs(mode: mode, scale: scale, pxPerMm: pxPerMm);

  @override
  Future<List<FieldLegendBandDto>> fieldLegend(
    String layer,
    ColourModeDto mode,
  ) => _engine.fieldLegend(layer: layer, mode: mode);
  @override
  ChartTimeDto chartTime() => _engine.chartTime();
  @override
  void setChartTime(int? utcMs) => _engine.setChartTime(utcMs: utcMs);
  @override
  Future<List<int>> chartTimeSteps() async =>
      (await _engine.chartTimeSteps()).inner.toList();
  @override
  Future<List<PointValueDto>> fieldsAt(double lat, double lon) =>
      _engine.fieldsAt(latDeg: lat, lonDeg: lon);

  @override
  List<ChartButtonDto> pluginChartButtons() => _engine.pluginChartButtons();

  @override
  Future<void> pluginPressChartButton(String plugin, String id) =>
      _engine.pluginPressChartButton(plugin: plugin, id: id);

  @override
  List<PlaceButtonDto> pluginPlaceButtons() => _engine.pluginPlaceButtons();

  @override
  Future<void> pluginPressPlace(
    String plugin,
    String command,
    LatLonDto at,
    String? name,
  ) => _engine.pluginPressPlace(
    plugin: plugin,
    command: command,
    at: at,
    name: name,
  );

  @override
  BoundsDto? pluginLayerBounds(String plugin, String layer) =>
      _engine.pluginLayerBounds(plugin: plugin, layer: layer);

  @override
  Future<PanelPickDto?> pluginPickAt(
    LatLonDto at,
    double zoom,
    double radiusPx,
  ) => _engine.pluginPickAt(at: at, zoom: zoom, radiusPx: radiusPx);

  @override
  TimeSpanDto? pluginTimeSpan(String plugin, String panel) =>
      _engine.pluginTimeSpan(plugin: plugin, panel: panel);

  @override
  Future<int?> pluginTimeNear(
    String plugin,
    String panel,
    LatLonDto at,
    double zoom,
    double radiusPx,
  ) => _engine.pluginTimeNear(
    plugin: plugin,
    panel: panel,
    at: at,
    zoom: zoom,
    radiusPx: radiusPx,
  );

  @override
  Future<List<PluginPlaceDto>> pluginPlaces() => _engine.pluginPlaces();

  @override
  Future<FieldHereDto?> fieldHere(
    String plugin,
    List<String> fieldIds,
    LatLonDto? boat,
    LatLonDto mid,
  ) => _engine.fieldHere(
    plugin: plugin,
    fieldIds: fieldIds,
    boat: boat,
    mid: mid,
  );

  @override
  bool pluginShown(String plugin) => _engine.pluginShown(plugin: plugin);

  @override
  void setOpenPluginPanel(String? plugin) =>
      _engine.setOpenPluginPanel(plugin: plugin);

  @override
  bool pluginOnChart(String plugin) => _engine.pluginOnChart(plugin: plugin);

  @override
  bool pluginGoesWithPanel(String plugin) =>
      _engine.pluginGoesWithPanel(plugin: plugin);

  @override
  Future<void> setPluginShown(String plugin, bool on) =>
      _engine.setPluginShown(plugin: plugin, on_: on);

  @override
  List<GeoBoxDto> shownAreas(String plugin) =>
      _engine.shownAreas(plugin: plugin);

  @override
  bool pluginInView(
    String plugin,
    double west,
    double south,
    double east,
    double north,
  ) => _engine.pluginInView(
    plugin: plugin,
    west: west,
    south: south,
    east: east,
    north: north,
  );
  @override
  List<FieldGapDto> fieldGaps(double lat, double lon, int timeMs) =>
      _engine.fieldGaps(lat: lat, lon: lon, timeMs: timeMs);
  @override
  List<DraftDto> drafts() => _engine.drafts();
  @override
  Future<List<DraftPointDto>> draftPoints(String id) =>
      _engine.draftPoints(id: id);
  @override
  Future<void> approveDraft(String id, Uint8List hash) =>
      _engine.approveDraft(id: id, hash: hash);

  @override
  Future<void> savePressedDraft(String id) => _engine.savePressedDraft(id: id);

  @override
  Future<void> undoSavedDraft(String id) => _engine.undoSavedDraft(id: id);
  @override
  void dismissDraft(String id) => _engine.dismissDraft(id: id);
  @override
  Future<void> pluginFilePicked(int req, String? path) =>
      _engine.pluginFilePicked(req: req, path: path);
  @override
  void pluginCancelJob(String id, int job) =>
      _engine.pluginCancelJob(id: id, job: job);
  @override
  List<PluginJobDto> pluginJobs() => _engine.pluginJobs();
  @override
  void pluginDismissJob(String id, int job) =>
      _engine.pluginDismissJob(id: id, job: job);
  @override
  void setForeground(bool fg) => _engine.setForeground(fg: fg);
}
