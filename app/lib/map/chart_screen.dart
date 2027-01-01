// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../anchor/alarm_service.dart' show alarmLimitation;
import '../anchor/anchor_sheet.dart';
import '../anchor/anchor_watch.dart';
import '../downloads/area_offer.dart';
import '../downloads/download_screen.dart';
import '../downloads/downloads_controller.dart';
import '../downloads/find_place_screen.dart';
import '../downloads/get_charts_screen.dart';
import '../downloads/network_state.dart';
import '../downloads/pack_credit.dart';
import '../engine/engine_api.dart';
import '../engine/ids.dart';
import '../gps/gps_off.dart';
import '../gpx/gpx_actions.dart';
import '../layout/chart_panel.dart';
import '../layout/chart_panel_size.dart';
import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../layout/wide.dart';
import '../routes/follow_line.dart';
import '../routes/route_edit_mode.dart';
import '../routes/routes_screen.dart';
import '../routes/shown_route_bar.dart';
import '../routes/leg_text.dart';
import '../settings/gps_settings_page.dart';
import '../settings/my_charts_page.dart';
import '../settings/chart_import_controller.dart';
import '../settings/chart_view.dart';
import '../settings/colours.dart';
import '../settings/s52_settings_store.dart' show s52StripText;
import '../settings/settings_deps.dart';
import '../settings/settings_platform.dart';
import '../settings/settings_screen.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../tides/tide_layer.dart';
import '../tides/tide_panel.dart';
import '../tides/tide_prefs.dart';
import '../tides/tide_refresh.dart';
import '../widgets/dhruva_sheet.dart';
import '../tracks/live_track.dart';
import '../tracks/recording_chip.dart';
import '../tracks/tracks_screen.dart';
import '../marks/mark_here.dart';
import '../marks/marks_screen.dart';
import '../plugins/draft_sheet.dart';
import '../plugins/drafts_strip.dart';
import '../plugins/field_layer.dart';
import '../plugins/time_bar.dart';
import '../plugins/chart_buttons.dart';
import '../plugins/field_edge.dart';
import '../plugins/field_format.dart';
import '../plugins/panel_rows.dart';
import '../plugins/job_chips.dart';
import '../plugins/notice_banner.dart';
import '../plugins/notice_sound.dart';
import '../plugins/area_pick.dart';
import '../plugins/panel_units.dart';
import '../plugins/panel_fit.dart';
import '../plugins/panel_time.dart';
import '../plugins/panel_view.dart';
import '../plugins/plugin_icon.dart';
import '../plugins/view_area.dart';
import '../plugins/panel_widgets.dart' show canPickPlace, panelLabel;
import '../plugins/place_drag.dart';
import '../plugins/place_fields.dart';
import '../plugins/mark_pick.dart';
import '../plugins/place_pick.dart';
import '../plugins/plugin_file_pick.dart';
import '../plugins/plugin_layer.dart';
import '../mob/mob_button.dart';
import '../mob/mob_text.dart' show mobPositionText, mobShownPosition, mobTarget;
import '../mob/mob_watch.dart';
import '../widgets/app_text.dart';
import '../widgets/bearing_text.dart';
import '../widgets/data_store_strip.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../widgets/position_panel.dart';
import '../widgets/position_text.dart';
import '../widgets/page_strips.dart';
import '../widgets/side_strips.dart';
import '../widgets/simulator_banner.dart';
import 'bounds.dart';
import 'chart_look_panel.dart';
import 'chart_objects_sheet.dart';
import 'chart_sheet.dart';
import 'chart_card.dart';
import 'first_charts_card.dart';
import 'first_start.dart';
import 'cm93_offset_sheet.dart';
import 'engine_tile_provider.dart';
import 'map_buttons.dart';
import 'message_bar.dart';
import 'main_menu.dart';
import 'overlays.dart';
import 'place_mark_panel.dart';
import 'place_menu.dart';
import 'tap_marker.dart';
import 'tile_updates.dart';
import 'trackpad_zoom.dart';
import 'vector/draw_list.dart' show logicalPxPerMm;
import 'vector/danger_marks.dart';
import 'vector/vector_layer.dart';

export '../widgets/simulator_banner.dart';

/// The main screen: a full-screen chart with the boat, big instrument
/// numbers along the bottom and a few large buttons. No menu bar, no
/// toolbar of small icons.
class ChartScreen extends StatefulWidget {
  const ChartScreen({
    super.key,
    required this.api,
    required this.watch,
    required this.mob,
    required this.mode,
    required this.modeListenable,
    required this.onSetMode,
    this.colours,
    required this.sizeListenable,
    required this.onSetSize,
    this.bearingsListenable,
    this.onSetBearings,
    this.settingsPlatform,
    required this.foldedListenable,
    required this.onSetFolded,
    this.sidebarFoldedListenable,
    this.onSetSidebarFolded,
    this.holdHintSeen = false,
    this.onHoldHintShown,
    this.mapController,
    this.initialView,
    this.onViewChanged,
    this.gpsOff,
    this.onTurnOnGps,
    this.tidePrefs,
    this.gpxFiles,
    this.openedGpx,
    this.noticeSound,
    this.chartImport,
    this.downloads,
    this.network,
    this.strips,
  });

  /// How the app shows the chart's safety strips above a full page (#124).
  /// None in tests that build the chart alone.
  final ChartStripsLink? strips;

  /// Where the chart opens when there is no fix: the place it was last
  /// looking at. The whole world when null (a first run).
  final ChartView? initialView;

  /// Told (a moment after the chart stops moving) where it is looking, to
  /// be saved for the next launch.
  final ValueChanged<ChartView>? onViewChanged;

  /// The files GPX needs (picker, cache); the real ones when null.
  final GpxFiles? gpxFiles;

  /// The sound of a plugin notice (its own player, never the alarm's); the
  /// real one when null.
  final NoticeSound? noticeSound;

  /// GPX files opened from outside, already copied to the cache.
  final Stream<OpenedFile>? openedGpx;

  /// The app's one chart import (Android); handed to the settings screen.
  final ChartImportController? chartImport;

  /// Get charts: the downloads and the network. Without them Settings and
  /// the chart sheet offer no "Get charts".
  final DownloadsController? downloads;
  final NetworkState? network;

  final EngineApi api;

  /// Why the device GPS is off, if it is: shown above the chart.
  final ValueListenable<GpsOff?>? gpsOff;

  /// The GPS strip's "Turn on" and "Settings" (DeviceGps.turnOn).
  final FutureOr<void> Function()? onTurnOnGps;

  /// The app-wide anchor watch (owned by DhruvaApp).
  final AnchorWatch watch;

  /// The app-wide MOB watch (owned by DhruvaApp).
  final MobWatch mob;

  final ColourModeDto mode;

  /// The same colour mode as a listenable, for pages that stay open while
  /// it changes, and the way to set it directly.
  final ValueListenable<ColourModeDto> modeListenable;
  final ValueChanged<ColourModeDto> onSetMode;

  /// The colour choice; null where a test gives only the mode.
  final ColoursController? colours;

  /// The Size choice, for Settings, and the way to set it.
  final ValueListenable<UiSize> sizeListenable;
  final ValueChanged<UiSize> onSetSize;

  /// The Bearings choice (True, Magnetic or Both) and the way to change it.
  final ValueListenable<BearingMode>? bearingsListenable;
  final ValueChanged<BearingMode>? onSetBearings;

  /// What Settings asks of the device, and the file picker a plugin's file
  /// request opens; the real one when null (tests).
  final SettingsPlatform? settingsPlatform;

  /// Whether the instrument strip is folded (Compact only), and the way to
  /// fold or unfold it.
  final ValueListenable<bool> foldedListenable;
  final ValueChanged<bool> onSetFolded;

  /// Whether the sidebar (wide windows) is folded, and the way to fold or
  /// open it. The chart keeps its own when null (tests).
  final ValueListenable<bool>? sidebarFoldedListenable;
  final ValueChanged<bool>? onSetSidebarFolded;

  /// The first tap on open water says how to get more; [onHoldHintShown]
  /// keeps that it did.
  final bool holdHintSeen;
  final VoidCallback? onHoldHintShown;
  final MapController? mapController;

  /// The tide preferences (the app owns them); defaults if none.
  final TidePrefsController? tidePrefs;

  /// The zoom when the chart opens on a fix.
  static const fixZoom = 9.0;

  /// How long the chart rests before its view is saved.
  static const viewSaveDelay = Duration(seconds: 1);

  @override
  State<ChartScreen> createState() => _ChartScreenState();
}

class _ChartScreenState extends State<ChartScreen> {
  late final MapController _map = widget.mapController ?? MapController();

  /// One tile provider per raster band, made when the bands are read.
  final _bandTiles = <int, EngineTileProvider>{};
  StreamSubscription<EngineEventDto>? _sub;
  StreamSubscription<OpenedFile>? _openedSub;
  late final GpxFiles _gpx = widget.gpxFiles ?? const DefaultGpxFiles();
  bool _mapReady = false;
  final _ownBearings = ValueNotifier(BearingMode.trueOnly);
  late final TidePrefsController _tidePrefs =
      widget.tidePrefs ?? TidePrefsController();

  /// How tall the time bar is, for the chart it leaves behind.
  final _timeBarKey = GlobalKey();

  /// The chart time and the field layers: the time bar, the field
  /// layers on the chart, the plugin layers, the tides and a tapped place
  /// follow it.
  late final ChartTimeController _chartTime = ChartTimeController(
    api: widget.api,
    units: () => PanelUnits.fromPrefs(_tidePrefs.value),
    place: () {
      final at = _mapReady ? _map.camera.center : _startCentre;
      return LatLonDto(lat: at.latitude, lon: at.longitude);
    },
  );

  /// The chart came to rest: where the data ends is read again.
  Timer? _gapsSettle;
  String? _tidePanelId; // the station in the side panel

  /// The plugin panel beside the chart, if one is open (never together with
  /// a tide panel).
  ({String plugin, String panel})? _pluginSide;

  /// The person opened the menu again beside [_pluginSide]'s panel.
  bool _menuBesidePanel = false;

  /// The sidebar is on screen and not folded, as last laid out.
  bool _sidebarOpen = false;

  /// Whether that panel is really beside the chart (there may be no room).
  final _sideShown = ValueNotifier<bool>(false);

  /// The open plugin panel's way one page back, if it has one.
  final _panelBack = PanelBack();

  /// Counts the plugin panels opened over the chart, so that only the one
  /// still there is tidied up after.
  int _sheets = 0;

  /// When a person last pressed something of a plugin's, and the plugins
  /// whose panel they have closed since: a late `open-panel` is not wanted.
  final Map<String, DateTime> _lastPress = {};
  final Set<String> _closedByPerson = {};
  static const _openPanelAfterClose = Duration(seconds: 2);

  /// Presses that may still open the file picker, by plugin: one picker for
  /// each, and only soon after it.
  final Map<String, DateTime> _filePress = {};
  static const _pickFileAfterPress = Duration(seconds: 3);

  /// Chips of jobs that showed fields, waiting to go by themselves.
  final Map<(String, int), Timer> _shownChips = {};
  static const _shownChipStays = Duration(seconds: 4);

  /// The plugins' long jobs, for the chips on the chart.
  List<PluginJobDto> _jobs = const [];

  /// What the Menu lists: the panels of running plugins and the plugins'
  /// names.
  List<PluginPanelInfoDto> _pluginPanels = const [];

  /// The buttons plugins put on the chart.
  List<ChartButtonDto> _chartButtons = const [];

  /// The places of plugin panels that can be dragged on the chart.
  List<PluginPlaceDto> _pluginPlaces = const [];
  int _placesReadGen = 0;

  /// The plugin's panel in the panel over the live chart, if it is there.
  ({String plugin, String panel})? _panelPlugin;

  /// Bumped when what that panel shows from this page changes.
  final _pluginPageTick = ValueNotifier<int>(0);

  /// The panel over the live chart on a narrow window: marks, places, Info,
  /// plugins.
  late final ChartPanelController _panel;
  var _ownPanel = false;
  var _panelWasOpen = false;

  /// It was low: its job's chip was up.
  var _panelWasLow = false;
  ChartPanelSize? _panelSize;

  /// The time bar and the figures under it, which a low panel leaves in view.
  final _panelBars = ValueNotifier<double>(0);

  /// The alarms as last seen: one that starts closes the panel.
  late PlaceAlarms _panelAlarms;
  var _panelModeSeen = false;

  /// How many alarms and man overboards have started, also ones over since.
  var _alarmsStarted = 0;

  /// The mark and the man overboard mark last shown in the panel, with their
  /// page: that is gone once something else is there.
  ({WaypointDto mark, BuildContext page})? _panelMark;
  ({String id, BuildContext page})? _panelMobMark;

  /// The mark a rename in the panel has replaced.
  WaypointDto? _renamed;

  /// The plugin whose panel is away while the box it asked for is drawn.
  String? _areaPlugin;

  /// The plugin whose panel the engine was last told is open.
  String? _toldOpenPlugin;
  bool _openPluginCheckDue = false;

  /// The panel beside the chart was opened by a chart button.
  bool _sideFromButton = false;

  /// Ages and field values, for the buttons and the panels.
  late final _live = LiveValues(
    api: widget.api,
    mid: () {
      if (!_mapReady) return null;
      final c = _map.camera.center;
      return LatLonDto(lat: c.latitude, lon: c.longitude);
    },
    boat: () => _fix?.pos,
  );
  Map<String, String> _pluginNames = const {};

  /// The icon names the plugins ask for, read with [_pluginNames].
  Map<String, String?> _pluginIcons = const {};
  int _pluginReadGen = 0;
  AppLifecycleListener? _lifecycle;
  late final TideStationsController _tides = TideStationsController(
    api: widget.api,
    prefs: _tidePrefs,
    at: _chartTime.chosen,
  );

  /// Bumped when the chart set or the S-52 settings change (the engine
  /// sends chartsChanged for both), to rebuild the tile layers.
  int _chartsGeneration = 0;

  /// The draw bands, top first. Read at start and on each chartsChanged,
  /// never in build().
  List<ChartBandDto> _bands = const [];

  /// The bands could not be read: draw the whole stack as before bands
  /// (one raster layer, one vector layer, the overlay packs above them).
  bool _bandsFailed = false;

  PositionFixDto? _fix;

  /// The engine's word that no fix has come for too long. Ask [_old], which
  /// also knows of a device GPS that is off.
  bool _positionOld = false;

  /// The engine's word that there is no position at all though a route is
  /// followed or a MOB is on.
  bool _positionMissing = false;

  void _readMissing() {
    final missing = widget.api.positionMissing();
    if (missing != _positionMissing && mounted) {
      setState(() => _positionMissing = missing);
    }
  }

  /// [_fix] is the last known place, not where the boat is now.
  bool get _old =>
      _fix != null &&
      markHereBlockedReason(
            fix: _fix,
            old: _positionOld,
            gpsOff: widget.gpsOff?.value,
            simulating: widget.api.simulating.value,
          ) !=
          null;

  // Back in the app, a fix is usually a moment away: only the "last one at"
  // strip waits for it. Everything else goes by [_old] at once.
  static const _resumeWait = Duration(seconds: 5);
  static const _resumeWaitMost = Duration(seconds: 15);
  Timer? _lastAtWait;

  /// Runs from the first wait until a fix: leaving and coming back again
  /// and again must not hide the strip without end.
  Timer? _lastAtMost;
  bool _lastAtSpent = false;

  /// Out of sight since the last show, and whether it may wait then: not if
  /// the position was old already when the app was left.
  bool _away = false;
  bool _mayWait = false;

  bool get _waiting => _lastAtWait?.isActive ?? false;

  /// The "last one at" strip shows. Never held while a MOB is active.
  bool get _lastAtShown => _old && (widget.mob.active || !_waiting);

  /// The "NO GPS POSITION" strip shows, held as the one above.
  bool get _missingShown =>
      _positionMissing && (widget.mob.active || !_waiting);

  void _leftApp() {
    if (!_away) {
      _away = true;
      _mayWait = _waiting || !(_old || _positionMissing);
    }
    widget.api.setForeground(false);
  }

  void _backInSight() {
    if (!_away) return;
    _away = false;
    if (!_mayWait ||
        _lastAtSpent ||
        defaultTargetPlatform == TargetPlatform.linux) {
      return;
    }
    if (_lastAtMost?.isActive != true) {
      _lastAtMost = Timer(_resumeWaitMost, () {
        _lastAtSpent = true;
        _endWait();
      });
    }
    _lastAtWait?.cancel();
    _lastAtWait = Timer(_resumeWait, _endWait);
    setState(() {});
  }

  void _endWait() {
    _lastAtWait?.cancel();
    if (mounted) setState(() {});
  }

  /// A fix came: nothing to wait for, and the next time starts afresh.
  void _waitOver() {
    _lastAtWait?.cancel();
    _lastAtMost?.cancel();
    _lastAtSpent = false;
  }

  /// The GPS went off or came back, or the simulator started or stopped,
  /// maybe with no engine event: what is drawn from [_old] is built again.
  void _onGpsChanged() {
    if (!mounted) return;
    _syncFirstStart();
    _readMissing();
    setState(() {});
    _readRecordingState();
  }

  /// What the recording is doing, for its chip and the Tracks page. It
  /// notifies only when that changes.
  final _recordingState = ValueNotifier(RecordingState.recording);

  void _readRecordingState() {
    _recordingState.value = _isRecording()
        ? recordingState(
            noPosition: _noPosition,
            paused: widget.api.recordingPaused(),
          )
        : RecordingState.recording;
  }

  /// Running while "Press again to leave" is up: the next Back leaves.
  Timer? _leaveAsked;
  static const _leaveAgainFor = Duration(seconds: 3);

  /// The smoothed speed and course the engine shows. Null until the engine
  /// has said: the strip and the boat then use the raw fix.
  MotionDto? _shown;

  /// The radius being set on the anchor sheet (metres), drawn around the
  /// boat. Display only.
  final _anchorPreview = ValueNotifier<double?>(null);

  /// The pack outlines Get charts asks the chart to draw while it is open
  /// beside it. Display only; empty when the page goes.
  final _packOutlines = ValueNotifier<List<PackOutline>>(const []);

  /// How many Get charts pages there are, and whether there is one.
  var _getChartsPages = 0;
  final _onGetCharts = ValueNotifier(false);

  /// What the chart shows, as Get charts reads it: set once the camera has
  /// been still for a moment, so the list does not flicker while panning.
  final _stillView = ValueNotifier<LatLngBounds>(
    LatLngBounds(const LatLng(-90, -180), const LatLng(90, 180)),
  );
  Timer? _stillTimer;
  static const _stillFor = Duration(milliseconds: 300);
  FollowStatusDto? _follow;

  /// The variation at the boat and the course as a magnetic bearing, from
  /// the engine (never worked out here).
  VariationDto? _var;
  double? _cogMag;
  ModelInfoDto? _model;

  /// Where a mouse hovers over the chart (desktop only), for the readout.
  final ValueNotifier<LatLng?> _hover = ValueNotifier(null);

  /// While true the map keeps the boat in the centre. A pan by hand ends
  /// it; the centre button turns it back on.
  bool _following = true;

  /// Marks (stand-alone waypoints), read once and kept in step by hand: the
  /// engine sends no event for them.
  /// Raised when marks may have changed; the marks layer asks again.
  int _marksVersion = 0;

  /// The engine could not read the saved depth settings on start and uses
  /// the defaults: told on the chart until the user saves new ones.
  String? _s52RestoreError;

  /// The safety depth now in use, to name it on that strip; null when the
  /// engine could not be asked, so the strip claims nothing about it.
  double? _s52SafetyM;
  DataStoreErrorDto? _dataStoreError;

  /// The route being followed, drawn thick: the engine's own copy, so the
  /// line shows the points it follows. Set when the user activates a
  /// route; cleared when following stops or the route is finished.
  RouteDto? _activeRoute;

  /// Counts reads of the followed route and changes to it: a read that
  /// finishes after a newer one (or a change) is dropped.
  int _routeRead = 0;

  /// The chart's view, for the Charts place in the sidebar: it reads
  /// its list again when this has been still for a moment.
  late final _cameraNote = ValueNotifier<MapCamera>(_firstCamera());

  /// Where the chart looks before the map is up.
  MapCamera _firstCamera() {
    final c = _startCentre;
    return MapCamera(
      crs: const Epsg3857(),
      center: c,
      zoom: 10,
      rotation: 0,
      nonRotatedSize: const Size(1, 1),
      bounds: LatLngBounds(
        LatLng(c.latitude - 0.1, c.longitude - 0.1),
        LatLng(c.latitude + 0.1, c.longitude + 0.1),
      ),
    );
  }

  /// The credits of downloaded packs, by chart box. Read at start and on
  /// each chartsChanged; a map move only checks the boxes.
  PackCredits _credits = PackCredits.empty;

  /// The credit line for the charts in view; null when none needs one.
  final ValueNotifier<String?> _credit = ValueNotifier(null);

  /// A pan or zoom by the user (not the follow-the-boat move: that has no
  /// gesture), for the fading credit.
  final StreamController<void> _userMoved = StreamController<void>.broadcast();

  /// The card the engine asks for at this view, and the ones the user has
  /// closed: those stay away until the next start (not saved).
  ChartCardKind? _card;
  final _closedCards = <ChartCardKind>{};
  int _cardRead = 0;
  Timer? _cardTimer;

  /// First start: no charts yet, and that card not closed.
  late final _first = FirstStart(
    onLookedLong: () {
      if (mounted) setState(() {});
    },
  );

  /// The area for the place, on the first start's card; none without
  /// downloads.
  late final AreaOfferController? _offer = widget.downloads == null
      ? null
      : AreaOfferController(
          api: widget.api,
          downloads: widget.downloads!,
          network: widget.network ?? const DefaultNetworkState(),
          onDownloadPage: _openDownload,
          onDone: (job) => unawaited(_showNewCharts(job)),
        );

  /// The height of the plugins' buttons and the credit at the chart's bottom
  /// left: the card leaves it to them.
  final _bottomLeftHeight = ValueNotifier<double>(0);

  /// Every chart here is hidden: said on the map while the panel is closed.
  bool _allHidden = false;

  /// How many "Charts on screen" panels are up.
  final _panels = ValueNotifier<int>(0);

  /// Some charts are hidden (for the all-hidden card). Read at start and on
  /// each chartsChanged.
  bool _chartsSwitched = false;

  /// The mark being placed, as last seen: the chart moves to it when that
  /// changes.
  String? _placingSeen;

  /// [MobWatch.chartAsked] as last seen.
  int _chartAskedSeen = 0;

  /// The placement that can still be taken back: the mark, where it was put
  /// and the marks there were then.
  ({String id, LatLonDto at, List<String> marks})? _undo;
  ScaffoldFeatureController<SnackBar, SnackBarClosedReason>? _undoMessage;
  Timer? _undoTimer;
  static const _undoFor = Duration(seconds: 10);

  /// The heights under the chart, to keep MOB where it was while the panel
  /// takes the instruments' place: the instruments and the edit bars as last
  /// seen, the panel while placing.
  double _instrumentsHeight = 0;
  double _barsHeight = 0;
  double _panelHeight = 0;

  /// The time bar's height and the chart's size, as last laid out, to place
  /// a message.
  double _timeBarHeight = 0;

  /// The time bar's height while it was last under the chart: its place is
  /// kept while it rides on the panel, so that the map keeps its size.
  double _timeBarSlot = 0;
  Size? _chartSize;

  /// How much shorter the chart is while placing than it was before.
  final _lift = ValueNotifier<double>(0);

  bool get _placing => widget.mob.placingId != null;

  bool _mobSeen = false;

  /// The MOB marks there were at the last look: a new one is a new press.
  Set<String> _mobMarksSeen = const {};

  /// A MOB press brings the chart time to now, also a time the person chose:
  /// wind and tide arrows for another time would mislead. Nothing else of a
  /// MOB does, so a time chosen during it stays.
  void _nowOnMobPress() {
    final marks = {for (final m in widget.mob.state.marks) m.id};
    final pressed =
        widget.mob.active &&
        (!_mobSeen || marks.any((id) => !_mobMarksSeen.contains(id)));
    _mobMarksSeen = marks;
    if (pressed) _chartTime.now();
  }

  void _noteHeights() => _lift.value = _placing && _panelHeight > 0
      ? _panelHeight - _instrumentsHeight - _barsHeight
      : 0;

  /// Placing started, moved to another mark or ended; or the MOB changed
  /// under the Undo.
  void _onMobChanged() {
    // A MOB started or ended: a position may be needed, or not.
    _readMissing();
    // Before [_mobSeen] takes the new state.
    _nowOnMobPress();
    // A route being drawn is laid out for the MOB (see [_editAtSide]).
    if (widget.mob.active != _mobSeen) {
      _mobSeen = widget.mob.active;
      if (mounted) setState(() {});
    }
    final id = widget.mob.placingId;
    if (id != _placingSeen) {
      _placingSeen = id;
      if (id != null) {
        _dropUndo();
        _startPlacing(id);
      }
      _noteHeights();
      if (mounted) setState(() {});
    }
    if (widget.mob.chartAsked != _chartAskedSeen) {
      _chartAskedSeen = widget.mob.chartAsked;
      _showMobTarget();
    }
    final undo = _undo;
    if (undo == null) return;
    final state = widget.mob.state;
    final mark = state.marks.where((m) => m.id == undo.id).firstOrNull;
    // Cleared, another press, or the mark moved again.
    if (!state.active ||
        mark == null ||
        mark.pos != undo.at ||
        !listEquals([for (final m in state.marks) m.id], undo.marks)) {
      _dropUndo();
    }
  }

  /// The MOB screen gave way to the chart: show who is searched for
  /// (#313). Never while placing: the cross stays where the crew has it.
  void _showMobTarget() {
    if (!mounted || !_mapReady || _placing) return;
    final target = mobTarget(widget.mob.state);
    if (target == null) return;
    final at = mobShownPosition(target) ?? _fix?.pos;
    if (at == null) return;
    // With no mark yet, go on following: the mark will be at the boat.
    if (target.pos != null) {
      _following = false;
      for (final spot in _tapped) {
        spot.wasFollowing = false;
      }
    }
    _map.move(toLatLng(at), math.max(_map.camera.zoom, 12));
    setState(() {});
  }

  /// The cross starts on the mark, else its last known place, else the
  /// boat's; the chart stops following the boat.
  void _startPlacing(String id) {
    final mark = widget.mob.state.marks.where((m) => m.id == id).firstOrNull;
    _following = false;
    final at = mark?.pos ?? mark?.lastKnown ?? _fix?.pos;
    if (at != null && _mapReady) _map.move(toLatLng(at), _map.camera.zoom);
  }

  /// Undo is over: its message goes too, if it is still the one shown.
  void _dropUndo() {
    _undo = null;
    _undoTimer?.cancel();
    _undoTimer = null;
    final message = _undoMessage;
    _undoMessage = null;
    message?.close();
  }

  /// Non-null while the chart is in route edit mode.
  RouteEdit? _edit;

  /// Non-null while a person draws the box a plugin asked for, and the
  /// answer the plugin's panel is waiting for.
  AreaEdit? _areaEdit;

  /// The panel whose area the chart is picking, beside the chart or in a
  /// sheet that leaves the chart live.
  _ViewArea? _viewArea;

  /// A plugin's position field waiting for a tap on the chart.
  _PlacePick? _placePick;
  Completer<GeoBoxDto?>? _areaDone;

  /// A recorded track the user chose to show.
  TrackDto? _shownTrack;

  /// The path of the recording, drawn behind the boat.
  late final _liveTrack = LiveTrack(widget.api);

  /// The newest point [_shownTrack] had, when it is the one recording: the
  /// live line goes on from there.
  TrackPointDto? _shownUpTo;

  /// A saved route chosen to be looked at: drawn dashed. One at a time.
  RouteDto? _shownRoute;

  /// The length of [_shownRoute], read once, for its bar.
  double _shownNm = 0;

  /// [_shownRoute] has its bar under the chart (Show, or Done, on a phone).
  /// Else the Routes page beside the chart shows it, and [_shownBy] is that
  /// page's mark: only that page takes it away again.
  bool _shownBar = false;
  Object? _shownBy;

  void _clearShown() {
    if (_shownRoute == null) return;
    setState(() {
      _shownRoute = null;
      _shownBar = false;
    });
  }

  /// The route the open row of the Routes page beside the chart shows, or
  /// null when it shows none.
  void _showFromList(Object page, RouteDto? route) {
    if (!mounted) return;
    if (route == null) {
      if (_shownBy == page && !_shownBar) _clearShown();
      return;
    }
    setState(() {
      _shownRoute = route;
      _shownBar = false;
      _shownBy = page;
    });
    // The followed route is drawn already: the chart stays where it is.
    if (route.id != _activeRoute?.id) _fitRoute(route);
  }

  /// Draw [route] with its bar under the chart, and fit the chart to it.
  /// [say] is a message for then.
  void _showWithBar(RouteDto route, {String? say}) {
    var nm = 0.0;
    for (var i = 1; i < route.points.length; i++) {
      nm += widget.api
          .rangeBearing(route.points[i - 1].pos, route.points[i].pos)
          .distanceNm;
    }
    setState(() {
      _shownNm = nm;
      _shownRoute = route;
      _shownBar = true;
      _following = false;
    });
    // After the frame: the bar makes the chart smaller.
    unawaited(
      WidgetsBinding.instance.endOfFrame.then((_) {
        if (!mounted) return;
        if (identical(_shownRoute, route)) _fitRoute(route);
        if (say != null) _say(say);
      }),
    );
  }

  void _fitRoute(RouteDto route) {
    if (route.points.isEmpty) return;
    _fitBounds(boundsOfPoints([for (final w in route.points) w.pos]));
  }

  /// The shown route's bar is up: it steps aside while something else has
  /// the foot of the chart.
  bool get _shownBarUp =>
      _shownBar &&
      _shownRoute != null &&
      _edit == null &&
      _areaEdit == null &&
      _placePick == null &&
      _viewArea == null &&
      _panelPlugin == null &&
      widget.mob.placingId == null;

  Widget _shownRouteBar(RouteDto route) => ShownRouteBar(
    route: route,
    lengthNm: _shownNm,
    onClose: _clearShown,
    onFollow: () => unawaited(_followShown(route.id)),
  );

  Future<void> _followShown(String id) async {
    // Read again: the engine follows the route as saved.
    final RouteDto route;
    try {
      route = await widget.api.getRoute(id);
      await widget.api.activateRoute(id);
    } on BridgeError catch (e) {
      if (mounted) _say(errorText(e));
      return;
    }
    if (!mounted) return;
    _setFollowed(route);
    _menuTick.value++;
  }

  /// Plugin notices and drafts (plan stage 4, Task 18). None of it is in the
  /// way of an alarm, the chart or route following: they only show here.
  late final NoticeCenter _notices;
  late final PluginFilePicks _filePicks;

  /// Fail-safe: a sound that may still be on counts as sounding.
  bool _alarmSounding() =>
      widget.watch.sounding ||
      widget.watch.soundMayBeOn ||
      widget.mob.sounding ||
      widget.mob.soundMayBeOn;

  /// Proposals waiting for a yes, newest first.
  List<DraftDto> _drafts = const [];

  /// The draft drawn on the chart while its sheet is open.
  final _draftOnChart = ValueNotifier<DraftDto?>(null);

  /// How places find the sidebar, if the app has one.
  SidebarPlaces? get _places => SidebarMobLinkScope.maybeOf(context)?.places;

  /// Whether the window was wide at the last look; null before the first.
  bool? _wasWide;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Another page over the chart: the next Back there starts over.
    if (ModalRoute.of(context)?.isCurrent == false) _leaveAsked?.cancel();
    // Also when a page or sheet over the chart closes.
    if (ModalRoute.of(context)?.isCurrent ?? false) {
      // A mark may have been changed there.
      unawaited(_checkPanelMark());
    }
    _sayColoursSoon();
    final wide = isWide(context);
    final was = _wasWide;
    _wasWide = wide;
    if (was == null || was == wide) return;
    // A plugin's panel goes to the other place; this page's frame is being
    // built, so it opens there after it.
    final plugin = wide ? _panelPlugin : _pluginSide;
    if (plugin != null) {
      final fromButton = _sideFromButton;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _wasWide == wide) _movePlugin(plugin, fromButton);
      });
    }
    final station = !wide
        ? _tidePanelId
        : _panel.isOpen && identical(_panel.entry, _station?.entry)
        ? _station?.id
        : null;
    // Beside a narrow chart there is no room: it goes over it.
    if (!wide) _tidePanelId = null;
    if (station != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _wasWide == wide) _openStation(station);
      });
    }
    if (wide) {
      // Not closed by the person: what tidies up after it stands aside.
      _sheets++;
      _panelSpotGone();
      _panelPlugin = null;
      // It is for a narrow window only.
      _closePanel();
      _placesToSidebar();
    } else {
      _placesToRoot();
    }
  }

  /// The window turned narrow: the pages open in the sidebar open again as
  /// full pages, in order, so Back goes the same way. A sheet there just
  /// closes (it goes with the sidebar). This is read now, while the sidebar
  /// is still up; the pages open after the frame that takes it away.
  void _placesToRoot() {
    final pages = _places?.pages() ?? const <PlaceRoute<dynamic>>[];
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _wasWide != false) return;
      if (pages.isNotEmpty) {
        // A dialog or menu over a sidebar page sits on the app's Navigator:
        // the page it belonged to is going to be above it, so it would stay
        // open and hidden. It closes with the sidebar.
        Navigator.of(context).popUntil((r) => !coversMob(r));
      }
      for (final page in pages) {
        unawaited(openPlace<void>(context, page.place, instant: true));
      }
      _afterCrossing();
    });
  }

  /// The window turned wide: the pages on the app's Navigator open again in
  /// the sidebar, in order; a sheet over the chart closes.
  void _placesToSidebar() {
    final places = _places;
    final routes = places?.rootRoutes?.call() ?? const <Route<dynamic>>[];
    final root = Navigator.of(context);
    final top = routes.isEmpty ? null : routes.last;
    final pages = top is PlaceRoute && !top.sheet
        ? placePages(routes)
        : const <PlaceRoute<dynamic>>[];
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final places = _places;
      if (!mounted || places == null) return;
      if (pages.isNotEmpty && places.usable) {
        for (final page in pages) {
          if (page.isActive) root.removeRoute(page);
        }
        for (final page in pages) {
          unawaited(
            places.push(PlaceRoute<void>(place: page.place, instant: true)),
          );
        }
      } else if (top is ModalBottomSheetRoute &&
          top.isActive &&
          top.isCurrent) {
        root.pop();
      }
      _afterCrossing();
    });
  }

  /// What the closed futures of the pages would have reloaded (they never
  /// finish when the sidebar goes away): marks, the route and the charts.
  void _afterCrossing() {
    _reloadMarks();
    unawaited(_readActiveRoute());
    _readSwitched();
    _readBands();
  }

  /// Closes the sheet on top of the sidebar, or else the one over the chart.
  void _closeSheet() {
    final places = _places;
    if (_panel.isOpen) {
      _closePanel();
    } else if (places != null && places.topIsSheet) {
      places.navigator!.pop();
    } else {
      Navigator.of(context).pop();
    }
  }

  @override
  void initState() {
    super.initState();
    final host = context.getInheritedWidgetOfExactType<ChartPanelHost>();
    _ownPanel = host == null;
    _panel = host?.controller ?? ChartPanelController();
    _panel.addListener(_onPanel);
    // First: an alarm takes the panel away whatever else happens.
    _panelAlarms = placeAlarms(widget.watch, widget.mob);
    widget.watch.addListener(_closePanelForAlarms);
    widget.mob.addListener(_closePanelForAlarms);
    widget.watch.addListener(_alarmEndsPick);
    widget.mob.addListener(_alarmEndsPick);
    _mobSeen = widget.mob.active;
    _mobMarksSeen = {for (final m in widget.mob.state.marks) m.id};
    widget.mob.addListener(_onMobChanged);
    _placingSeen = widget.mob.placingId;
    _chartAskedSeen = widget.mob.chartAsked;
    widget.watch.addListener(_checkViewArea);
    _chartTime.addListener(_live.changed);
    widget.gpsOff?.addListener(_onGpsChanged);
    widget.api.simulating.addListener(_onGpsChanged);
    widget.mob.addListener(_checkViewArea);
    // Recording starts and stops from the menu, Tracks, a delete and a MOB.
    _menuTick.addListener(_syncRecording);
    widget.mob.addListener(_syncRecording);
    _notices = NoticeCenter(
      api: widget.api,
      sound: widget.noticeSound ?? defaultNoticeSound(),
      // Fail-safe: a sound that may still be on counts as sounding.
      alarmSounding: _alarmSounding,
      alarmChanges: Listenable.merge([widget.watch, widget.mob]),
    );
    _filePicks = PluginFilePicks(
      api: widget.api,
      platform: widget.settingsPlatform ?? DefaultSettingsPlatform(),
      alarmSounding: _alarmSounding,
      alarmChanges: Listenable.merge([widget.watch, widget.mob]),
      say: (m) {
        if (mounted) _say(m);
      },
      takePress: (plugin) {
        final at = _filePress.remove(plugin);
        return at != null &&
            LiveValues.clock().difference(at) <= _pickFileAfterPress;
      },
    );
    // There is no initial event for the current state, so it is read
    // directly; events() then only brings changes. Subscribe FIRST, then
    // read: the bridge's events() registers the engine subscription
    // synchronously and buffers until listened to, so any change made
    // after that point arrives as an event, and anything earlier is in the
    // read. A change racing the read may arrive as an event too; events
    // come in order, so the newest state always wins. The anchor watch
    // (AnchorWatch, app-wide) reads its state the same way.
    _sub = widget.api.events().listen(_onEvent);
    unawaited(_chartTime.refresh());
    // Plugins pause in the background; none of that is a fault. `inactive`
    // is only a lost focus (a desktop window), so it changes nothing.
    _lifecycle = AppLifecycleListener(
      onResume: () => widget.api.setForeground(true),
      // Before the first frame back, so the strip does not flash.
      onShow: _backInSight,
      onHide: _leftApp,
      onPause: _leftApp,
      onDetach: () => widget.api.setForeground(false),
    );
    _openedSub = widget.openedGpx?.listen(_importOpened);
    widget.strips?.attach(_safetyStrips);
    widget.strips?.figuresAtSide = _figuresAtSide;
    _readState();
    _applySystemUi();
    // The one-off notices need a Scaffold, so they wait for the first frame.
    WidgetsBinding.instance.addPostFrameCallback((_) => _sayDataNotices());
    HardwareKeyboard.instance.addHandler(_onKey);
    for (final l in _colourNotice) {
      l.addListener(_sayColoursSoon);
    }
  }

  /// What may let the message about Auto colours be said.
  List<Listenable> get _colourNotice => [
    ?widget.colours,
    widget.watch,
    widget.mob,
  ];

  /// The message now on the chart, if any.
  Object? _messageUp;

  void _sayColoursSoon() {
    if (widget.colours?.messageDue != true) return;
    WidgetsBinding.instance
      ..addPostFrameCallback((_) => _sayColours())
      ..ensureVisualUpdate();
  }

  /// Once after an update, when the chart is in view with no alarm and no
  /// other message; else it waits.
  void _sayColours() {
    final colours = widget.colours;
    if (!mounted || colours == null || !colours.messageDue) return;
    if (colours.alarmUp() || _messageUp != null) return;
    if (!(ModalRoute.of(context)?.isCurrent ?? true)) return;
    _say(coloursFollowSunText, duration: const Duration(seconds: 8));
    colours.messageSaid();
  }

  void _readState() {
    unawaited(_readCredits());
    unawaited(_readCard());
    _readBands();
    _readSwitched();
    _readS52RestoreError();
    _readDataStoreError();
    unawaited(_readPlugins());
    unawaited(_readPlaces());
    _readChartButtons();
    _readDrafts();
    _readJobs();
    _syncRecording();
    _fix = widget.api.lastFix();
    // The chart opens on it: nothing to go to later.
    if (_fix != null) _first.hadFix = _first.boatSeen = true;
    _positionOld = widget.api.positionIsOld();
    _positionMissing = widget.api.positionMissing();
    _shown = _motionOrNull(widget.api.lastMotion());
    _follow = widget.api.followStatus();
    _readMagnetic();
    // Not through [_try]: no snackbar is possible before the first build.
    unawaited(_readActiveRoute());
  }

  /// The route the engine follows, as the engine has it (not as the data
  /// file has it: after a refused re-activation, or a route deleted behind
  /// its back, the engine follows its own copy). Read in the background (a
  /// route can be big); a newer read or change that came meanwhile wins.
  /// If it cannot be read, the line drawn stays.
  Future<void> _readActiveRoute() async {
    final read = ++_routeRead;
    try {
      final route = await widget.api.activeRoute();
      if (!mounted || read != _routeRead) return;
      setState(() => _activeRoute = route);
      // Followed now: its bar offers nothing.
      if (_shownBar && route != null && route.id == _shownRoute?.id) {
        _clearShown();
      }
    } on BridgeError {
      return;
    }
  }

  /// Draw [route] as followed now (the user just activated it).
  void _setFollowed(RouteDto route) {
    _routeRead++;
    setState(() => _activeRoute = route);
    // Following takes the bar away. Beside the chart the open row keeps its
    // route, which is drawn once: as the followed one.
    if (_shownBar) _clearShown();
  }

  /// An engine motion with nothing in it (no fix yet) counts as none.
  static MotionDto? _motionOrNull(MotionDto m) =>
      m.sogKn == null && m.cogDeg == null && m.lastCogDeg == null ? null : m;

  /// The course the boat icon points at.
  double? get _boatCogDeg => _shown != null ? _shown!.lastCogDeg : _fix?.cogDeg;

  /// The variation and magnetic course for the last fix, read once at the
  /// start; fix events then bring them.
  void _readMagnetic() {
    try {
      _model = widget.api.magneticModel();
      final f = _fix;
      if (f == null) return;
      _var = widget.api.variationAt(f.pos.lat, f.pos.lon);
      final cog = _shown != null ? _shown!.cogDeg : f.cogDeg;
      _cogMag = cog == null
          ? null
          : widget.api.magneticBearing(f.pos.lat, f.pos.lon, cog);
    } catch (_) {
      _var = null;
      _cogMag = null;
    }
  }

  /// Whether any chart is hidden, for the all-hidden card.
  void _readSwitched() {
    try {
      _chartsSwitched = widget.api.anyChartSwitched();
    } on BridgeError {
      // Keep what is shown.
    }
  }

  /// The charts touching the view as last known, world maps left out.
  List<ChartHereDto> _chartsInView() {
    final at = _mapReady ? _map.camera.center : _startCentre;
    final zoom = _mapReady ? _map.camera.zoom.round() : _startZoom.round();
    final view = _mapReady ? _map.camera.visibleBounds : LatLngBounds(at, at);
    try {
      return [
        for (final c in widget.api.chartsHere(
          at.latitude,
          at.longitude,
          view.south,
          view.west,
          view.north,
          view.east,
          zoom,
        ))
          if (c.info.kind != ChartKindDto.basemap) c,
      ];
    } on BridgeError {
      return const [];
    }
  }

  Future<void> _openCharts() async {
    _readSwitched();
    if (opensInSidebar(context)) {
      await _openChartsPlace();
      return;
    }
    final LatLng centre;
    final LatLngBounds bounds;
    final int zoom;
    if (_mapReady) {
      final cam = _map.camera;
      centre = cam.center;
      bounds = cam.visibleBounds;
      zoom = cam.zoom.round();
    } else {
      centre = _startCentre;
      bounds = LatLngBounds(
        LatLng(centre.latitude - 0.1, centre.longitude - 0.1),
        LatLng(centre.latitude + 0.1, centre.longitude + 0.1),
      );
      zoom = 10;
    }
    final choice = await showChartSheet(
      context,
      api: widget.api,
      centre: centre,
      bounds: bounds,
      zoom: zoom,
      getCharts: widget.downloads != null,
      onUp: _panelUp,
      // The chart moves behind the panel.
      live: _cameraNote,
    );
    if (!mounted) return;
    setState(_readSwitched);
    if (choice == getChartsChoice) {
      // The chart may have been moved behind the panel.
      _openGetCharts(_mapReady ? _map.camera.center : centre);
      return;
    }
    // Switches may have changed there: say if charts show only closer in.
    await _sayZoomIn();
  }

  /// "Charts on screen" in the sidebar (wide): it stays while the chart is
  /// used, and reads its list again as the chart moves.
  Future<void> _openChartsPlace() async {
    await openPlace<void>(
      context,
      (_) => DhruvaPage(
        api: widget.api,
        title: 'Charts on screen',
        child: ChartsPanel(
          api: widget.api,
          camera: _cameraNote,
          onUp: _panelUp,
          onGetCharts: widget.downloads == null
              ? null
              : () => _openGetCharts(_cameraNote.value.center),
        ),
      ),
    );
    if (!mounted) return;
    setState(_readSwitched);
    await _sayZoomIn();
  }

  /// A panel came or went. That is told while the tree is built or taken
  /// down, so the card follows once the frame is done.
  void _panelUp(bool up) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _panels.value += up ? 1 : -1;
    });
  }

  /// The engine is asked about the card this long after the chart moves.
  static const _cardAfter = Duration(milliseconds: 300);

  /// Ask which card, if any, this view has. The newest answer wins.
  Future<void> _readCard() async {
    final read = ++_cardRead;
    final at = _mapReady ? _map.camera.center : _startCentre;
    final zoom = _mapReady ? _map.camera.zoom.round() : _startZoom.round();
    ChartCardKind? card;
    try {
      card = await widget.api.chartCard(at.latitude, at.longitude, zoom);
    } on BridgeError catch (e) {
      // Only a hint: without an answer there is no card.
      debugPrint('Could not read the chart card: $e');
    }
    if (!mounted || read != _cardRead) return;
    var hidden = false;
    if (_chartsSwitched) {
      final here = _chartsInView();
      hidden =
          here.isNotEmpty &&
          here.every((c) => c.state == ChartHereStateDto.off);
    }
    if (card == _card && hidden == _allHidden) return;
    setState(() {
      _card = card;
      _allHidden = hidden;
    });
    _syncFirstStart();
    _firstPosition();
  }

  // First start.

  bool get _firstStart =>
      _offer != null &&
      _card == ChartCardKind.noCharts &&
      !_closedCards.contains(ChartCardKind.noCharts);

  /// Follow what the first start depends on: call it when the card, the
  /// position, the GPS or the simulator changes.
  void _syncFirstStart() {
    final fix = _fix;
    if (fix != null) _first.hadFix = true;
    final gps = widget.gpsOff;
    _first.looking =
        _firstStart &&
        gps != null &&
        gps.value == null &&
        !_first.hadFix &&
        !widget.api.simulating.value;
    final offer = _offer;
    if (offer == null || !_firstStart) return;
    if (!_first.listAsked) {
      _first.listAsked = true;
      unawaited(offer.load());
    }
    // Set once: the card does not move with every fix.
    if (offer.place == null && fix != null) offer.setPlace(toLatLng(fix.pos));
  }

  /// At the first position of a first start the chart goes to the boat, once,
  /// unless the person has put it somewhere.
  void _firstPosition() {
    final fix = _fix;
    if (_first.boatSeen || fix == null || !_mapReady) return;
    // No card may also mean the engine has not looked at the charts yet.
    if (_card == null &&
        !widget.api.charts().any((c) => c.kind != ChartKindDto.basemap)) {
      return;
    }
    _first.boatSeen = true;
    if (!_firstStart ||
        !_following ||
        _first.movedByHand ||
        _edit != null ||
        _areaEdit != null ||
        _viewArea != null ||
        _placePick != null ||
        _placing) {
      return;
    }
    _map.move(toLatLng(fix.pos), ChartScreen.fixZoom);
  }

  /// The GPS strip asks, and on a first start nothing else does until it is
  /// answered.
  bool get _gpsAsks {
    final why = widget.gpsOff?.value;
    if (why == null || !_firstStart) return false;
    if (_first.gpsAnswered || _first.hadFix || widget.api.simulating.value) {
      return false;
    }
    final linux = defaultTargetPlatform == TargetPlatform.linux;
    return gpsOffWords(why, linux: linux).button != null &&
        (linux || widget.onTurnOnGps != null);
  }

  void _answerGps() {
    if (mounted) setState(() => _first.gpsAnswered = true);
  }

  /// "Turn on" and "Settings": any way back from the question is an answer.
  VoidCallback? get _turnOnGps => widget.onTurnOnGps == null ? null : _askGps;

  Future<void> _askGps() async {
    await widget.onTurnOnGps?.call();
    _answerGps();
  }

  /// The strip's "Set up" (Linux).
  void _setUpGps() {
    _openGpsSettings();
    _answerGps();
  }

  /// The first start's card, once there is something to ask or offer.
  Widget _firstCard(
    AreaOfferController offer,
    double maxHeight,
    double pageWidth,
  ) {
    final state = offer.state;
    final waits =
        offer.place == null &&
        (_gpsAsks || (_first.looking && !_first.lookedLong));
    if (state == null || waits) {
      _first.cardUp = false;
      return const SizedBox.shrink();
    }
    // Back after giving way: the boat may be somewhere else by now.
    if (!_first.cardUp) {
      _first.cardUp = true;
      WidgetsBinding.instance.addPostFrameCallback((_) => _placeAtBoat());
    }
    // A phone on its side: the card stays left of the boat's mark, which
    // stands in the middle of the chart.
    final sizes = DhruvaSizes.of(context);
    final widest = isOnItsSide(context)
        ? math.max(
            sizes.chartCardMinWidth,
            pageWidth / 2 -
                MediaQuery.paddingOf(context).left -
                sizes.gap -
                BoatLayer.size / 2 -
                sizes.gapSmall,
          )
        : double.infinity;
    return Container(
      constraints: BoxConstraints(maxWidth: widest),
      padding: EdgeInsets.only(bottom: sizes.gapSmall),
      child: FirstChartsCard(
        state: state,
        maxHeight: maxHeight,
        onClose: () {
          setState(() => _closedCards.add(ChartCardKind.noCharts));
          _syncFirstStart();
        },
        onFindPlace: () => unawaited(_findFirstPlace()),
        onDownload: () {
          _first.movedSinceDownload = false;
          unawaited(offer.download());
        },
        onCancel: () => unawaited(offer.cancel()),
        onAllAreas: () => _openGetCharts(
          offer.place ?? _cameraNote.value.center,
          allAreas: true,
        ),
        onAddFiles: _addChartFiles,
      ),
    );
  }

  /// A place that came from the boat follows it when the card comes back. A
  /// place the person picked stays, and so does a download's.
  void _placeAtBoat() {
    final offer = _offer;
    final fix = _fix;
    if (!mounted || offer == null || fix == null || _first.placePicked) return;
    final state = offer.state;
    if (state is OfferArea && (state.job != null || state.busy)) return;
    offer.setPlace(toLatLng(fix.pos));
  }

  Future<void> _findFirstPlace() async {
    final place = await findPlace(context, widget.api);
    final offer = _offer;
    if (!mounted || place == null || offer == null) return;
    final area = place.area;
    final centre = placeCentre(area);
    _first.placePicked = true;
    offer.setPlace(centre);
    // Never back to the boat from a place the person chose.
    setState(() => _following = false);
    if (!_mapReady) return;
    // A town is a point.
    if (area.southDeg == area.northDeg && area.westDeg == area.eastDeg) {
      _map.move(centre, ChartScreen.fixZoom);
    } else {
      _fitPackArea(area);
    }
  }

  /// The card's download is done: go to where the new charts draw, at the
  /// place.
  Future<void> _showNewCharts(DownloadJobDto job) async {
    final offer = _offer;
    final state = offer?.state;
    final place = offer?.place;
    bool away() =>
        !mounted ||
        !_mapReady ||
        _closedCards.contains(ChartCardKind.noCharts) ||
        _first.movedSinceDownload ||
        _edit != null ||
        _areaEdit != null ||
        _viewArea != null ||
        _placePick != null ||
        _placing ||
        widget.mob.state.active ||
        widget.watch.showAlarmScreen;
    if (place == null || state is! OfferArea || away()) return;
    final box = state.region.forms.first.pack.bbox;
    if (box == null) return;
    final String folder;
    try {
      final packs = await widget.api.installedPacks();
      final pack = packs
          .where((p) => p.sourceId == job.sourceId && p.packId == job.packId)
          .firstOrNull;
      if (pack == null) return;
      folder = pack.folder;
    } on BridgeError catch (e) {
      debugPrint('Could not find the new charts: $e');
      return;
    }
    if (away()) return;
    // Following, the place is the boat.
    final fix = _fix;
    final at = _following && fix != null ? toLatLng(fix.pos) : place;
    final zoom = math.max(_map.camera.zoom, ChartScreen.fixZoom);
    _map.move(at, zoom);
    // The pack's size, about the place: the engine then looks there, not at
    // the middle of the whole pack.
    var width = box.eastDeg - box.westDeg;
    if (width < 0) width += 360;
    final height = box.northDeg - box.southDeg;
    double lon(double d) => (d + 540) % 360 - 180;
    final PackViewDto? view;
    try {
      view = await widget.api.packView(
        folder,
        PackBoxDto(
          westDeg: lon(at.longitude - width / 2),
          southDeg: math.max(-90, at.latitude - height / 2),
          eastDeg: lon(at.longitude + width / 2),
          northDeg: math.min(90, at.latitude + height / 2),
        ),
        zoom.round(),
      );
    } on BridgeError catch (e) {
      debugPrint('Could not find the new charts: $e');
      return;
    }
    if (view == null || away()) return;
    final to = LatLng(view.lat, view.lon);
    // Elsewhere than the boat: the next fix must not take the chart back.
    if (_following &&
        ((to.latitude - at.latitude).abs() > 1e-4 ||
            (to.longitude - at.longitude).abs() > 1e-4)) {
      setState(() => _following = false);
    }
    _map.move(to, view.zoom.toDouble());
  }

  void _openDownload(ChartRegion region) {
    final downloads = widget.downloads;
    if (!mounted || downloads == null) return;
    unawaited(
      openDownloadPage(
        context,
        api: widget.api,
        downloads: downloads,
        network: widget.network ?? const DefaultNetworkState(),
        region: region,
        mode: widget.modeListenable,
        onShowOnChart: _showPackArea,
      ),
    );
  }

  /// "Add files": the Charts page, with its "Add files" open.
  void _addChartFiles() {
    var ask = true;
    unawaited(
      openPlace<void>(context, (_) {
        final now = ask;
        ask = false;
        return MyChartsPage(deps: _settingsDeps(), addFiles: now);
      }),
    );
  }

  /// The card to show now. It is no safety strip: it gives way while a route
  /// is drawn, an area or a place is picked, a MOB is up or an alarm shows.
  /// And while Get charts is open: it says what that page is there for.
  ChartCardKind? get _cardShown =>
      _closedCards.contains(_card) ||
          _onGetCharts.value ||
          _edit != null ||
          _areaEdit != null ||
          _viewArea != null ||
          _placePick != null ||
          widget.mob.state.active ||
          _placing ||
          widget.watch.showAlarmScreen ||
          widget.watch.state.isAlarm ||
          _alarmSounding()
      ? null
      : _card;

  /// The card for hidden charts. It gives way where the other card does,
  /// but not to a MOB: the person needs the charts then.
  bool get _hiddenCardShown =>
      _allHidden &&
      _panels.value == 0 &&
      _edit == null &&
      _areaEdit == null &&
      _viewArea == null &&
      _placePick == null &&
      !_placing &&
      !widget.watch.showAlarmScreen;

  /// "Show" on that card: the folders here are switched on.
  Future<void> _showHidden() async {
    final folders = {for (final c in _chartsInView()) c.folder};
    try {
      for (final f in folders) {
        await widget.api.setFolderOn(f, true);
      }
    } on BridgeError catch (e) {
      if (mounted) _sayFailed(e);
    }
  }

  /// The card at the top of the chart, in a chart [height] high.
  Widget _noChartCard(double height, double pageWidth) => ListenableBuilder(
    listenable: Listenable.merge([
      widget.mob,
      widget.watch,
      _bottomLeftHeight,
      _onGetCharts,
      _panels,
      _offer,
    ]),
    builder: (context, _) {
      if (_hiddenCardShown) {
        final sizes = DhruvaSizes.of(context);
        return Padding(
          padding: EdgeInsets.only(bottom: sizes.gapSmall),
          child: HiddenChartsCard(
            maxHeight: height - 2 * sizes.gap - _bottomLeftHeight.value,
            onShow: () => unawaited(_showHidden()),
          ),
        );
      }
      final card = _cardShown;
      if (card == null) {
        _first.cardUp = false;
        return const SizedBox.shrink();
      }
      final sizes = DhruvaSizes.of(context);
      if (card == ChartCardKind.noCharts) {
        if (_offer case final offer?) {
          return _firstCard(
            offer,
            height - 2 * sizes.gap - _bottomLeftHeight.value,
            pageWidth,
          );
        }
      }
      return Padding(
        padding: EdgeInsets.only(bottom: sizes.gapSmall),
        child: NoChartCard(
          kind: card,
          maxHeight: height - 2 * sizes.gap - _bottomLeftHeight.value,
          onGet: widget.downloads == null
              ? null
              : () => _openGetCharts(_cameraNote.value.center),
          onClose: () => setState(() => _closedCards.add(card)),
        ),
      );
    },
  );

  /// When the charts here are drawn only closer in, say so, with their
  /// folder's outline and "Zoom".
  Future<void> _sayZoomIn() async {
    final at = _mapReady ? _map.camera.center : _startCentre;
    final zoom = _mapReady ? _map.camera.zoom.round() : _startZoom.round();
    final view = _mapReady ? _map.camera.visibleBounds : LatLngBounds(at, at);
    final ViewCoverageDto why;
    try {
      why = await widget.api.viewCoverage(
        at.latitude,
        at.longitude,
        view.south,
        view.west,
        view.north,
        view.east,
        zoom,
      );
    } on BridgeError {
      return;
    }
    // Nothing here and switched off are said by the cards.
    if (!mounted || why.kind != ViewCoverageKind.zoomIn || why.folder == null) {
      return;
    }
    final area = LatLngBounds(
      LatLng(why.south, why.west),
      LatLng(why.north, why.east),
    );
    _folderOutline.value = area;
    unawaited(
      _say(
        'Zoom in to see your charts',
        duration: const Duration(seconds: 10),
        action: (label: 'Zoom', onPressed: () => _zoomTo(area, why.zoom)),
      ).closed.then((_) {
        if (_folderOutline.value == area) _folderOutline.value = null;
      }),
    );
  }

  /// Show a folder's area: fitted to the screen, but never further out
  /// than [minZoom], where its charts start to draw.
  void _zoomTo(LatLngBounds area, int minZoom) {
    _folderOutline.value = null;
    if (!_mapReady) return;
    final fit = CameraFit.bounds(
      bounds: area,
      padding: EdgeInsets.all(DhruvaSizes.of(context).tile),
    ).fit(_map.camera);
    setState(() => _following = false);
    if (fit.zoom >= minZoom) {
      _map.move(fit.center, fit.zoom);
    } else {
      final here = _map.camera.center;
      _map.move(area.contains(here) ? here : area.center, minZoom.toDouble());
    }
  }

  /// Escape closes the menu of a place or stops picking one, else goes a
  /// page back in the plugin panel on the chart. A sheet, page or dialog over
  /// the chart takes it itself, as does a field being typed in.
  bool _onKey(KeyEvent e) {
    if (e is! KeyDownEvent || !mounted) return false;
    if (e.logicalKey != LogicalKeyboardKey.escape) return false;
    if (_placeMenu?.sheet == false) {
      _closePlaceMenu();
    } else if (_placePick != null &&
        ModalRoute.of(context)?.isCurrent != false) {
      // The list of marks goes back to the chart first.
      _placePick?.list == null ? _finishPlace(null) : _closeMarkList();
    } else if (_panel.isOpen &&
        ModalRoute.of(context)?.isCurrent != false &&
        FocusManager.instance.primaryFocus?.context
                ?.findAncestorWidgetOfExactType<EditableText>() ==
            null) {
      // A plugin's page of its own goes back first.
      (_panelBackNow ?? _panelBackOrClose)();
    } else {
      final back = _panelBackNow;
      final focus = FocusManager.instance.primaryFocus;
      if (back == null ||
          ModalRoute.of(context)?.isCurrent == false ||
          focus?.context?.findAncestorWidgetOfExactType<EditableText>() !=
              null) {
        return false;
      }
      back();
    }
    _escapeUsed = e;
    return true;
  }

  /// The panel's way back, unless something else has Back first: a mode on
  /// the chart, the alarm or MOB, or a page in the sidebar.
  VoidCallback? get _panelBackNow =>
      _edit != null ||
          _areaEdit != null ||
          _placePick != null ||
          widget.mob.placingId != null ||
          widget.mob.active ||
          widget.watch.showAlarmScreen ||
          // Another page lies over the plugin's.
          _panel.canGoBack ||
          (_places?.usable == true && (_places!.navigator?.canPop() ?? false))
      ? null
      : _panelBack.go;

  /// The marks may have changed: the marks layer asks the engine again.
  void _reloadMarks() {
    setState(() => _marksVersion++);
    unawaited(_checkPanelMark());
    unawaited(_lookForMarks());
  }

  /// The chart's own read of the marks failed. While the data file is down
  /// the strip says so already. (The strip's copy of the error covers a
  /// reply that arrives just as the file opens.)
  void _marksFailed(Object e) {
    final strip = _dataStoreError;
    if (isDataFileError(widget.api, e) ||
        (e is BridgeError && e.message == strip?.message)) {
      return;
    }
    _say(failedText('Could not read the marks', e));
  }

  /// Show [message] at the bottom of the map: one slim line, the [action]
  /// button beside the words (see [MessageLine]).
  ScaffoldFeatureController<SnackBar, SnackBarClosedReason> _say(
    String message, {
    Duration? duration,
    ({String label, VoidCallback onPressed})? action,
  }) {
    // The message about to be replaced takes its Undo with it.
    _undo = null;
    _undoTimer?.cancel();
    _undoMessage = null;
    final messenger = ScaffoldMessenger.of(context)..hideCurrentSnackBar();
    final sizes = DhruvaSizes.of(context);
    final place = _messagePlace(message, action?.label);
    final padding = MessageLine.barPadding(sizes, action: action != null);
    final act = action == null
        ? null
        : (
            label: action.label,
            onPressed: () {
              messenger.hideCurrentSnackBar(
                reason: SnackBarClosedReason.action,
              );
              action.onPressed();
            },
          );
    final shown = messenger.showSnackBar(
      SnackBar(
        margin: place?.margin,
        padding: padding,
        content: MessageLine(
          text: message,
          maxHeight: place?.maxHeight ?? double.infinity,
          action: act,
        ),
        duration: duration ?? const Duration(seconds: 4),
      ),
    );
    _messageUp = shown;
    _notice.value = place == null
        ? null
        : (
            builder: (context) =>
                _noticeCopy(context, message, act, place.maxHeight),
            bottom: place.margin.bottom + _instrumentsHeight,
            height: place.height,
            right: place.margin.right,
          );
    unawaited(
      shown.closed.then((_) {
        if (!mounted || !identical(_messageUp, shown)) return;
        _notice.value = null;
        _messageUp = null;
        _sayColoursSoon();
      }),
    );
    return shown;
  }

  /// The message as the page's own bar draws it.
  Widget _noticeCopy(
    BuildContext context,
    String message,
    ({String label, VoidCallback onPressed})? action,
    double maxHeight,
  ) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Semantics(
      key: const Key('panelMessage'),
      container: true,
      liveRegion: true,
      child: Material(
        color: theme.snackBarTheme.backgroundColor,
        elevation: theme.snackBarTheme.elevation ?? 6,
        borderRadius: BorderRadius.circular(sizes.gapSmall),
        child: Padding(
          padding: MessageLine.barPadding(sizes, action: action != null),
          child: DefaultTextStyle(
            style: theme.snackBarTheme.contentTextStyle!,
            child: MessageLine(
              text: message,
              maxHeight: maxHeight,
              action: action,
            ),
          ),
        ),
      ),
    );
  }

  void _closePanel() {
    try {
      _panel.close();
    } catch (e) {
      // Whatever is in it, what asked for the chart still gets it.
      debugPrint('Could not close the panel: $e');
    }
  }

  void _closePanelForAlarms() {
    final now = placeAlarms(widget.watch, widget.mob);
    final started = alarmStarted(_panelAlarms, now);
    _panelAlarms = now;
    if (started) _alarmsStarted++;
    final shown = _panelMobMark;
    // Cleared: its panel would still offer to move it.
    final gone =
        shown != null &&
        shown.page.mounted &&
        !widget.mob.state.marks.any((m) => m.id == shown.id);
    if (started || gone || widget.mob.placingId != null) _closePanel();
  }

  /// The panel opened, closed or changed height.
  void _onPanel() {
    if (!mounted) return;
    final open = _panel.isOpen;
    if (!open) {
      _panelPlugin = null;
      _fit.cancel();
    }
    // A plugin's area goes with its page: closed, or another in its place.
    // It also takes the place of one beside the chart.
    if (_viewArea case final area? when area.over) {
      if (identical(_panel.entry, area.entry)) {
        _reframe(area, area.chart);
      } else {
        _closeViewArea();
      }
    } else if (open && !_panelWasOpen) {
      _closeViewArea();
    }
    _panelWasOpen = open;
    setState(() {});
    // Up from low: the panel shows its job itself again.
    final low = open && _panel.height == PanelHeight.low;
    if (_panelWasLow && !low) _readJobs();
    _panelWasLow = low;
  }

  void _panelBackOrClose() {
    if (_panel.back()) return;
    if (_panelPlugin case final open?) _personClosed(open.plugin);
    _closePanel();
  }

  /// The panel is at the right of the window, and strips are over what it
  /// leaves of the chart. Set as the page is built.
  bool _overChart = false;

  /// The height of the page under the strips, down to the figures.
  double? _pageHeight;

  /// The same as last measured, which is told only when it changes.
  double? _pageSeen;

  /// The time bar's height beside the panel, as last seen there.
  double? _timeBarBeside;

  /// Beside a panel, under strips, the chart comes before the time bar.
  bool get _timeBarNoRoom {
    final page = _pageHeight;
    if (!_panel.isOpen || !panelTakesSide(context)) return false;
    if (page == null) return _overChart;
    // With no strips it only goes where it does not fit at all.
    final chart = _overChart ? DhruvaSizes.of(context).chartLeastHeight : 0;
    return page - _barsHeight - (_timeBarBeside ?? _timeBarSlot) < chart;
  }

  void _panelSized(ChartPanelSize size) {
    if (!mounted) return;
    if (size.side && size.rider > 0) _timeBarBeside = size.rider;
    final rider = _panelSize?.rider;
    setState(() => _panelSize = size);
    // The time bar's height is known only once it is on the panel.
    if (_viewArea case final area? when area.over && rider != size.rider) {
      _reframeForBar(area);
    }
    _keepSpotClear();
  }

  /// A plugin's `fit` hint: what it found is brought into view.
  late final _fit = PanelFit(
    bounds: (plugin, layer) {
      try {
        return widget.api.pluginLayerBounds(plugin, layer);
      } catch (e) {
        debugPrint('Could not read the layer: $e');
        return null;
      }
    },
    panelSize: () => _panelSize,
    fit: _fitFound,
  );

  /// The open plugin panel, over the chart or beside it.
  ({String plugin, String panel})? get _openPanel =>
      _panelPlugin ?? _pluginSide;

  /// The panel whose time range the bar was last given.
  ({String plugin, String panel})? _spanOf;

  /// Reads the range after this frame, if another panel is open by then.
  void _readSpanSoon() {
    if (_openPanel == _spanOf) return;
    WidgetsBinding.instance.addPostFrameCallback((_) => _readSpan());
  }

  /// Gives the time bar the open panel's range, or none. Never called while
  /// the page is built.
  void _readSpan() {
    if (!mounted) return;
    final open = _openPanel;
    // Away while a box is drawn for it: it comes back.
    if (open == null && _areaPlugin != null) return;
    TimeSpanDto? span;
    try {
      if (open != null) {
        span = widget.api.pluginTimeSpan(open.plugin, open.panel);
      }
    } catch (e) {
      debugPrint('Could not read the panel\'s time: $e');
      return;
    }
    _spanOf = open;
    // A bar that went is told first and one that came last, so that the
    // range never moves the time just to have it moved back.
    if (_barOnPage == false) _chartTime.setBarOnPage(false);
    _chartTime.setSpan(
      span == null ? null : (from: span.fromMs, to: span.toMs),
      mayMove: !_viewAreaBlocked,
    );
    _tellBar();
  }

  /// [_timeBarShown], or null while the page is laid out and it is not
  /// known.
  bool? get _barOnPage =>
      _pageHeight == null && _panel.isOpen && panelTakesSide(context)
      ? null
      : _timeBarShown;

  void _tellBar() {
    if (!mounted) return;
    if (_barOnPage case final on?) _chartTime.setBarOnPage(on);
  }

  bool _barCheckDue = false;

  /// Tells the chart time, after this frame, whether its bar is on the page.
  void _tellBarSoon() {
    if (_barCheckDue) return;
    _barCheckDue = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _barCheckDue = false;
      _tellBar();
    });
  }

  /// A tap picked a row: the time there, once it is drawn.
  final _panelTime = PanelTime();

  /// When the boat is at [at], as the open panel has it; null if that is no
  /// place on its route.
  Future<int?> _askTime(
    ({String plugin, String panel}) open,
    LatLng at,
    double zoom,
    double radiusPx,
  ) async {
    try {
      return await widget.api.pluginTimeNear(
        open.plugin,
        open.panel,
        LatLonDto(lat: at.latitude, lon: at.longitude),
        zoom,
        radiusPx,
      );
    } catch (e) {
      // Plugins are an extra: the tap goes on as the chart's.
      debugPrint('Could not ask the plugin for the time there: $e');
      return null;
    }
  }

  /// Looks at what the open panel shows, over the chart or beside it.
  void _lookForFit() {
    final open = _openPanel;
    if (open == null || !mounted) return;
    try {
      final tree = widget.api.pluginPanel(open.plugin, open.panel);
      if (tree == null) return;
      _fit.see(
        open.plugin,
        open.panel,
        tree,
        may: _panelPlugin != null && !isWide(context),
      );
    } catch (e) {
      debugPrint('Could not read the panel: $e');
    }
  }

  /// Fits [b] into what a half panel leaves of the chart, once. A point is
  /// only brought into view, at the zoom it has.
  void _fitFound(String plugin, String panel, BoundsDto b) {
    final size = _panelSize;
    if (!mounted ||
        !_mapReady ||
        size == null ||
        _panelPlugin != (plugin: plugin, panel: panel) ||
        _panel.canGoBack ||
        isWide(context) ||
        _viewArea != null ||
        _viewAreaBlocked) {
      return;
    }
    final camera = _map.camera;
    final chart = Offset.zero & camera.nonRotatedSize;
    final free = chart.intersect(size.free(PanelHeight.half));
    final margin = DhruvaSizes.of(context).gapLarge;
    final room = free.deflate(margin);
    if (room.width <= 0 || room.height <= 0) return;
    if (b.south == b.north && b.west == b.east) {
      final at = LatLng(b.south, lonNear(b.west, camera.center.longitude));
      final on = camera.latLngToScreenOffset(at);
      if (room.contains(on)) return;
      _pauseFollowingForPanel(at);
      _map.move(
        camera.screenOffsetToLatLng(
          camera.nonRotatedSize.center(on - room.center),
        ),
        camera.zoom,
      );
      return;
    }
    _pauseFollowingForPanel(camera.center);
    _fitBounds(
      b,
      padding: EdgeInsets.fromLTRB(
        room.left,
        room.top,
        chart.width - room.right,
        chart.height - room.bottom,
      ),
    );
    // Not moved again for a spot that was kept in sight.
    for (final spot in _tapped) {
      spot.moved = true;
    }
  }

  /// As when the chart moves for a spot: following pauses, and comes back
  /// when the panel closes unless the chart was moved by hand.
  void _pauseFollowingForPanel(LatLng at) {
    if (!_following) return;
    if (_panelSpot == null) {
      final spot = _panelSpot = TapSpot(at, ringed: false)..moved = true;
      _tapped.add(spot);
    }
    _panelSpot!.wasFollowing = true;
    setState(() => _following = false);
  }

  void _noteBars() =>
      _panelBars.value = _instrumentsHeight + _timeBarHeight + _barsHeight;

  /// The message that is up, for the panel's layer to show again where the
  /// panel lies on it.
  final _notice = ValueNotifier<ChartNotice?>(null);

  /// The time bar is on the panel's layer: a panel over a narrow chart would
  /// lie on it.
  bool get _timeBarRides => _panel.isOpen && !isWide(context);

  /// The slider is open under the time's line while a route is followed;
  /// closed again for each route.
  bool _timeBarOpen = false;
  String? _timeBarRoute;

  Widget? _timeBar({Key? key, TimeBarPart part = TimeBarPart.all}) {
    // Also when only the bar's own builder runs.
    _tellBarSoon();
    if (!_timeBarShown) return null;
    // On a phone a followed route folds the bar to one line.
    final folds = _activeRoute != null && !isWide(context);
    return TimeBar(
      key: key,
      controller: _chartTime,
      units: PanelUnits.fromPrefs(_tidePrefs.value),
      onGap: _openPanelOf,
      folded: folds && (!_timeBarOpen || (!_timeBarRides && !_sliderFits)),
      onFold: folds ? (folded) => setState(() => _timeBarOpen = !folded) : null,
      part: part,
    );
  }

  /// Whether the time, the route and the figures stand in a column at the
  /// right: a phone on its side that follows a route, with nothing else
  /// taking the chart or its side. Not in a MOB: the MOB strip needs more
  /// than the column leaves, so the layout is the one the strip has whole.
  bool _figuresAtSide(BuildContext context) {
    if (_activeRoute == null ||
        _panel.isOpen ||
        widget.mob.active ||
        widget.mob.placingId != null ||
        _edit != null ||
        _areaEdit != null ||
        _placePick != null ||
        _viewArea != null ||
        !panelTakesSide(context)) {
      return false;
    }
    final sizes = DhruvaSizes.of(context);
    final pad = MediaQuery.paddingOf(context);
    return MediaQuery.sizeOf(context).width -
            pad.horizontal -
            sizes.followColumnWidth >=
        sizes.sideStripWidth;
  }

  /// [_figuresAtSide] as the page was last built.
  bool _atSide = false;

  /// The folded time bar's height under the chart, as last seen.
  double _timeBarLine = 0;

  /// The slider is under the chart only while that leaves the MOB button
  /// its room: the strips and the first figures come first.
  bool get _sliderFits {
    final page = _pageHeight;
    if (page == null) return !_overChart;
    final sizes = DhruvaSizes.of(context);
    return page -
            _barsHeight -
            (_atSide ? 0 : _timeBarLine) -
            sizes.timeBarButton >=
        sizes.mobButton + 2 * sizes.mapButtonGap;
  }

  /// The height the page keeps over the figures while a route is followed
  /// on an upright phone, or in a MOB either way round (the MOB button
  /// needs it); null where the layout is as ever.
  double? _followKeep(BuildContext context) {
    if (_pickKeep(context) case final keep?) return keep;
    if (_activeRoute == null ||
        _atSide ||
        isWide(context) ||
        _panel.isOpen ||
        _edit != null ||
        (MediaQuery.orientationOf(context) != Orientation.portrait &&
            !widget.mob.active)) {
      return null;
    }
    final sizes = DhruvaSizes.of(context);
    return math.max(
          MediaQuery.sizeOf(context).height * _followChartShare,
          sizes.mobButton + 2 * sizes.mapButtonGap,
        ) +
        _timeBarHeight;
  }

  /// The column at the right of a phone on its side: the time, the route
  /// and the figures, in one scroll, clear of the system's bar. A cut-out
  /// at the left is the chart's side, so it takes nothing from the column.
  Widget _followColumn() {
    final theme = Theme.of(context);
    return MediaQuery.removePadding(
      context: context,
      removeLeft: true,
      child: Material(
        key: const Key('followColumn'),
        color: theme.extension<DhruvaColors>()!.panel,
        child: SafeArea(
          child: _FollowColumn(
            time: ListenableBuilder(
              listenable: Listenable.merge([_tidePrefs, _chartTime]),
              builder: (context, _) =>
                  _timeBar(part: TimeBarPart.line) ?? const SizedBox.shrink(),
            ),
            figures: _instruments(lineAbove: true),
          ),
        ),
      ),
    );
  }

  Widget _instruments({bool lineAbove = false}) => ValueListenableBuilder<bool>(
    valueListenable: widget.foldedListenable,
    builder: (context, folded, _) => _withBearings(
      (mode) => InstrumentStrip(
        fix: _fix,
        shown: _shown,
        follow: _follow,
        folded: folded,
        onFoldChanged: widget.onSetFolded,
        bearings: mode,
        cogMagDeg: _cogMag,
        variation: _var,
        model: _model,
        onPositionTap: _openPositionPanel,
        // With no position, a route's numbers are old ones too.
        old: _old || _fix == null,
        followLine: _followLine(),
        columns: !isWide(context),
        lineAbove: lineAbove,
      ),
    ),
  );

  double get _timeBarPlace {
    if (!_chartTime.visible || !_timeBarShown) return 0;
    // Never more than the page has, before its height here is known.
    final page = _pageHeight ?? _pageSeen;
    return page == null
        ? _timeBarHeld
        : math.min(_timeBarHeld, math.max(0, page - _barsHeight));
  }

  double get _timeBarHeld {
    final size = _panelSize;
    final rider = size?.rider ?? 0;
    // Beside the panel it is narrower, and may be taller than under the
    // chart.
    if (size != null && size.side && _timeBarSlot > 0) return _timeBarSlot;
    return rider > 0 ? rider : _timeBarSlot;
  }

  /// [figures] in the width a panel beside the chart leaves. A low panel
  /// ends above them, so they have the whole width, unless the page is too
  /// short for that.
  Widget _besidePanel(Widget figures) => Builder(
    builder: (context) {
      final size = _panelSize;
      final beside =
          size != null &&
          size.side &&
          _panel.isOpen &&
          MediaQuery.orientationOf(context) == Orientation.landscape &&
          !isWide(context) &&
          (_panel.height != PanelHeight.low ||
              // During a pick the figures give way to a low card that fits.
              (_pickBesidePanel(context) != null
                  ? _pickBarCovered(context)
                  : size.low >= size.page.height)) &&
          // A very wide panel on a small phone leaves no room for a number.
          MediaQuery.sizeOf(context).width - size.width - size.safe.right >=
              DhruvaSizes.of(context).stripBesideMin;
      return Padding(
        padding: EdgeInsets.only(
          right: beside ? size.width + size.safe.right : 0,
        ),
        // The panel is between the figures and the system's bar.
        child: MediaQuery.removePadding(
          context: context,
          removeRight: beside,
          child: figures,
        ),
      );
    },
  );

  /// The panel over the live chart. It is over the chart and the figures,
  /// under the strips, and above the keyboard.
  Widget _panelLayer() => Builder(
    builder: (context) {
      final keyboard = MediaQuery.viewInsetsOf(context).bottom;
      final safe = MediaQuery.paddingOf(context).bottom;
      return Padding(
        padding: EdgeInsets.only(bottom: keyboard),
        child: ListenableBuilder(
          listenable: Listenable.merge([_panelBars, _notice]),
          builder: (context, _) => Stack(
            children: [
              ChartPanel(
                controller: _panel,
                bars: math.max(0, _panelBars.value - safe - keyboard),
                onSize: _panelSized,
                leave: _overChart ? DhruvaSizes.of(context).sideStripWidth : 0,
                rider: !_timeBarRides
                    ? null
                    : ListenableBuilder(
                        listenable: Listenable.merge([_tidePrefs, _chartTime]),
                        builder: (context, _) =>
                            _timeBar(key: _timeBarKey) ??
                            const SizedBox.shrink(),
                      ),
                riderFoot: _instrumentsHeight + _barsHeight - keyboard,
                notice: isWide(context) ? null : _notice.value,
              ),
            ],
          ),
        ),
      );
    },
  );

  /// What the panel covers of a chart of size [chart], at its foot or right.
  EdgeInsets _panelCover(Size chart) {
    final size = _panelSize;
    if (!_panel.isOpen || size == null) return EdgeInsets.zero;
    final free = size.free(_panel.height);
    return EdgeInsets.only(
      right: (chart.width - free.right).clamp(0.0, chart.width),
      bottom: (chart.height - free.bottom).clamp(0.0, chart.height),
    );
  }

  /// [build] in the part of the chart the panel leaves; nothing where that
  /// has no room for a button.
  Widget _clearOfPanel(
    Widget Function(BuildContext context, BoxConstraints free) build, {
    ValueChanged<Size>? onChart,
  }) => LayoutBuilder(
    builder: (context, box) {
      onChart?.call(box.biggest);
      final cover = _panelCover(box.biggest);
      final free = cover.deflateSize(box.biggest);
      final least = DhruvaSizes.of(context).fab + MapButtons.inset(context);
      if (cover != EdgeInsets.zero && free.shortestSide < least) {
        return const SizedBox.shrink();
      }
      return Padding(
        padding: cover,
        child: MediaQuery.removePadding(
          context: context,
          // The panel is past the system's bar there.
          removeRight: cover.right > 0,
          child: Builder(
            builder: (context) => build(context, BoxConstraints.tight(free)),
          ),
        ),
      );
    },
  );

  /// Moves the chart left or up so that the spot the panel is about is in
  /// what a half panel leaves, unless the person has moved the chart since.
  void _keepSpotClear() {
    final size = _panelSize;
    final spot = _tapped.lastOrNull;
    if (!_panel.isOpen || size == null || spot == null || spot.moved) return;
    if (_placeMenu case final menu? when !menu.sheet) return;
    if (!_mapReady) return;
    final free = size.free(PanelHeight.half);
    final sizes = DhruvaSizes.of(context);
    final margin = TapMarker.sizeOf(sizes) / 2 + sizes.gap;
    final on = _map.camera.latLngToScreenOffset(spot.at);
    double past(double at, double end, double whole) =>
        end < whole ? math.max(0, at + margin - end) : 0;
    _moveSpot(
      spot,
      Offset(
        past(on.dx, free.right, size.page.width),
        past(on.dy, free.bottom, size.page.height),
      ),
    );
  }

  /// Moves the chart by [by] under [spot], and following pauses.
  void _moveSpot(TapSpot spot, Offset by) {
    if (by == Offset.zero) return;
    if (_following) {
      spot.wasFollowing = true;
      setState(() => _following = false);
    }
    final camera = _map.camera;
    _map.move(
      camera.screenOffsetToLatLng(camera.nonRotatedSize.center(by)),
      camera.zoom,
    );
  }

  /// A mark's panel goes when its mark is deleted or changed elsewhere.
  Future<void> _checkPanelMark() async {
    final shown = _panelMark;
    if (shown == null || !shown.page.mounted) return;
    final mark = shown.mark;
    try {
      final list = await widget.api.listMarksPage(0, 500, query: mark.name);
      // Something else may be there by now.
      if (!mounted || _panelMark != shown || !shown.page.mounted) return;
      final now = list.marks.where((m) => m.id == mark.id).firstOrNull;
      if (now == null && list.total > list.marks.length) return;
      if (now?.name != mark.name || now?.pos != mark.pos) _closePanel();
    } on BridgeError catch (e) {
      debugPrint('Could not read the marks: $e');
    }
  }

  /// Where a message goes, from the chart as it is now: clear of the map
  /// buttons, above what lies along the chart's foot, and never off the
  /// screen. Null before the chart is laid out.
  ({EdgeInsets margin, double maxHeight, double height})? _messagePlace(
    String message,
    String? label,
  ) {
    final body = _bodyKey.currentContext;
    final page = body?.size;
    if (body == null || page == null) return null;
    final sizes = DhruvaSizes.of(context);
    final wide = isWide(context);
    final chart = _chartSize ?? page;
    final inset = MapButtons.inset(context);
    final pad = MediaQuery.paddingOf(body);
    final noButtons = wide || (_viewArea?.over ?? false);
    final buttons = noButtons
        ? 0.0
        : _edit != null || _placing
        ? sizes.mobButton
        : MapButtons.widthFor(
            sizes,
            chart.height - inset - pad.vertical,
            chart.width - inset - pad.horizontal,
          );
    final padding = MessageLine.barPadding(sizes, action: label != null);
    // A panel beside the chart is not the chart.
    final panel = math.max(0.0, page.width - chart.width);
    // The panel over the chart: the message stays in what it leaves.
    final cover = _panelCover(page);
    final full =
        page.width -
        pad.horizontal -
        panel -
        sizes.gap -
        math.max(0.0, cover.right - pad.right);
    var width = math.max(
      0.0,
      full - (buttons > 0 ? inset + buttons + sizes.gapSmall : sizes.gap),
    );
    if (wide) {
      final needed =
          MessageLine.measure(body, message, label).naturalWidth +
          padding.horizontal;
      width = math.min(width, math.min(needed, sizes.messageMaxWidth));
    }
    final shape = MessageLine.measure(
      body,
      message,
      label,
      width: math.max(0.0, width - padding.horizontal),
    );
    // What lies under the chart: the time bar and whichever bar is up.
    final barUp =
        !_placing &&
        (_areaEdit != null ||
            _placePick != null ||
            _shownBarUp ||
            (_edit != null && !_editAtSide && !(wide && !_sidebarTooNarrow)));
    final lying = _timeBarHeight + (barUp ? _barsHeight : 0.0);
    // With no room over the panel it lies under it, and the panel's layer
    // shows it (see [_notice]).
    final room = page.height - cover.bottom - sizes.gap >= shape.height;
    final below = room ? math.max(cover.bottom, lying) : lying;
    final maxHeight = math.max(
      page.height - below - sizes.gap,
      math.min(2 * sizes.button, page.height),
    );
    final height = math.min(shape.height, maxHeight);
    var bottom = below + sizes.gap;
    // The plugins' buttons and the credit at the chart's bottom left: the
    // first to be covered on a chart too low for both.
    final corner = _bottomLeftHeight.value;
    final above = below + corner + 2 * sizes.gapSmall;
    if (corner > 0 && above + height <= page.height) bottom = above;
    return (
      margin: EdgeInsets.fromLTRB(
        sizes.gap,
        0,
        math.max(0.0, page.width - pad.horizontal - sizes.gap - width),
        math.max(0.0, math.min(bottom, page.height - height)),
      ),
      maxHeight: maxHeight,
      height: height,
    );
  }

  /// Tell why an action failed. While the data file is down the strip says
  /// why, so only that the action is not available.
  void _sayFailed(BridgeError e) =>
      _say(isDataFileError(widget.api, e) ? notAvailable : errorText(e));

  /// Run an engine call; a bridge error is told to the user, not thrown.
  bool _try(void Function() action) {
    try {
      action();
      return true;
    } on BridgeError catch (e) {
      _sayFailed(e);
      return false;
    }
  }

  /// [_try] for a call that runs off the UI isolate. False also when the
  /// screen went away meanwhile (nothing is shown then).
  Future<bool> _tryAsync(Future<void> Function() action) async {
    try {
      await action();
      return mounted;
    } on BridgeError catch (e) {
      if (mounted) _sayFailed(e);
      return false;
    }
  }

  @override
  void didUpdateWidget(ChartScreen old) {
    super.didUpdateWidget(old);
    if (old.mode != widget.mode) _applySystemUi();
  }

  @override
  void dispose() {
    if (_toldOpenPlugin != null) _setOpenPlugin(null);
    _undoTimer?.cancel();
    for (final l in _colourNotice) {
      l.removeListener(_sayColoursSoon);
    }
    _lift.dispose();
    widget.strips?.detach(_safetyStrips);
    if (widget.strips?.figuresAtSide == _figuresAtSide) {
      widget.strips?.figuresAtSide = null;
    }
    HardwareKeyboard.instance.removeHandler(_onKey);
    _viewTimer?.cancel();
    _sub?.cancel();
    _lifecycle?.dispose();
    _waitOver();
    _leaveAsked?.cancel();
    _openedSub?.cancel();
    _tides.dispose();
    for (final f in _placeFields) {
      f.dispose();
    }
    _chartTime.dispose();
    _dangerMarks.dispose();
    for (final t in _shownChips.values) {
      t.cancel();
    }
    _cm93Outline.dispose();
    _cardTimer?.cancel();
    _first.dispose();
    _offer?.dispose();
    _bottomLeftHeight.dispose();
    _notice.dispose();
    _notices.dispose();
    _gapsSettle?.cancel();
    _filePicks.dispose();
    _draftOnChart.dispose();
    _folderOutline.dispose();
    _hover.dispose();
    _sideShown.dispose();
    _ownBearings.dispose();
    _credit.dispose();
    _fit.dispose();
    _panelTime.cancel();
    unawaited(_userMoved.close());
    _menuTick.dispose();
    _recordingState.dispose();
    _panels.dispose();
    _cameraNote.dispose();
    _ownSidebarFolded.dispose();
    _anchorPreview.dispose();
    _stillTimer?.cancel();
    _packOutlines.dispose();
    _onGetCharts.dispose();
    _stillView.dispose();
    _edit?.dispose();
    _areaEdit?.dispose();
    if (_areaDone case final c? when !c.isCompleted) c.complete(null);
    _panel.removeListener(_onPanel);
    if (_ownPanel) _panel.dispose();
    _panelBars.dispose();
    widget.watch.removeListener(_closePanelForAlarms);
    widget.mob.removeListener(_closePanelForAlarms);
    widget.watch.removeListener(_alarmEndsPick);
    widget.mob.removeListener(_alarmEndsPick);
    widget.mob.removeListener(_onMobChanged);
    widget.watch.removeListener(_checkViewArea);
    _chartTime.removeListener(_live.changed);
    widget.gpsOff?.removeListener(_onGpsChanged);
    widget.api.simulating.removeListener(_onGpsChanged);
    _live.dispose();
    widget.mob.removeListener(_checkViewArea);
    widget.mob.removeListener(_syncRecording);
    _liveTrack.dispose();
    _viewArea?.controller.dispose();
    _placePick?.end(null);
    if (widget.mapController == null) _map.dispose();
    super.dispose();
  }

  void _applySystemUi() {
    // Night hides the status and navigation bars so nothing bright shows.
    SystemChrome.setEnabledSystemUIMode(
      widget.mode == ColourModeDto.night
          ? SystemUiMode.immersiveSticky
          : SystemUiMode.edgeToEdge,
    );
  }

  void _onEvent(EngineEventDto e) {
    if (!mounted) return;
    switch (e.kind) {
      case EngineEventKind.fix:
      case EngineEventKind.positionOld:
      case EngineEventKind.dataChanged:
      case EngineEventKind.dataStore:
        _menuTick.value++;
      default:
        break;
    }
    switch (e.kind) {
      case EngineEventKind.fix:
      case EngineEventKind.positionOld:
      case EngineEventKind.follow:
        _readMissing();
      default:
        break;
    }
    switch (e.kind) {
      case EngineEventKind.fix:
        final f = e.fix;
        if (f == null) return;
        _waitOver();
        setState(() {
          _fix = f;
          _positionOld = false;
          _live.changed();
          _shown = e.shown;
          _var = e.var_;
          _cogMag = e.cogMagDeg;
        });
        _liveTrack.onFix(f);
        _syncFirstStart();
        _firstPosition();
        if (_following) _centreOn(f);
      case EngineEventKind.positionOld:
        setState(() {
          // None after a stopped simulator: nothing is left to show.
          _fix = widget.api.lastFix();
          _shown = _motionOrNull(widget.api.lastMotion());
          _positionOld = _fix != null;
          if (_fix == null) {
            _var = null;
            _cogMag = null;
          }
          _live.changed();
        });
      case EngineEventKind.follow:
        setState(() {
          _follow = e.follow;
          // Arrived: the engine has stopped following.
          if (e.follow?.finished ?? false) {
            _routeRead++;
            _activeRoute = null;
          }
        });
        // No status: following started, stopped or came back (after a
        // MOB, maybe with new points). Show what the engine follows now.
        if (e.follow == null) _showFollowed();
        // After the state is set: the Routes page reads it.
        _menuTick.value++;
      case EngineEventKind.anchor:
        // Followed by AnchorWatch; this screen listens to that.
        break;
      case EngineEventKind.mob:
        // Shown by the MOB screens, not here.
        break;
      case EngineEventKind.chartsChanged:
        // The generation is part of every tile's image key, so the new
        // tile layer renders afresh instead of reusing old-chart images.
        setState(() {
          _chartsGeneration++;
          _readBands();
          _readSwitched();
          unawaited(_readCredits());
          _readS52RestoreError();
        });
        unawaited(_readCard());
        _sayDataNotices();
      case EngineEventKind.dataChanged:
        // Marks, routes or tracks changed (an import). The charts are not
        // redrawn: the generation stays as it is.
        _reloadMarks();
        _sayDataNotices();
      case EngineEventKind.dataStore:
        setState(() {
          _dataStoreError = e.dataStore;
          // The chart depths are in the same file.
          _readS52RestoreError();
        });
        if (e.dataStore == null) _reloadMarks();
        _sayDataNotices();
      case EngineEventKind.tidesChanged:
        _tides.refreshNow();
      case EngineEventKind.plugins:
        _checkPlacePick();
        if (e.plugin case final event?) _checkAreaItem(event);
        // Layers and panels follow their own events; the Menu's rows follow
        // a plugin starting or stopping.
        final k = e.plugin?.kind;
        if (k == PluginEventKind.stateChanged ||
            k == PluginEventKind.hostRestarted) {
          unawaited(_readPlugins());
        }
        if (k == PluginEventKind.panelChanged ||
            k == PluginEventKind.stateChanged ||
            k == PluginEventKind.layerChanged ||
            k == PluginEventKind.fieldsChanged ||
            k == PluginEventKind.hostRestarted) {
          unawaited(_readPlaces());
        }
        if (k == PluginEventKind.chartButtonsChanged ||
            k == PluginEventKind.stateChanged ||
            k == PluginEventKind.fieldsChanged ||
            k == PluginEventKind.layerChanged ||
            k == PluginEventKind.hostRestarted) {
          _readChartButtons();
        }
        if (k == PluginEventKind.stateChanged ||
            k == PluginEventKind.hostRestarted) {
          _closeStoppedShort();
        }
        if (k == PluginEventKind.fieldsChanged) _live.changed();
        // Field data came, went or changed, or a plugin did: read the
        // layers and the steps again now, not at the next minute.
        if (k == PluginEventKind.stateChanged ||
            k == PluginEventKind.layerChanged ||
            k == PluginEventKind.fieldsChanged ||
            k == PluginEventKind.hostRestarted) {
          unawaited(_chartTime.refresh());
        }
        if (k == PluginEventKind.jobsChanged ||
            k == PluginEventKind.hostRestarted) {
          _readJobs();
        }
        if (e.plugin case PluginEventDto(
          kind: PluginEventKind.layerChanged,
          :final plugin?,
          :final layer?,
        )) {
          _fit.layerWritten(plugin, layer);
          _panelTime.layerWritten(plugin);
        }
        if (e.plugin case PluginEventDto(
          kind: PluginEventKind.panelChanged,
          :final plugin?,
          :final panel?,
        )) {
          _panelTime.panelChanged(plugin, panel);
        }
        if (k == PluginEventKind.hostRestarted) _panelTime.cancel();
        if (k == PluginEventKind.panelChanged ||
            k == PluginEventKind.stateChanged ||
            k == PluginEventKind.hostRestarted) {
          _lookForFit();
          _readSpan();
        }
        if (k == PluginEventKind.openPanel) {
          if (e.plugin case PluginEventDto(:final plugin?, :final panel?)) {
            _pluginOpens(plugin, panel);
          }
        }
        if (k == PluginEventKind.closePanel) {
          if (e.plugin?.plugin case final plugin?) _pluginCloses(plugin);
        }
        if (k == PluginEventKind.draftsChanged) _readDrafts();
        if (k == PluginEventKind.draftFromPress) {
          if (e.plugin?.draft case final id?) _openPressedDraft(id);
        }
        if (k == PluginEventKind.draftToSave) {
          if (e.plugin?.draft case final id?) {
            unawaited(_savePressedDraft(id));
          }
        }
        if (k == PluginEventKind.noticeOver) {
          if (e.plugin?.req case final id?) _notices.over(id.toInt());
        }
        if (k == PluginEventKind.notice) {
          if (e.plugin?.notice case final n?) _notices.raise(n);
        }
        if (k == PluginEventKind.pickFile) {
          if (e.plugin case final p?) unawaited(_filePicks.handle(p));
        }
      case EngineEventKind.importProgress:
      case EngineEventKind.importEnded:
      case EngineEventKind.download:
        // Shown by the import and download screens, not here.
        break;
      case EngineEventKind.gpsRequest:
        // Applied by the GPS source, not this screen.
        break;
    }
  }

  /// The plugin whose panel is open, beside the chart or as a sheet.
  String? get _openPanelPlugin =>
      _panelPlugin?.plugin ??
      (_viewArea?.frame != null ? _viewArea?.plugin : null) ??
      (_sideShown.value ? _pluginSide?.plugin : null);

  /// The plugin whose panel shows its own job. A low one has no room to:
  /// the chip does, with its Cancel.
  String? get _jobPanelPlugin =>
      _panelPlugin != null && _panel.height == PanelHeight.low
      ? null
      : _openPanelPlugin;

  /// The plugin whose panel is open, for what it draws on the chart. Unlike
  /// [_openPanelPlugin], a panel is open while there is no room for it beside
  /// the chart, and while it is away for a place or a box picked for it.
  String? get _drawingPanelPlugin =>
      _placePick?.plugin ??
      _panelPlugin?.plugin ??
      _viewArea?.plugin ??
      _pluginSide?.plugin ??
      _areaPlugin;

  /// Looks after the next frame, when all that one action changes (a pick
  /// ends and its sheet comes back) has changed.
  void _checkOpenPluginSoon() {
    if (_openPluginCheckDue) return;
    _openPluginCheckDue = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _openPluginCheckDue = false;
      if (!mounted) return;
      final open = _drawingPanelPlugin;
      if (open == _toldOpenPlugin) return;
      _toldOpenPlugin = open;
      _setOpenPlugin(open);
    });
  }

  void _setOpenPlugin(String? plugin) {
    try {
      widget.api.setOpenPluginPanel(plugin);
    } catch (e) {
      // Plugins are an extra: the chart is unaffected.
      debugPrint('Could not say which plugin panel is open: $e');
    }
  }

  void _readChartButtons() {
    if (!mounted) return;
    try {
      final list = widget.api.pluginChartButtons();
      var switchedOff = false;
      setState(() {
        _chartButtons = list;
        // Switched off: its panel goes with its buttons, unless it is the
        // one with the switch, which stays to turn it on again. (A plugin
        // whose drawing goes with its panel has no switch: always shown.)
        if (_panelPlugin case final open?
            when !widget.api.pluginShown(open.plugin) &&
                !_pluginPanels.any(
                  (p) =>
                      p.plugin == open.plugin &&
                      p.panel == open.panel &&
                      p.menu,
                )) {
          switchedOff = true;
        }
      });
      if (switchedOff) _closePanel();
    } catch (e) {
      // Plugins are an extra: the chart is unaffected.
      debugPrint('Could not read the chart buttons: $e');
    }
  }

  void _pressed(String plugin) {
    _fit.pressed();
    _panelTime.cancel();
    _lastPress[plugin] = _filePress[plugin] = LiveValues.clock();
    _closedByPerson.remove(plugin);
  }

  void _personClosed(String plugin) => _closedByPerson.add(plugin);

  /// `open-panel`: it takes the place of whatever panel is open.
  void _pluginOpens(String plugin, String panel) {
    final at = _lastPress[plugin];
    if (_closedByPerson.contains(plugin) &&
        (at == null ||
            LiveValues.clock().difference(at) > _openPanelAfterClose)) {
      return;
    }
    // The chart is someone else's just now.
    if (_viewAreaBlocked || _placePick != null || _areaEdit != null) return;
    final info = _pluginPanels
        .where((p) => p.plugin == plugin && p.panel == panel)
        .firstOrNull;
    if (info == null || info.stopped != null) return;
    if (_pluginSide != null && !_sideFromButton) {
      _openPluginPanel(info);
    } else {
      _openButtonPanel(plugin, panel);
    }
  }

  /// `close-panel`: the plugin's own panel goes, wherever it is.
  void _pluginCloses(String plugin) {
    if (_viewArea?.plugin == plugin) _closeViewArea();
    if (_panelPlugin?.plugin == plugin) _closePanel();
    setState(() {
      if (_pluginSide?.plugin == plugin) _pluginSide = null;
    });
  }

  /// A panel a chart button opened goes with its plugin; one opened from the
  /// Menu stays and says that it stopped.
  void _closeStoppedShort() {
    final open = _panelPlugin;
    if (open == null || !_sideFromButton || !mounted) return;
    try {
      if (!_offersPanel(open.plugin, open.panel)) _closePanel();
    } catch (e) {
      debugPrint('Could not read the panels: $e');
    }
  }

  /// Is the middle of the chart outside all that [plugin] draws from fields?
  bool _midOutside(String plugin) =>
      _mapReady && _outside(plugin, _map.camera.center);

  /// Is [c] outside all that [plugin] draws from fields?
  bool _outside(String plugin, LatLng c) {
    try {
      return !widget.api
          .shownAreas(plugin)
          .any((b) => boxHolds(b, c.latitude, c.longitude));
    } catch (e) {
      debugPrint('Could not read the shown areas: $e');
      return false;
    }
  }

  /// Does anything [plugin] draws touch the chart in view? True also if
  /// it draws nothing, and while that cannot be told.
  bool _drawsInView(String plugin) {
    if (!_mapReady) return true;
    try {
      final cam = _map.camera;
      final v = cam.visibleBounds;
      // Not the bounds' own longitudes, which end at 180° (#225).
      final lons = lonsUnder(cam, Offset.zero & cam.nonRotatedSize);
      return widget.api.pluginInView(
        plugin,
        lons.west,
        v.south,
        lons.east,
        v.north,
      );
    } catch (e) {
      debugPrint('Could not read what is in view: $e');
      return true;
    }
  }

  /// Whether the time bar may go while an area is chosen: the fields go
  /// then, and nothing else on the chart may follow a time that is not now
  /// (the tide markers go too where they would).
  bool get _timeBarAside => _chartTime.time.isNow || !_chartTime.timedPlugin;

  /// Something else has the chart: its buttons make way.
  bool get _chartButtonsHidden =>
      _viewArea != null || _panelPlugin != null || _viewAreaBlocked;

  Future<void> _pressChartButton(ChartButtonDto b) async {
    _pressed(b.plugin);
    // The panel opens at once; the plugin fills it in its turn.
    if (b.opens case final panel?) _openButtonPanel(b.plugin, panel);
    try {
      await widget.api.pluginPressChartButton(b.plugin, b.id);
    } on BridgeError catch (e) {
      if (mounted) _say(errorText(e));
    }
  }

  CellContext _buttonCells(String plugin, BearingMode bearings) => CellContext(
    units: PanelUnits.fromPrefs(_tidePrefs.value),
    bearings: bearings,
    magnetic: (deg) {
      final fix = _fix;
      if (fix == null) return null;
      try {
        return widget.api.magneticBearing(fix.pos.lat, fix.pos.lon, deg);
      } catch (_) {
        return null;
      }
    },
    live: _live,
    plugin: plugin,
  );

  /// The chart page's own width: a strips column beside the chart is not
  /// room for a panel.
  double get _pageWidth =>
      _bodyKey.currentContext?.size?.width ?? MediaQuery.sizeOf(context).width;

  /// Whether a plugin's panel goes beside the chart when the chart page is
  /// [pageWidth] wide: what the open sidebar takes counts as room, because
  /// it folds for the panel.
  bool _panelHasRoom(double pageWidth) {
    final sizes = DhruvaSizes.of(context);
    return isWide(context) &&
        panelBesideChart(
          context,
          pageWidth +
              (_sidebarOpen
                  ? sizes.sidebarWidth - sizes.sidebarFoldedWidth
                  : 0),
        );
  }

  /// The sidebar is folded: by the person ([saved]), or because a plugin's
  /// panel is beside the chart (not saved: it comes back when that closes).
  bool _menuFolded(bool saved) =>
      saved || (_pluginSide != null && !_menuBesidePanel);

  /// [folded], as the sidebar's own buttons and Esc ask for it.
  void _foldMenu(bool folded) {
    if (_pluginSide != null) setState(() => _menuBesidePanel = !folded);
    // Beside a panel, folding is for the panel only.
    if (folded && _pluginSide != null) return;
    (widget.onSetSidebarFolded ?? (v) => _ownSidebarFolded.value = v)(folded);
  }

  void _setPluginSide(String plugin, String panel) {
    // Another page of the same plugin leaves the menu as the person has it.
    if (_pluginSide?.plugin != plugin) _menuBesidePanel = false;
    _pluginSide = (plugin: plugin, panel: panel);
  }

  void _openButtonPanel(String plugin, String panel) {
    final info = _pluginPanels
        .where((p) => p.plugin == plugin && p.panel == panel)
        .firstOrNull;
    final beside = _panelHasRoom(_pageWidth);
    final wants = info != null && _wantsViewArea(info);
    _closedByPerson.remove(plugin);
    _finishPlace(null, reopen: false);
    // Open already: it stays as it is, in view.
    if (!beside && !wants && _showsAlready(plugin, panel)) {
      _sideFromButton = true;
      _readJobs();
      return;
    }
    _closePanel();
    _closeViewArea();
    setState(() {
      _sideFromButton = true;
      if (beside) {
        _tidePanelId = null;
        _setPluginSide(plugin, panel);
      }
    });
    if (wants) {
      _openViewArea(info, over: !beside);
    } else if (!beside) {
      _showInPanel(plugin, panel);
    }
    _readJobs();
  }

  /// Whether this panel is the one over the chart, on top; a low one comes up.
  bool _showsAlready(String plugin, String panel) {
    if (_panelPlugin != (plugin: plugin, panel: panel) || _panel.canGoBack) {
      return false;
    }
    if (_panel.height == PanelHeight.low) _panel.height = PanelHeight.half;
    return true;
  }

  /// A plugin's panel in the panel over the live chart.
  void _showInPanel(String plugin, String panel) {
    final open = (plugin: plugin, panel: panel);
    final shown = ++_sheets;
    _panelSpotGone();
    _fit.cancel();
    // Before it opens: what listens to the panel reads this.
    _panelPlugin = open;
    final closed = _panel.open<void>(
      ChartPanelEntry(
        ownHeader: true,
        bodyScrolls: true,
        builder: (_) => _pluginPage(open),
      ),
    );
    setState(() {});
    unawaited(
      closed.whenComplete(() {
        // Another panel took its place, or the window turned wide.
        if (!mounted || shown != _sheets) return;
        _finishPlace(null, reopen: false);
        _panelSpotGone();
        setState(() => _panelPlugin = null);
      }),
    );
    // It may open on an answer not seen yet.
    _lookForFit();
  }

  /// The window crossed between wide and narrow: the plugin's panel goes
  /// from beside the chart to over it, or back.
  void _movePlugin(({String plugin, String panel}) open, bool fromButton) {
    final info = _pluginPanels
        .where((p) => p.plugin == open.plugin && p.panel == open.panel)
        .firstOrNull;
    if (info == null) return;
    if (!isWide(context)) {
      // An area chosen beside the chart goes to the sheet for it.
      _closeViewArea();
      if (_pluginSide != null) setState(() => _pluginSide = null);
    }
    _openPluginPanel(info);
    _sideFromButton = fromButton;
  }

  Widget _pluginPage(({String plugin, String panel}) open) =>
      ValueListenableBuilder<int>(
        valueListenable: _pluginPageTick,
        builder: (context, _, _) {
          final info = _pluginPanels
              .where((p) => p.plugin == open.plugin && p.panel == open.panel)
              .firstOrNull;
          // While the chart picks its area: no pick or box beside that.
          final area = switch (_viewArea) {
            final a?
                when a.over &&
                    a.plugin == open.plugin &&
                    a.panel == open.panel =>
              a,
            _ => null,
          };
          return _withBearings(
            (mode) => ValueListenableBuilder<TidePrefs>(
              valueListenable: _tidePrefs,
              builder: (context, prefs, _) => PluginPanelView(
                key: ValueKey(open),
                api: widget.api,
                plugin: open.plugin,
                pluginName: _pluginNames[open.plugin] ?? open.plugin,
                icon: _pluginIcons[open.plugin],
                panel: open.panel,
                title: info?.title,
                bearings: mode,
                mobInHeader: true,
                popsBack: true,
                onActed: () => _pressed(open.plugin),
                onClose: () {
                  _personClosed(open.plugin);
                  _finishPlace(null, reopen: false);
                  _closePanel();
                },
                pickPlace: area != null
                    ? null
                    : (node) => _pickForPanel(open, node),
                picking: _pickingIn(open.plugin, open.panel),
                back: _panelBack,
                pickArea: area != null
                    ? null
                    : (initial) => _pickAreaForPanel(open, initial),
                viewArea: area?.controller,
                live: _live,
                units: PanelUnits.fromPrefs(prefs),
              ),
            ),
          );
        },
      );

  /// The panel is low while a place is picked and then back; what was picked
  /// is kept in the chart it leaves.
  Future<PickedPlaceResult?> _pickForPanel(
    ({String plugin, String panel}) open,
    String node,
  ) async {
    final picked = _pickPlace(open.plugin, open.panel, node);
    if (_placePick != null) _panel.holdLow();
    final place = await picked;
    if (place == null || !mounted || _panelPlugin != open) return place;
    _panelSpotGone();
    final spot = _panelSpot = _spotOf(place.at);
    setState(() => _tapped.add(spot));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _keepSpotClear();
    });
    return place;
  }

  /// Drawing a box takes the whole chart: the panel closes and opens again.
  Future<GeoBoxDto?> _pickAreaForPanel(
    ({String plugin, String panel}) open,
    GeoBoxDto? initial,
  ) async {
    final height = _panel.height;
    final alarms = _alarmsStarted;
    final fromButton = _sideFromButton;
    _closePanel();
    final box = await _pickArea(initial, plugin: open.plugin);
    final info = _pluginPanels
        .where((p) => p.plugin == open.plugin && p.panel == open.panel)
        .firstOrNull;
    // Never back over an alarm that started meanwhile, or over another panel.
    if (mounted && info != null && !_panel.isOpen && alarms == _alarmsStarted) {
      _openPluginPanel(info);
      _sideFromButton = fromButton;
      _panel.height = height;
    }
    return box;
  }

  /// The picked place kept in sight beside the panel, until that goes.
  TapSpot? _panelSpot;

  void _panelSpotGone() {
    final spot = _panelSpot;
    _panelSpot = null;
    if (spot != null) _sheetClosed(spot);
  }

  /// A place to keep in sight, on the turn of the world the screen shows.
  TapSpot _spotOf(LatLonDto at) => TapSpot(
    LatLng(at.lat, lonNear(at.lon, _map.camera.center.longitude)),
    ringed: false,
  );

  /// Keeps the credit's state as the controls under it come and go.
  final _creditKey = GlobalKey();

  Widget _creditMark() => ValueListenableBuilder<String?>(
    key: _creditKey,
    valueListenable: _credit,
    builder: (context, text, _) =>
        FadingCredit(text: text, mapMoved: _userMoved.stream),
  );

  /// Bottom left of the chart: the [credit] while it shows, the colour scale
  /// and the plugins' buttons. A chart too low for them has only the buttons
  /// that have to be seen (a warning, or one for a place its plugin shows
  /// nothing of).
  Widget _chartControls(double width, double height, {required bool credit}) {
    final sizes = DhruvaSizes.of(context);
    final low = height < sizes.chartButtonsFloor;
    return ListenableBuilder(
      listenable: Listenable.merge([
        _cameraNote,
        _chartTime,
        _live,
        widget.mob,
        widget.watch,
        _onGetCharts,
        _panels,
        _tidePrefs,
      ]),
      builder: (context, _) {
        final alone = credit ? _creditMark() : const SizedBox.shrink();
        // The panel beside a small chart can leave a sliver: words stacked a
        // letter high fit nowhere. Offstage keeps the credit's fade.
        if (width < 2 * sizes.button) return Offstage(child: alone);
        if (_chartButtonsHidden) return alone;
        final t = _chartTime.time.utcMs;
        // Not even one button and its gaps: nothing extra. Nor where it would
        // squeeze the card about missing charts, whose buttons come first.
        final tiny =
            height <
            (_cardShown != null || _hiddenCardShown
                ? 3 * sizes.button + 4 * sizes.gap
                : sizes.button + 2 * sizes.gapSmall);
        final shaded = tiny
            ? null
            : _chartTime.fields
                  .where((l) => l.on_ && l.wash && fieldInRange(l, t))
                  .firstOrNull;
        // Asked once a plugin. Its button goes with what it draws, but
        // one that has to be seen stays.
        final inView = <String, bool>{};
        final drawn = [
          for (final b in _chartButtons)
            if ((!b.outsideOnly || _midOutside(b.plugin)) &&
                (ChartButtons.mustBeSeen(b) ||
                    (!tiny && (inView[b.plugin] ??= _drawsInView(b.plugin)))))
              b,
        ];
        // A low chart shows only those; the rest, and the colour key, are
        // behind one small button.
        final buttons = low
            ? drawn.where(ChartButtons.mustBeSeen).toList()
            : drawn;
        final hidden = low && !tiny
            ? drawn.where((b) => !ChartButtons.mustBeSeen(b)).toList()
            : const <ChartButtonDto>[];
        final scale = shaded == null
            ? null
            : FieldScale(
                api: widget.api,
                layer: shaded,
                mode: widget.mode,
                units: PanelUnits.fromPrefs(_tidePrefs.value),
              );
        if (low && buttons.isEmpty && hidden.isEmpty && scale == null) {
          return alone;
        }
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            // Over the low chart beside a panel the credit can need more
            // height than there is.
            if (_overChart)
              Flexible(
                child: SingleChildScrollView(
                  hitTestBehavior: HitTestBehavior.deferToChild,
                  child: alone,
                ),
              )
            else
              alone,
            // More of them than the chart is high scroll; the chart still
            // drags between them.
            Flexible(
              child: SingleChildScrollView(
                reverse: true,
                hitTestBehavior: HitTestBehavior.deferToChild,
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (scale != null && !low) ...[
                      scale,
                      SizedBox(height: sizes.gapSmall),
                    ],
                    _withBearings(
                      (mode) => ChartButtons(
                        buttons: buttons,
                        hidden: hidden,
                        colours: low ? scale : null,
                        width: width,
                        cells: (plugin) => _buttonCells(plugin, mode),
                        onPress: (b) => unawaited(_pressChartButton(b)),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        );
      },
    );
  }

  void _readJobs() {
    if (!mounted) return;
    try {
      final jobs = widget.api.pluginJobs();
      setState(() => _jobs = jobs);
      _timeShownChips(jobs);
      // The open panel shows the result itself: no chip for it later. Each
      // one taken away brings an event, and this runs again.
      // A plugin that crashed offers no panel: its open one goes, and the
      // chip is what says that the job stopped.
      final open = _jobPanelPlugin;
      if (open == null || !_offersPanel(open)) return;
      for (final j in jobs) {
        if (j.plugin == open && jobEnded(j)) {
          widget.api.pluginDismissJob(j.plugin, j.job);
        }
      }
    } catch (e) {
      // Plugins are an extra: the chart is unaffected.
      debugPrint('Could not read the plugin jobs: $e');
    }
  }

  /// A job that showed fields has said so on the chart: its chip goes.
  void _timeShownChips(List<PluginJobDto> jobs) {
    final done = {
      for (final j in jobs)
        if (j.showed && j.state == PluginJobState.done)
          (j.plugin, j.job.toInt()),
    };
    _shownChips.removeWhere((key, timer) {
      if (done.contains(key)) return false;
      timer.cancel();
      return true;
    });
    for (final j in jobs) {
      final key = (j.plugin, j.job.toInt());
      if (!done.contains(key)) continue;
      _shownChips[key] ??= Timer(
        _shownChipStays,
        () => _try(() => widget.api.pluginDismissJob(j.plugin, j.job)),
      );
    }
  }

  /// Whether a panel of [plugin] works now ([panel], or any): it does
  /// while the plugin runs.
  bool _offersPanel(String plugin, [String? panel]) =>
      widget.api.pluginPanels().any(
        (p) =>
            p.plugin == plugin &&
            (panel == null || p.panel == panel) &&
            p.stopped == null,
      );

  /// The panel the job was started from, if the plugin offers it now.
  PluginPanelInfoDto? _jobPanel(PluginJobDto j) => _pluginPanels
      .where((p) => p.plugin == j.plugin && p.panel == j.panel)
      .firstOrNull;

  /// A chip was tapped.
  void _openJobPanel(PluginJobDto j) {
    if (_jobPanel(j) case final p?) _openPluginPanel(p);
  }

  void _readDrafts() {
    try {
      final list = widget.api.drafts();
      if (mounted) setState(() => _drafts = list);
    } catch (e) {
      // Plugins are an extra: the chart is unaffected.
      debugPrint('Could not read the drafts: $e');
    }
  }

  /// A draft's sheet is being opened: its points are not here yet.
  bool _draftOpening = false;

  /// A plugin made draft [id] right after a person's press: its sheet opens
  /// at once. Never over an alarm, man overboard, a pick, a route edit or
  /// another draft: then it waits in the strip, and does not come up later.
  void _openPressedDraft(String id) {
    if (!_mayOpenDraft() || _draftOpening || _draftOnChart.value != null) {
      return;
    }
    final d = _drafts.where((d) => d.id == id).firstOrNull;
    if (d == null) return;
    // Asked again when the points are here: MOB may have been pressed.
    _showDraft(d, mayOpen: _mayOpenDraft);
  }

  /// A draft comes by itself only over the chart or a plugin's own panel
  /// sheet: never over a page the person went to since their press.
  bool _mayOpenDraft() =>
      mounted &&
      !_viewAreaBlocked &&
      (ModalRoute.of(context)?.isCurrent ?? false);

  void _showDraft(DraftDto d, {bool Function()? mayOpen}) {
    _draftOpening = true;
    unawaited(
      showDraftSheet(
        context,
        api: widget.api,
        draft: d,
        onChart: (d) {
          _draftOpening = false;
          _draftOnChart.value = d;
        },
        say: _say,
        approved: () => _draftApproved(d.kind),
        mayOpen: mayOpen,
        units: PanelUnits.fromPrefs(_tidePrefs.value),
      ).whenComplete(() => _draftOpening = false),
    );
  }

  void _draftApproved(DraftKindDto kind) {
    if (!mounted) return;
    if (kind != DraftKindDto.route) {
      _say('Saved');
      return;
    }
    _sayRouteSaved('Open', () {
      // A mode that took the chart since keeps it.
      if (!mounted || _edit != null || _areaEdit != null) return;
      if (_placePick != null) return;
      _openRoutes();
    });
  }

  void _sayRouteSaved(String label, VoidCallback onPressed) {
    _say(
      'Route saved',
      duration: const Duration(seconds: 8),
      action: (label: label, onPressed: onPressed),
    );
  }

  /// The person's press on a plugin's button already said yes to this
  /// route: it is saved wherever they are by now, with Undo.
  Future<void> _savePressedDraft(String id) async {
    if (await _tryAsync(() => widget.api.savePressedDraft(id))) {
      _sayRouteSaved(
        'Undo',
        () => unawaited(_tryAsync(() => widget.api.undoSavedDraft(id))),
      );
    } else {
      // It waits in the strip for Approve, with no event of its own.
      _readDrafts();
    }
  }

  /// The panels the Menu lists and the names of their plugins. The newest
  /// read wins.
  Future<void> _readPlugins() async {
    final gen = ++_pluginReadGen;
    try {
      final panels = widget.api.pluginPanels();
      final infos = await widget.api.plugins();
      if (!mounted || gen != _pluginReadGen) return;
      setState(() {
        _pluginPanels = panels;
        _pluginNames = {for (final i in infos) i.id: i.name};
        _pluginIcons = {for (final i in infos) i.id: i.icon};
        final side = _pluginSide;
        if (side != null &&
            !panels.any(
              (p) => p.plugin == side.plugin && p.panel == side.panel,
            )) {
          _pluginSide = null;
        }
      });
      _pluginPageTick.value++;
      // Removed: its panel goes. A stopped one is still a plugin, and its
      // panel stays to say so.
      if (_panelPlugin case final open?
          when !infos.any((i) => i.id == open.plugin)) {
        _closePanel();
      }
      // Its area goes with it, or the chart would stay taken.
      final area = _viewArea;
      if (area != null &&
          !panels.any(
            (p) => p.plugin == area.plugin && p.panel == area.panel,
          )) {
        _closeViewArea();
      }
    } catch (e) {
      // Plugins are an extra: the chart is unaffected.
      debugPrint('Could not read the plugin panels: $e');
    }
  }

  /// The places that can be dragged. The newest read wins.
  Future<void> _readPlaces() async {
    final gen = ++_placesReadGen;
    try {
      final places = await widget.api.pluginPlaces();
      if (!mounted || gen != _placesReadGen) return;
      if (!listEquals(places, _pluginPlaces)) {
        setState(() => _pluginPlaces = places);
      }
    } catch (e) {
      // Plugins are an extra: the chart is unaffected.
      debugPrint('Could not read the plugin places: $e');
    }
  }

  /// A person dragged [place] to [to]: its panel hears of it as of a pick on
  /// the chart. No panel is opened or closed.
  Future<bool> _movePlace(PluginPlaceDto place, LatLonDto to) async {
    _pressed(place.plugin);
    try {
      await widget.api.pluginUi(
        place.plugin,
        place.panel,
        place.node,
        UiActionDto(kind: UiActionKind.setPosition, at: to),
      );
    } on BridgeError catch (e) {
      if (mounted) _say(errorText(e));
      return false;
    }
    return true;
  }

  void _readBands() {
    try {
      _bands = widget.api.chartBands();
      _bandsFailed = false;
    } catch (e) {
      // Fail safe: the whole stack, as before bands.
      debugPrint('Could not read the chart bands: $e');
      _bands = const [];
      _bandsFailed = true;
    }
    _bandTiles.removeWhere((band, _) => band >= _bands.length);
    if (_bandsFailed) {
      try {
        _overlayPacksOn = widget.api.overlayPacksOn();
      } catch (e) {
        debugPrint('Could not read the overlay packs: $e');
        _overlayPacksOn = false;
      }
    }
  }

  /// Whether any overlay pack is on; read only when the bands could not be.
  bool _overlayPacksOn = false;

  late final EngineTileProvider _wholeTiles = EngineTileProvider(
    widget.api,
    () => widget.mode,
    () => _chartsGeneration,
  );
  late final EngineTileProvider _wholeOverlayTiles = EngineTileProvider(
    widget.api,
    () => widget.mode,
    () => _chartsGeneration,
    layer: EngineTileLayer.overlayPacks,
  );

  /// Where the vector charts on screen show dangers: the field tint is
  /// left clear there.
  final _dangerMarks = DangerMarks();

  /// The layers when the bands cannot be read: today's whole stack. Raster
  /// charts, vector charts, then the overlay packs.
  List<Widget> _wholeStackLayers() => [
    TileLayer(
      key: ValueKey((widget.mode, _chartsGeneration)),
      tileProvider: _wholeTiles,
      maxNativeZoom: 20,
      tileDisplay: const TileDisplay.instantaneous(),
      tileUpdateTransformer: afterFrameTileUpdates,
    ),
    VectorChartLayer(
      key: const ValueKey('vectorWhole'),
      api: widget.api,
      mode: widget.mode,
      generation: _chartsGeneration,
      dangerMarks: _dangerMarks,
    ),
    if (_overlayPacksOn)
      TileLayer(
        key: ValueKey((widget.mode, _chartsGeneration, 'overlay')),
        tileProvider: _wholeOverlayTiles,
        maxNativeZoom: 20,
        tileDisplay: const TileDisplay.instantaneous(),
        tileUpdateTransformer: afterFrameTileUpdates,
      ),
  ];

  EngineTileProvider _bandProvider(int band) => _bandTiles.putIfAbsent(
    band,
    () => EngineTileProvider(
      widget.api,
      () => widget.mode,
      () => _chartsGeneration,
      band: band,
    ),
  );

  /// One layer per band, bottom band first. The bottom band is always
  /// raster (it holds the base map and sea); the rest stay see-through
  /// where they draw nothing.
  List<Widget> _bandLayers() => _bandsFailed
      ? _wholeStackLayers()
      : [
          for (var i = _bands.length - 1; i >= 0; i--)
            if (_bands[i].vector)
              VectorChartLayer(
                // Keyed by band only: it keeps its style across mode changes and
                // drops its tiles itself when the generation or band changes.
                key: ValueKey(('vectorBand', i)),
                api: widget.api,
                mode: widget.mode,
                generation: _chartsGeneration,
                band: i,
                dangerMarks: _dangerMarks,
              )
            else
              TileLayer(
                // A new layer per mode, chart set and band: no tile of the old
                // mode, charts or order stays on screen.
                key: ValueKey((widget.mode, _chartsGeneration, i)),
                tileProvider: _bandProvider(i),
                maxNativeZoom: 20,
                tileDisplay: const TileDisplay.instantaneous(),
                tileUpdateTransformer: afterFrameTileUpdates,
              ),
        ];

  void _readDataStoreError() {
    try {
      _dataStoreError = widget.api.dataStoreError();
    } catch (e) {
      // Unknown: say so, with no button, rather than stay silent.
      _dataStoreError = DataStoreErrorDto(
        message: failedText('Marks, routes and tracks state unknown', e),
        canStartNew: false,
        cause: DataStoreCauseDto.other,
      );
    }
  }

  /// The follow note last shown, so one note is shown once.
  String? _lastFollowNote;

  /// The data file's one-off notice and the restored-follow note, as one
  /// snackbar. Read after the first frame, and again on every data event:
  /// main can open late, and the engine hands over each notice once. Each
  /// is read on its own, so one failing read loses nothing.
  void _sayDataNotices() {
    if (!mounted) return;
    final lines = <String>[];
    try {
      final notice = widget.api.takeDataNotice();
      if (notice != null) lines.add(notice);
    } catch (e) {
      debugPrint('Could not read the data notice: $e');
    }
    final note = _readFollowNote();
    if (note != null) lines.add(note);
    var groupsGone = false;
    try {
      // What the change to the new chart order has to say, each once.
      for (var n = widget.api.takeChartNotice(); n != null;) {
        switch (n) {
          case ChartNoticeDto.orderCleared:
            lines.add(
              'Dhruva now orders charts by itself, the most detailed on top.',
            );
          case ChartNoticeDto.groupCleared:
            groupsGone = true;
            lines.add('Chart groups are gone. The same charts still show.');
        }
        n = widget.api.takeChartNotice();
      }
    } catch (e) {
      debugPrint('Could not read the chart notices: $e');
    }
    if (lines.isEmpty) return;
    _say(
      lines.join('\n'),
      duration: const Duration(seconds: 8),
      action: groupsGone
          ? (label: 'Charts', onPressed: () => unawaited(_openCharts()))
          : null,
    );
  }

  /// The follow note if it is new (not the one last shown), else null.
  String? _readFollowNote() {
    String? note;
    try {
      note = widget.api.followNote();
    } catch (e) {
      debugPrint('Could not read the follow note: $e');
      return null;
    }
    if (note == _lastFollowNote) return null;
    _lastFollowNote = note;
    return note;
  }

  Future<void> _startNewDataFile() async {
    try {
      await widget.api.startNewDataFile();
    } on BridgeError catch (e) {
      if (mounted) {
        _say(errorText(e));
      }
    }
    // The engine sends `DataStore`; read as well, in case it was missed.
    if (mounted) setState(_readDataStoreError);
  }

  void _readS52RestoreError() {
    _s52SafetyM = null;
    try {
      _s52RestoreError = widget.api.s52RestoreError();
    } catch (e) {
      // Unknown: say so rather than stay silent.
      _s52RestoreError = errorText(e);
      return;
    }
    if (_s52RestoreError == null) return;
    try {
      _s52SafetyM = widget.api.s52Settings().safetyM;
    } catch (e) {
      debugPrint('Could not read the depth settings: $e');
    }
  }

  void _centreOn(PositionFixDto f) {
    if (!_mapReady) return;
    _map.move(toLatLng(f.pos), _map.camera.zoom);
  }

  void _onCentrePressed() {
    // The person has said where the chart is to be.
    _fit.handMoved();
    // With the menu of a place open, this closes it; if the chart followed
    // before, it just goes on.
    if (_placeMenu != null) {
      _closePlaceMenu();
      if (_following) {
        if (_fix case final f?) _centreOn(f);
        return;
      }
    }
    for (final spot in _tapped) {
      spot.wasFollowing = false;
    }
    if (_following) {
      setState(() => _following = false);
      return;
    }
    setState(() => _following = true);
    final f = _fix;
    if (f != null) _centreOn(f);
  }

  /// The installed packs and the chart list, for the credit line. Local
  /// reads only, at start and when the charts change.
  Future<void> _readCredits() async {
    final List<InstalledPackDto> packs;
    try {
      packs = await widget.api.installedPacks();
    } on BridgeError {
      return;
    }
    if (!mounted) return;
    _credits = PackCredits.of(packs, widget.api.charts());
    _updateCredit();
  }

  /// The credit line for the view: box checks only, no engine call.
  void _updateCredit([MapCamera? camera]) {
    if (camera == null && !_mapReady) return;
    final text = _credits.at((camera ?? _map.camera).visibleBounds);
    if (text == _credit.value) return;
    // The map may move while it lays out: set the line after the frame.
    if (SchedulerBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      SchedulerBinding.instance.addPostFrameCallback((_) {
        if (mounted) _updateCredit();
      });
      return;
    }
    _credit.value = text;
  }

  void _onMapMoved(MapCamera camera, bool hasGesture) {
    _viewArea?.controller.moved();
    _live.changed();
    _cameraNote.value = camera;
    _updateCredit(camera);
    // Not restarted by each move: a boat followed with a fast GPS would
    // never let the chart rest.
    _cardTimer ??= Timer(_cardAfter, () {
      _cardTimer = null;
      unawaited(_readCard());
    });
    if (hasGesture) {
      _first.movedByHand = _first.movedSinceDownload = true;
      _fit.handMoved();
      _userMoved.add(null);
      for (final spot in _tapped) {
        spot
          ..wasFollowing = false
          ..moved = true;
      }
    }
    if (hasGesture && _following) setState(() => _following = false);
    // A pan or zoom by hand closes the menu at the pointer.
    if (hasGesture) _closePopupMenu();
    _tides.viewChanged(TideView.fromCamera(camera));
    _saveViewSoon(camera);
    _stillTimer?.cancel();
    _stillTimer = Timer(_stillFor, () {
      if (mounted && _mapReady) _stillView.value = _map.camera.visibleBounds;
    });
  }

  Timer? _viewTimer;

  /// Set round a trackpad zoom: the controller reports its move as not made
  /// by hand.
  bool _trackpadMove = false;

  void _trackpadZoom(LatLng center, double zoom) {
    _trackpadMove = true;
    try {
      _map.move(center, zoom);
    } finally {
      _trackpadMove = false;
    }
  }

  /// Save where the chart looks once it rests, not on every frame.
  void _saveViewSoon(MapCamera camera) {
    if (widget.onViewChanged == null) return;
    _viewTimer?.cancel();
    _viewTimer = Timer(ChartScreen.viewSaveDelay, () {
      final c = camera.center;
      final view = ChartView(
        c.latitude,
        c.longitude,
        camera.zoom.clamp(ChartView.minZoom, ChartView.maxZoom),
      );
      // A view the next launch could not read back is not worth saving.
      if (ChartView.parse(view.encode()) != null) {
        widget.onViewChanged?.call(view);
      }
    });
  }

  /// Where the chart opens: on the boat if there is a fix, else the last
  /// viewed place, else the whole world.
  LatLng get _startCentre {
    final fix = _fix;
    if (fix != null) return toLatLng(fix.pos);
    final v = widget.initialView ?? ChartView.world;
    return LatLng(v.lat, v.lon);
  }

  double get _startZoom => _fix != null
      ? ChartScreen.fixZoom
      : (widget.initialView ?? ChartView.world).zoom;

  // Marks.

  Future<void> _dropMark(LatLng at) async {
    if (_viewArea != null || _placing) return;
    if (_edit != null || _areaEdit != null || _placePick != null) return;
    int marks;
    try {
      marks = (await widget.api.listMarksPage(0, 1)).total;
    } on BridgeError {
      marks = 0;
    }
    // A route edit, an area or a pick may have started while the number was
    // being read.
    if (!mounted || _edit != null || _areaEdit != null || _placePick != null) {
      return;
    }
    final mark = WaypointDto(
      id: newId(),
      name: 'Mark ${marks + 1}',
      pos: LatLonDto(lat: at.latitude, lon: at.longitude),
    );
    if (!await _tryAsync(() => widget.api.saveWaypoint(mark))) return;
    if (!mounted) return;
    _reloadMarks();
    _sayDropped(mark);
  }

  /// A new mark's message, with an Undo that deletes exactly that mark.
  void _sayDropped(WaypointDto mark) => _say(
    '${mark.name} dropped',
    duration: const Duration(seconds: 8),
    action: (
      label: 'Undo',
      onPressed: () async {
        if (!await _tryAsync(() => widget.api.deleteWaypoint(mark.id))) return;
        if (mounted) _reloadMarks();
      },
    ),
  );

  /// A mark at [pos], where the boat was held, named from the local time,
  /// with an Undo that deletes exactly that mark.
  Future<void> _addBoatMark(LatLonDto pos) async {
    final mark = WaypointDto(
      id: newId(),
      name: markHereName(DateTime.now()),
      pos: pos,
    );
    if (!await _tryAsync(() => widget.api.saveWaypoint(mark))) return;
    if (!mounted) return;
    _reloadMarks();
    _sayDropped(mark);
  }

  /// A MOB mark's sheet: where it is, and "Move mark here", which opens the
  /// chart pick mode (a cross at the map centre, "Place here" and "Cancel").
  void _openMobMark(MobMarkDto mark) {
    if (_edit != null) return;
    Widget body(BuildContext sheet, void Function(Rect)? onCovers) =>
        SheetCovers(
          onCovers: onCovers,
          child: SafeArea(
            child: ListView(
              shrinkWrap: true,
              children: [
                if (mark.pos case final pos?)
                  Padding(
                    padding: EdgeInsets.symmetric(
                      horizontal: DhruvaSizes.of(sheet).gapLarge * 1.5,
                    ),
                    child: Text(
                      mobPositionText(pos),
                      style: Theme.of(sheet).textTheme.titleMedium,
                    ),
                  ),
                ListTile(
                  key: Key('mobMoveHere_${mark.id}'),
                  leading: const Icon(Icons.pin_drop),
                  title: const Text('Move mark here'),
                  subtitle: const Text('Pick the new spot on the chart'),
                  onTap: () {
                    Navigator.of(sheet).pop();
                    widget.mob.startPlacing(mark.id);
                  },
                ),
              ],
            ),
          ),
        );
    unawaited(
      _sheetAbout(
        mark.pos == null ? null : toLatLng(mark.pos!),
        (onCovers) => showDhruvaSheet<void>(
          title: 'MOB ${mark.number}',
          // Narrow: the panel is no taller than the rows.
          bodyScrolls: isWide(context),
          context: context,
          builder: (sheet) {
            if (ChartPanelScope.maybeOf(sheet) != null) {
              _panelMobMark = (id: mark.id, page: sheet);
            }
            return body(sheet, onCovers);
          },
        ),
      ),
    );
  }

  /// "Place": the map centre is the new position, at once. Undo takes it
  /// back for 10 seconds; the old position is kept in the mark's history.
  void _placePicked() {
    final id = widget.mob.placingId;
    if (id == null) return;
    final mark = widget.mob.state.marks.where((m) => m.id == id).firstOrNull;
    if (mark == null) {
      widget.mob.cancelPlacing();
      return;
    }
    final c = _map.camera.center;
    final to = LatLonDto(lat: c.latitude, lon: c.longitude);
    final why = widget.mob.moveMark(id, to);
    if (why != null) {
      // Still placing: it can be tried again.
      _say(why);
      return;
    }
    widget.mob.cancelPlacing();
    final message = _say(
      'MOB ${mark.number} placed',
      duration: _undoFor,
      action: (label: 'Undo', onPressed: _undoPlace),
    );
    final marks = widget.mob.state.marks;
    _undo = (
      id: id,
      // As the engine has it now.
      at: marks.where((m) => m.id == id).firstOrNull?.pos ?? to,
      marks: [for (final m in marks) m.id],
    );
    _undoMessage = message;
    // The message's own time does not run under a sheet or dialog.
    _undoTimer = Timer(_undoFor, _dropUndo);
  }

  /// Take the placement back and go on placing.
  void _undoPlace() {
    final undo = _undo;
    if (undo == null) return;
    _undo = null;
    _undoTimer?.cancel();
    _undoMessage = null;
    final why = widget.mob.undoMove(undo.id);
    if (why != null) {
      _say(why);
      return;
    }
    widget.mob.startPlacing(undo.id);
    if (_mapReady) _map.move(toLatLng(undo.at), _map.camera.zoom);
  }

  Future<void> _renameInPanel(BuildContext sheet, WaypointDto mark) async {
    final shown = _panelMark;
    // Not taken away for the new name: it is opened again below. The old
    // page may be built again meanwhile, and must not note itself.
    _renamed = mark;
    _panelMark = null;
    final saved = await _renameMark(mark);
    // Closed meanwhile: it stays closed.
    if (!mounted || !sheet.mounted) return;
    if (saved == null) {
      _renamed = null;
      _panelMark = shown;
      return;
    }
    final height = _panel.height;
    _openMark(saved);
    _panel.height = height;
  }

  void _openMark(WaypointDto mark) {
    if (_edit != null) return;
    final places = _placeButtons();
    unawaited(
      _sheetAbout(
        toLatLng(mark.pos),
        (onCovers) => showDhruvaSheet<void>(
          title: mark.name,
          bodyScrolls: isWide(context),
          context: context,
          builder: (sheet) => SheetCovers(
            onCovers: onCovers,
            child: SafeArea(
              child: ListView(
                shrinkWrap: true,
                children: [
                  // Noted so that a change made elsewhere takes it away.
                  if (ChartPanelScope.maybeOf(sheet) != null)
                    Builder(
                      builder: (page) {
                        if (!identical(mark, _renamed)) {
                          _panelMark = (mark: mark, page: page);
                        }
                        return const SizedBox.shrink();
                      },
                    ),
                  Padding(
                    padding: EdgeInsets.symmetric(
                      horizontal: DhruvaSizes.of(sheet).gapLarge * 1.5,
                    ),
                    child: _fromTheBoat(mark),
                  ),
                  // What the buttons are for, under the name above.
                  if (places.isNotEmpty) ...[
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 24),
                      child: Text(
                        placePositionText(mark.pos),
                        key: const Key('placePosition'),
                        style: Theme.of(sheet).textTheme.titleMedium,
                      ),
                    ),
                    if (ChartPanelScope.maybeOf(sheet) != null)
                      SizedBox(height: DhruvaSizes.of(sheet).gap),
                    PlaceButtons(
                      buttons: places,
                      onPress: (b) => unawaited(
                        _pressPlace(b, (
                          at: mark.pos,
                          name: placeName(mark.name),
                        )),
                      ),
                    ),
                  ],
                  ListTile(
                    key: const Key('markGoTo'),
                    leading: const Icon(Icons.navigation),
                    title: const Text('Go to'),
                    onTap: () {
                      Navigator.of(sheet).pop();
                      _goTo(mark);
                    },
                  ),
                  ListTile(
                    key: const Key('markRename'),
                    leading: const Icon(Icons.edit),
                    title: const Text('Rename'),
                    onTap: () {
                      // The panel stays for the new name.
                      if (ChartPanelScope.maybeOf(sheet) != null) {
                        unawaited(_renameInPanel(sheet, mark));
                        return;
                      }
                      Navigator.of(sheet).pop();
                      unawaited(_renameMark(mark));
                    },
                  ),
                  ListTile(
                    key: const Key('markDelete'),
                    leading: const Icon(Icons.delete),
                    title: const Text('Delete'),
                    onTap: () {
                      Navigator.of(sheet).pop();
                      _deleteMark(mark);
                    },
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// A mark's distance and bearing from the boat, kept up to date while its
  /// sheet is open. Without a current position it says so: an old one is
  /// never measured from.
  Widget _fromTheBoat(WaypointDto mark) => _withBearings(
    (mode) => ListenableBuilder(
      listenable: Listenable.merge([
        _menuTick,
        widget.gpsOff,
        widget.api.simulating,
      ]),
      builder: (context, _) {
        final boat = widget.api.lastFix()?.pos;
        var text = 'Distance needs GPS';
        if (boat != null && !_noPosition) {
          final leg = legInfo(widget.api, boat, mark.pos, mode);
          text =
              '${InstrumentStrip.distance(leg.distanceNm)} nm, '
              '${leg.label} from the boat';
        }
        return Text(
          text,
          key: const Key('markAway'),
          style: Theme.of(context).textTheme.titleMedium,
        );
      },
    ),
  );

  /// The station open in the panel over the chart, to open it again beside
  /// a window turned wide.
  ({String id, Object? entry})? _station;

  void _openStation(String id) {
    _closePanel();
    final station = _tides.stations.where((s) => s.info.id == id).firstOrNull;
    unawaited(
      _sheetAbout(
        station == null ? null : LatLng(station.info.lat, station.info.lon),
        (onCovers) => showTidePanel(
          context,
          api: widget.api,
          prefs: _tidePrefs,
          id: id,
          at: _chartTime.chosen,
          onCovers: onCovers,
          openSide: (id) {
            _finishPlace(null, reopen: false);
            setState(() {
              _pluginSide = null;
              _tidePanelId = id;
            });
          },
        ),
      ),
    );
    if (!isWide(context)) _station = (id: id, entry: _panel.entry);
  }

  void _openPositionPanel() {
    final f = _fix;
    if (f == null) return;
    VariationDto? v = _var;
    if (v == null) {
      try {
        v = widget.api.variationAt(f.pos.lat, f.pos.lon);
      } catch (_) {
        return;
      }
    }
    final shown = v;
    showDhruvaSheet<void>(
      title: 'Position',
      // An area or a place being picked for a plugin is not dropped for it.
      modal: _viewArea != null || _placePick != null,
      context: context,
      builder: (sheet) => SafeArea(
        child: PositionPanel(fix: f, var_: shown, model: _model, old: _old),
      ),
    );
  }

  /// The mark as renamed; null when it was not.
  Future<WaypointDto?> _renameMark(WaypointDto mark) async {
    final name = await askText(
      context,
      title: 'Rename mark',
      initial: mark.name,
    );
    if (name == null || name.trim().isEmpty || !mounted) return null;
    final renamed = WaypointDto(
      id: mark.id,
      name: name.trim(),
      pos: mark.pos,
      sym: mark.sym,
      note: mark.note,
      createdMs: mark.createdMs,
    );
    if (!await _tryAsync(() => widget.api.saveWaypoint(renamed))) return null;
    _reloadMarks();
    return renamed;
  }

  Future<void> _deleteMark(WaypointDto mark) async {
    final ok = await confirmDelete(
      context,
      title: 'Delete mark?',
      body: '"${mark.name}" will be deleted.',
    );
    if (!ok || !mounted) return;
    if (!await _tryAsync(() => widget.api.deleteWaypoint(mark.id))) return;
    _reloadMarks();
  }

  /// A one-point route from the boat to [mark], activated at once. The
  /// route is named after [to], where that is not the point's name.
  Future<void> _goTo(WaypointDto mark, {String? to}) async {
    if (_fix == null) {
      _say('No position yet');
      return;
    }
    final route = RouteDto(
      id: newId(),
      name: 'Go to ${to ?? mark.name}',
      points: [WaypointDto(id: newId(), name: mark.name, pos: mark.pos)],
    );
    if (!await _tryAsync(() => widget.api.saveRoute(route))) return;
    if (!await _tryAsync(() => widget.api.activateRoute(route.id))) {
      // Do not leave a route the user never made in the list.
      await _tryAsync(() => widget.api.deleteRoute(route.id));
      return;
    }
    _setFollowed(route);
  }

  // Routes.

  void _startEdit([RouteDto? route]) {
    // Drawing an area or picking a place takes the chart's taps: one mode
    // at a time.
    if (_areaEdit != null || _placePick != null) return;
    // Play must not run on unseen while a route is drawn.
    _chartTime.stopPlay();
    _closeViewArea();
    _clearShown();
    setState(() {
      _following = false;
      _edit = RouteEdit(
        id: route?.id,
        name: route?.name,
        points: route?.points ?? const [],
      );
    });
  }

  void _addEditPoint(LatLng at) => _edit?.add(at);

  /// A context under the Scaffold, for sheets that sit on it.
  final _bodyKey = GlobalKey();

  /// Keeps the page's state when the window crosses the wide cut-off.
  final _scaffoldKey = GlobalKey();

  /// The outline of the CM93 area being adjusted; null when none is.
  final _cm93Outline = ValueNotifier<List<LatLng>?>(null);

  /// The area of a folder whose charts draw only closer in, while "Zoom in
  /// to see your charts" is shown: a dashed outline.
  final _folderOutline = ValueNotifier<LatLngBounds?>(null);

  /// The open offset sheet, if any: Back closes it before anything else.
  PersistentBottomSheetController? _cm93Sheet;

  /// Counts taps, so only the answer to the latest one is shown.
  int _pickSeq = 0;

  /// The open menu of a place, and the kind of the last pointer down on the
  /// chart (only a finger or a pen opens it by holding).
  OpenPlaceMenu? _placeMenu;

  /// The Esc that closed it, so the sidebar does not fold on it too.
  KeyEvent? _escapeUsed;
  PointerDeviceKind _downKind = PointerDeviceKind.touch;

  /// That press closed the menu at the pointer: it does nothing else.
  bool _downClosedMenu = false;

  /// A mode has the chart's taps.
  bool get _modeHasChart =>
      _edit != null ||
      _areaEdit != null ||
      _placePick != null ||
      _viewArea != null ||
      widget.mob.placingId != null;

  void _onChartDown(PointerDownEvent e) {
    _leaveAsked?.cancel();
    _downKind = e.kind;
    _downClosedMenu = _placeMenu?.sheet == false;
  }

  void _onMapHold(LatLng at) {
    if (holdOpensMenu(_downKind)) unawaited(_placeMenuAt(at, touch: true));
  }

  /// The boat drawn under [at], if any: its fix, and whether that is where
  /// the boat is now. Compared on the screen.
  ({PositionFixDto fix, bool current})? _boatAt(LatLng at) {
    final fix = _fix;
    if (fix == null) return null;
    // The copy of the boat nearest the pointer, across the 180th meridian.
    final drawn = LatLng(fix.pos.lat, lonNear(fix.pos.lon, at.longitude));
    final away =
        (_map.camera.latLngToScreenOffset(drawn) -
                _map.camera.latLngToScreenOffset(at))
            .distance;
    final reach = math.max(
      DhruvaSizes.of(context).pickRadius,
      BoatLayer.size / 2,
    );
    if (away > reach) return null;
    return (fix: fix, current: !_noPosition && !_old);
  }

  /// A hold or right click at [at]: the boat's menu on the boat, else a
  /// saved mark's sheet, else the menu of the place.
  Future<void> _placeMenuAt(LatLng at, {required bool touch}) async {
    if (_modeHasChart) return;
    _closePlaceMenu();
    final seq = ++_pickSeq;
    final alarms = placeAlarms(widget.watch, widget.mob);
    // Not if tapped again, or a mode or an alarm came meanwhile.
    bool wanted() =>
        mounted &&
        seq == _pickSeq &&
        !_modeHasChart &&
        !alarmStarted(alarms, placeAlarms(widget.watch, widget.mob));
    final sizes = DhruvaSizes.of(context);
    final zoom = _map.camera.zoom;
    // Read before any wait: the boat moves on.
    final boat = _boatAt(at);
    final onBoat = boat != null && boat.current ? boat.fix.pos : null;
    if (onBoat != null) {
      at = LatLng(onBoat.lat, lonNear(onBoat.lon, at.longitude));
    } else {
      final mark = await markAtTap(
        widget.api,
        _map.camera,
        at,
        radius: sizes.pickRadius,
        cellPx: sizes.clusterCellPx,
      );
      if (!wanted()) return;
      if (mark != null) {
        _openMark(mark);
        return;
      }
    }
    var found = const ObjectsAtDto(objects: []);
    try {
      found = await widget.api.objectsAt(
        at.latitude,
        onBoat?.lon ?? at.longitude,
        zoom,
        sizes.pickRadius,
        logicalPxPerMm(),
      );
    } catch (e) {
      // The menu still works without the chart's word.
      debugPrint('objectsAt failed: $e');
    }
    if (!wanted()) return;
    _openPlaceMenu(
      at,
      found,
      touch: touch,
      boat: onBoat,
      gpsOld: boat != null && !boat.current,
    );
  }

  /// [boat] is the fix held, when the boat itself was.
  void _openPlaceMenu(
    LatLng at,
    ObjectsAtDto found, {
    required bool touch,
    LatLonDto? boat,
    bool gpsOld = false,
  }) {
    final pos =
        boat ??
        LatLonDto(
          lat: at.latitude.clamp(-90.0, 90.0),
          lon: wrapLon(at.longitude),
        );
    // Following pauses while the menu is open, so the place stays put.
    final spot = TapSpot(at)..wasFollowing = _following;
    final menu = OpenPlaceMenu(
      spot: spot,
      title: boat != null ? 'Your boat' : placeTitle(found, pos),
      at: pos,
      found: found,
      onBoat: boat != null,
      gpsOld: gpsOld,
      sheet: touch && !isWide(context),
      alarms: placeAlarms(widget.watch, widget.mob),
    );
    setState(() {
      _tapped.add(spot);
      _following = false;
      _placeMenu = menu;
    });
    if (menu.sheet) _showPlaceSheet(menu);
  }

  void _showPlaceSheet(OpenPlaceMenu menu) {
    unawaited(HapticFeedback.mediumImpact());
    final closed = showDhruvaSheet<void>(
      title: menu.title,
      // The chart stays as it is behind, with the place marked on it.
      barrierColor: const Color(0x00000000),
      context: context,
      isScrollControlled: true,
      constraints: BoxConstraints(
        maxHeight:
            MediaQuery.sizeOf(context).height *
            DhruvaSizes.of(context).sheetMaxScreenFraction,
      ),
      builder: (sheet) {
        if (ChartPanelScope.maybeOf(sheet) != null) {
          // [closeSheet] is set below. A page replaced is still built once:
          // it must not take the panel's new page away.
          menu.context = sheet;
        } else {
          final navigator = Navigator.of(sheet);
          final route = ModalRoute.of(sheet);
          menu.closeSheet = () {
            if (route != null && route.isActive) navigator.removeRoute(route);
          };
          // Closed before it was up.
          if (!identical(_placeMenu, menu)) {
            WidgetsBinding.instance.addPostFrameCallback(
              (_) => menu.closeSheet?.call(),
            );
          }
        }
        return SheetCovers(
          onCovers: (rect) => _uncover(menu.spot, rect),
          child: Padding(
            key: const Key('placeMenu'),
            padding: EdgeInsets.fromLTRB(
              DhruvaSizes.of(sheet).gapLarge * 1.5,
              0,
              DhruvaSizes.of(sheet).gapLarge * 1.5,
              DhruvaSizes.of(sheet).gap,
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              spacing: DhruvaSizes.of(sheet).gap,
              children: [
                _placeAway(menu),
                if (menu.gpsOld) _gpsOldLine(sheet),
                if (PlaceCautions.any(menu.found))
                  PlaceCautions(found: menu.found),
                PlaceActionGrid(actions: _placeActions(menu)),
                PlaceActionRows(actions: _placePluginActions(menu)),
              ],
            ),
          ),
        );
      },
    );
    if (_panel.isOpen) menu.closeSheet = _closePanel;
    unawaited(
      closed.then((_) {
        // It is gone: nothing left to take away, and the panel may hold
        // something else by now.
        menu
          ..context = null
          ..closeSheet = null;
        if (mounted && identical(_placeMenu, menu)) _closePlaceMenu();
      }),
    );
  }

  /// What the menu of a place offers. Each closes it first.
  List<PlaceAction> _placeActions(OpenPlaceMenu menu) {
    void then(VoidCallback act) {
      _closePlaceMenu();
      act();
    }

    // The boat's exact fix, not the ring drawn there.
    final at = menu.onBoat ? toLatLng(menu.at) : menu.spot.at;
    final name = menu.objectName;
    return [
      PlaceAction(
        key: const Key('placeAddMark'),
        icon: Icons.add_location_alt,
        label: 'Add mark',
        onPressed: () => then(
          () => unawaited(menu.onBoat ? _addBoatMark(menu.at) : _dropMark(at)),
        ),
      ),
      // There is nowhere to go to on the boat.
      if (!menu.onBoat)
        PlaceAction(
          key: const Key('placeGoTo'),
          icon: Icons.navigation,
          label: 'Go to',
          onPressed: () => then(
            () => unawaited(
              _goTo(
                WaypointDto(
                  id: newId(),
                  name: name ?? 'Chart point',
                  pos: menu.at,
                ),
                to: name ?? 'chart point',
              ),
            ),
          ),
        ),
      PlaceAction(
        key: const Key('placeNewRoute'),
        icon: Icons.route,
        label: 'New route',
        onPressed: () => then(() {
          _startEdit();
          _addEditPoint(at);
        }),
      ),
      PlaceAction(
        key: const Key('placeInfo'),
        icon: Icons.info_outline,
        label: 'Info',
        // The ring and the pause in following go on to Info.
        onPressed: () {
          // In the panel it goes on top of the menu, and Back returns.
          final over = menu.context;
          if (over == null) _closePlaceMenu(keepSpot: true);
          unawaited(_showObjectsAt(at, info: menu, over: over));
        },
      ),
    ];
  }

  /// What plugins offer for the place: their place buttons, and the chart
  /// buttons for where they show nothing.
  List<PlaceAction> _placePluginActions(OpenPlaceMenu menu) {
    void then(VoidCallback act) {
      _closePlaceMenu();
      act();
    }

    final PickedPlaceResult place = (at: menu.at, name: null);
    return [
      for (final b in _placeButtons())
        PlaceAction(
          key: Key('placeButton_${b.plugin}_${b.command}'),
          icon: pluginIcon(_pluginIcons[b.plugin]),
          label: b.title,
          onPressed: () => then(() => unawaited(_pressPlace(b, place))),
        ),
      for (final b in _chartButtons)
        if (b.outsideOnly && _outside(b.plugin, menu.spot.at))
          PlaceAction(
            key: Key('outsideButton_${b.plugin}_${b.id}'),
            icon: pluginIcon(_pluginIcons[b.plugin]),
            onPressed: () => then(() => unawaited(_pressChartButton(b))),
            child: _withBearings(
              (mode) => Builder(
                builder: (context) {
                  final caution = Theme.of(context)
                      .extension<DhruvaColors>()!
                      .warning;
                  return Text.rich(
                    _buttonCells(b.plugin, mode).line(b.label, caution),
                    style: b.level == PluginLevelDto.warning
                        ? TextStyle(color: caution)
                        : null,
                  );
                },
              ),
            ),
          ),
    ];
  }

  /// How far the place is, as a mark's sheet says it; for the boat itself,
  /// where it was held.
  Widget _placeAway(OpenPlaceMenu menu) => menu.onBoat
      ? Builder(
          builder: (context) => Text(
            placePositionText(menu.at),
            key: const Key('boatPosition'),
            style: Theme.of(context).textTheme.titleMedium,
          ),
        )
      : _fromTheBoat(WaypointDto(id: '', name: '', pos: menu.at));

  Widget _gpsOldLine(BuildContext context) => Text(
    'GPS is old: a mark goes where you held.',
    key: const Key('placeGpsOld'),
    style: Theme.of(context).textTheme.titleMedium,
  );

  Widget _placePopup(OpenPlaceMenu menu) => Positioned.fill(
    child: LayoutBuilder(
      builder: (context, box) {
        final plugins = _placePluginActions(menu);
        return PlaceMenuPopup(
          anchor: _map.camera.latLngToScreenOffset(menu.spot.at),
          title: menu.title,
          away: menu.gpsOld
              ? Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [_placeAway(menu), _gpsOldLine(context)],
                )
              : _placeAway(menu),
          cautions: PlaceCautions.any(menu.found)
              ? PlaceCautions(found: menu.found)
              : null,
          keepClear: _mapButtonsArea(context, box),
          // The panel lies under the place.
          above: _panel.isOpen && _panelSize?.side == false,
          onOutside: _closePlaceMenu,
          children: [
            PlaceActionRows(actions: _placeActions(menu)),
            if (plugins.isNotEmpty) ...[
              const Divider(height: 1),
              PlaceActionRows(actions: plugins),
            ],
          ],
        );
      },
    ),
  );

  /// Where MOB and the buttons under it are on a chart of [box]; none where
  /// they are in the sidebar or away.
  Rect? _mapButtonsArea(BuildContext context, BoxConstraints box) {
    if (isWide(context)) return null;
    // With the panel open they are in what it leaves, and MOB is in it.
    box = BoxConstraints.tight(
      _panelCover(box.biggest).deflateSize(box.biggest),
    );
    final sizes = DhruvaSizes.of(context);
    final inset = MapButtons.inset(context);
    final pad = MediaQuery.paddingOf(context);
    final height = box.maxHeight - inset - pad.vertical;
    final width = box.maxWidth - inset - pad.horizontal;
    final right = box.maxWidth - inset - pad.right;
    return Rect.fromLTRB(
      right - MapButtons.widthFor(sizes, height, width),
      pad.top + MapButtons.mobTop(sizes, height, width),
      right,
      box.maxHeight - inset - pad.bottom,
    );
  }

  /// Takes the menu away, with the ring unless [keepSpot]; following goes
  /// on.
  void _closePlaceMenu({bool keepSpot = false}) {
    final menu = _placeMenu;
    if (menu == null) return;
    _placeMenu = null;
    menu.closeSheet?.call();
    if (keepSpot) {
      setState(() {});
    } else {
      _sheetClosed(menu.spot);
    }
  }

  /// The chart stays live behind the panel: only the menu at the pointer is
  /// closed by using it.
  void _closePopupMenu() {
    if (_placeMenu?.sheet == false) _closePlaceMenu();
  }

  /// An alarm or MOB closes the menu.
  void _checkPlaceMenu() {
    final menu = _placeMenu;
    if (menu == null) return;
    final now = placeAlarms(widget.watch, widget.mob);
    final started = alarmStarted(menu.alarms, now);
    menu.alarms = now;
    if (started) _closePlaceMenu();
  }

  /// A tap on the chart: a point while editing a route, else a plugin's line
  /// there, else the objects of the vector chart under it.
  void _onMapTap(LatLng at) {
    _panelTime.cancel();
    if (_downClosedMenu) return;
    // While placing, a tap puts the cross there.
    if (_placing) {
      _map.move(at, _map.camera.zoom);
      return;
    }
    if (_areaEdit != null || _viewArea != null) return;
    if (_placePick case final pick?) {
      unawaited(_takePlace(pick, at));
      return;
    }
    if (_edit case final edit?) {
      // With a point selected, a tap only clears the selection.
      if (edit.selected != null) {
        edit.select(null);
      } else {
        _addEditPoint(at);
      }
      return;
    }
    // An alarm or MOB: no plugin hears of the tap.
    if (_viewAreaBlocked) {
      _showObjectsAt(at);
      return;
    }
    unawaited(_pickAt(at));
  }

  /// A tap on the open panel's route moves the chart time to when the boat
  /// is there. Else the row of a plugin's list drawn there is picked, and
  /// its panel opens if it is closed. With none, the tap is the chart's.
  Future<void> _pickAt(LatLng at) async {
    final seq = ++_pickSeq;
    // Tapped again, or a mode took the chart meanwhile.
    bool dropped() =>
        !mounted ||
        seq != _pickSeq ||
        _edit != null ||
        _areaEdit != null ||
        _placePick != null ||
        _viewArea != null;
    // The place and the zoom as tapped: a pick may move the chart.
    final zoom = _map.camera.zoom;
    final radius = DhruvaSizes.of(context).pickRadius;
    final moves = _chartTime.handMoves;
    // With no time bar a tap never moves the time: nothing would say so.
    if (_openPanel case final open? when _timeBarShown) {
      final time = await _askTime(open, at, zoom, radius);
      if (dropped()) return;
      if (time != null &&
          open == _openPanel &&
          !_viewAreaBlocked &&
          _timeBarShown) {
        _chartTime.seek(time);
        return;
      }
    }
    final pick = await _askPlugins(at);
    if (dropped()) return;
    if (pick == null || _viewAreaBlocked) {
      await _showObjectsAt(at);
      return;
    }
    await _sendPick(
      pick,
      then: (wanted) async {
        final panel = (plugin: pick.plugin, panel: pick.panel);
        // Still that panel, and nothing since has had the chart or the time.
        bool still() =>
            wanted() &&
            !dropped() &&
            !_viewAreaBlocked &&
            _timeBarShown &&
            panel == _openPanel &&
            moves == _chartTime.handMoves;
        if (!still()) return false;
        final time = await _askTime(panel, at, zoom, radius);
        if (time == null || !still()) return false;
        _chartTime.seek(time);
        return true;
      },
    );
  }

  /// The row of a plugin's list drawn at [at], if any.
  Future<PanelPickDto?> _askPlugins(LatLng at) async {
    try {
      return await widget.api.pluginPickAt(
        LatLonDto(lat: at.latitude, lon: at.longitude),
        _map.camera.zoom,
        DhruvaSizes.of(context).pickRadius,
      );
    } catch (e) {
      // Plugins are an extra: the chart is unaffected.
      debugPrint('Could not ask the plugins about the tap: $e');
      return null;
    }
  }

  Future<void> _sendPick(PanelPickDto pick, {required AskTime then}) async {
    _pressed(pick.plugin);
    // Before it is sent: the redraw may come before the answer.
    _panelTime.wait(pick.plugin, pick.panel, then);
    try {
      await widget.api.pluginUi(
        pick.plugin,
        pick.panel,
        pick.node,
        UiActionDto(kind: UiActionKind.pickRow, text: pick.row),
      );
    } on BridgeError catch (e) {
      _panelTime.cancel();
      if (mounted) _say(errorText(e));
      return;
    }
    if (mounted && !_viewAreaBlocked) {
      _showPickedPanel(pick);
      // It may have been drawn before it was open: its range, then the ask.
      _readSpan();
      _panelTime.retry();
    }
  }

  /// Open the panel a pick was made in, unless it is on the screen already.
  void _showPickedPanel(PanelPickDto pick) {
    final panel = (plugin: pick.plugin, panel: pick.panel);
    if (_panelPlugin == panel || (_sideShown.value && _pluginSide == panel)) {
      return;
    }
    final info = _pluginPanels
        .where((p) => p.plugin == pick.plugin && p.panel == pick.panel)
        .firstOrNull;
    if (info == null) return;
    _openPluginPanel(info);
  }

  /// The spots whose sheets are open: in the sidebar they stack, and the
  /// top one's is marked.
  final _tapped = <TapSpot>[];

  /// The map itself, to find a spot on the screen.
  final _bodyMapKey = GlobalKey();

  late var _holdHintSeen = widget.holdHintSeen;

  /// Once per device, at the first tap on open water; never over an alarm or
  /// MOB, where it waits for another day.
  void _sayHoldHint() {
    if (_holdHintSeen || _viewAreaBlocked) return;
    _holdHintSeen = true;
    widget.onHoldHintShown?.call();
    _say(holdOpensMenu(_downKind) ? 'Hold for more' : 'Right click for more');
  }

  /// The sheet of what is at [at]. From a tap, only for something drawn.
  /// From the menu of a place ([info]): whatever is there, without the
  /// plugins' buttons, which the menu has.
  Future<void> _showObjectsAt(
    LatLng at, {
    OpenPlaceMenu? info,
    BuildContext? over,
  }) async {
    final seq = ++_pickSeq;
    // Info goes on with the menu's ring; dropped, the ring goes too.
    bool stale() {
      // With [over] the menu is still there, and keeps its ring.
      final gone =
          !mounted ||
          seq != _pickSeq ||
          _edit != null ||
          (over != null && !over.mounted);
      if (gone && mounted && info != null && over == null) {
        _sheetClosed(info.spot);
      }
      return gone;
    }

    final ObjectsAtDto found;
    if (info != null) {
      found = info.found;
    } else {
      try {
        found = await widget.api.objectsAt(
          at.latitude,
          at.longitude,
          _map.camera.zoom,
          DhruvaSizes.of(context).pickRadius,
          logicalPxPerMm(),
        );
      } catch (e) {
        debugPrint('objectsAt failed: $e');
        return;
      }
      if (stale() || !mounted) return;
      // The rest is under Info (hold, or right click).
      if (!found.onObject) {
        _sayHoldHint();
        return;
      }
    }
    // What the shown fields say there, at the chart time, read again when it
    // moves. A failure leaves them out; the objects are shown as ever.
    final fields = PlaceFields(
      read: () async => [
        for (final b in fieldBlocks(
          await widget.api.fieldsAt(at.latitude, at.longitude),
          PanelUnits.fromPrefs(_tidePrefs.value),
        ))
          (_pluginNames[b.plugin] ?? b.plugin, b),
      ],
      follow: _chartTime,
    );
    _placeFields.add(fields);
    try {
      // Not if the menu it would open over has gone meanwhile.
      if (over != null && !over.mounted) return;
      await _openObjectsSheet(
        at,
        found,
        fields,
        stale: stale,
        info: info,
        over: over,
      );
    } finally {
      _placeFields.remove(fields);
      fields.dispose();
    }
  }

  /// The places whose fields are being read: the sheets open and on the way.
  final _placeFields = <PlaceFields>{};

  Future<void> _openObjectsSheet(
    LatLng at,
    ObjectsAtDto found,
    PlaceFields fields, {
    required bool Function() stale,
    OpenPlaceMenu? info,
    BuildContext? over,
  }) async {
    await fields.refresh();
    if (stale() || !mounted) return;
    if (over != null && !over.mounted) return;
    // "Nothing here yet: get it", where the tap is outside all a plugin
    // shows.
    final offers = [
      if (info == null)
        for (final b in _chartButtons)
          if (b.outsideOnly && _outside(b.plugin, at)) b,
    ];
    final places = info == null ? _placeButtons() : const <PlaceButtonDto>[];
    if (!hasChartObjectsSheet(
      found,
      fields: fields.blocks.value,
      offers: offers.isNotEmpty,
      places: places.isNotEmpty,
    )) {
      if (info != null) _showPlaceOnly(info, over);
      return;
    }
    // What a place button sends: a mark near the tap, else the point.
    PickedPlaceResult? place;
    if (places.isNotEmpty) {
      final sizes = DhruvaSizes.of(context);
      place = await placeAtTap(
        widget.api,
        _map.camera,
        at,
        radius: sizes.pickRadius,
        cellPx: sizes.clusterCellPx,
      );
      if (stale() || !mounted) return;
    }
    // Marked while the sheet is open, however it closes.
    final spot = info?.spot ?? TapSpot(at);
    if (info == null) setState(() => _tapped.add(spot));
    // [stale] has seen that [over] is still there.
    final closed = showChartObjectsSheet(
      over ?? context,
      found,
      onCovers: (sheet) => _uncover(spot, sheet),
      fields: fields.blocks,
      places: places,
      place: place,
      onPlace: (b) {
        if (over != null) _closePanel();
        if (place case final place?) unawaited(_pressPlace(b, place));
      },
      offers: offers.isEmpty
          ? null
          : (sheet, width) => _withBearings(
              (mode) => ChartButtons(
                keyPrefix: 'outsideButton',
                buttons: offers,
                width: width,
                cells: (plugin) => _buttonCells(plugin, mode),
                onPress: (b) {
                  if (over != null) {
                    _closePanel();
                  } else {
                    Navigator.of(sheet).pop();
                  }
                  unawaited(_pressChartButton(b));
                },
              ),
            ),
      onAdjust: (area) {
        // Close the modal sheet first: nothing modal stays over the chart.
        _closeSheet();
        final at = _bodyKey.currentContext;
        if (at == null) return;
        unawaited(
          showCm93OffsetSheet(
            at,
            widget.api,
            area,
            _cm93Outline,
            onOpened: (c) {
              _cm93Sheet = c;
              unawaited(
                c.closed.then((_) {
                  if (identical(_cm93Sheet, c)) _cm93Sheet = null;
                }),
              );
            },
          ),
        );
      },
    );
    await closed;
    if (!mounted || over != null) return;
    _sheetClosed(spot);
  }

  /// Info where the chart and the fields say nothing: where it is.
  void _showPlaceOnly(OpenPlaceMenu menu, BuildContext? over) {
    final sizes = DhruvaSizes.of(context);
    unawaited(
      showDhruvaSheet<void>(
        title: menu.title,
        barrierColor: const Color(0x00000000),
        context: over != null && over.mounted ? over : context,
        builder: (sheet) => SheetCovers(
          onCovers: (rect) => _uncover(menu.spot, rect),
          child: Padding(
            padding: EdgeInsets.all(sizes.gapLarge * 1.5),
            child: Align(
              alignment: Alignment.centerLeft,
              child: _placeAway(menu),
            ),
          ),
        ),
      ).then((_) {
        // On top of the menu, the ring is still the menu's.
        if (mounted && over == null) _sheetClosed(menu.spot);
      }),
    );
  }

  /// A sheet about a spot on the chart has closed. The chart follows the
  /// boat again if it stopped only to keep the spot in view, and nothing
  /// else holds the chart now (a placement started from the sheet does).
  void _sheetClosed(TapSpot spot) {
    setState(() {
      _tapped.remove(spot);
      // Narrow: what took this one's place gives the following back later.
      if (spot.wasFollowing && !isWide(context) && _tapped.isNotEmpty) {
        _tapped.last.wasFollowing = true;
      } else if (spot.wasFollowing &&
          !_placing &&
          _edit == null &&
          _areaEdit == null &&
          _placePick == null &&
          _viewArea == null) {
        _following = true;
      }
    });
  }

  /// The buttons plugins have on a tapped place; none if they cannot be
  /// read.
  List<PlaceButtonDto> _placeButtons() {
    try {
      return widget.api.pluginPlaceButtons();
    } catch (e) {
      // Plugins are an extra: the tap shows what it always did.
      debugPrint('Could not read the place buttons: $e');
      return const [];
    }
  }

  Future<void> _pressPlace(PlaceButtonDto b, PickedPlaceResult place) async {
    // As any press: the plugin may open a panel the person had closed.
    _pressed(b.plugin);
    try {
      await widget.api.pluginPressPlace(
        b.plugin,
        b.command,
        place.at,
        place.name,
      );
    } on BridgeError catch (e) {
      if (mounted) _say(errorText(e));
    }
  }

  /// Opens a sheet about the spot [at] with [open], which is given the
  /// callback that says what the sheet covers: the chart moves so the spot
  /// stays in view.
  Future<void> _sheetAbout(
    LatLng? at,
    Future<void> Function(void Function(Rect sheet)? onCovers) open,
  ) async {
    if (at == null) return open(null);
    // No ring: the chart draws the thing itself.
    final spot = TapSpot(at, ringed: false);
    _tapped.add(spot);
    await open((sheet) => _uncover(spot, sheet));
    if (mounted) _sheetClosed(spot);
  }

  /// Moves the chart up just enough to show [spot] above [sheet], if the
  /// sheet would cover it.
  void _uncover(TapSpot spot, Rect sheet) {
    if (!mounted || _tapped.lastOrNull != spot) return;
    final chart = _bodyMapKey.currentContext?.findRenderObject();
    if (chart is! RenderBox) return;
    final camera = _map.camera;
    final on = chart.localToGlobal(camera.latLngToScreenOffset(spot.at));
    if (on.dx < sheet.left || on.dx > sheet.right) return;
    final sizes = DhruvaSizes.of(context);
    final up = on.dy + TapMarker.sizeOf(sizes) / 2 + sizes.gap - sheet.top;
    // A sheet over all the chart leaves nowhere to move it to.
    final roomAbove = sheet.top - MediaQuery.viewPaddingOf(context).top;
    if (up <= 0 || roomAbove < TapMarker.sizeOf(sizes)) return;
    _moveSpot(spot, Offset(0, up));
  }

  /// The edit Done is saving: Done pressed again saves it once.
  RouteEdit? _saving;

  Future<void> _finishEdit() async {
    final edit = _edit;
    if (edit == null || identical(_saving, edit)) return;
    _saving = edit;
    try {
      await _saveEdit(edit);
    } finally {
      if (identical(_saving, edit)) _saving = null;
    }
  }

  /// A new route under the engine's name for it, after the marks at its
  /// ends. It keeps its own if the engine cannot say.
  Future<RouteDto> _named(RouteDto route) async {
    try {
      final name = await widget.api.suggestRouteName(
        route.points.first.pos,
        route.points.last.pos,
        route.name,
      );
      return RouteDto(id: route.id, name: name, points: route.points);
    } catch (e) {
      debugPrint('Could not suggest a route name: $e');
      return route;
    }
  }

  Future<void> _saveEdit(RouteEdit edit) async {
    var route = edit.toRoute(DateTime.now());
    if (edit.isNew && route.points.isNotEmpty) {
      route = await _named(route);
      // Cancelled, or the screen went, while the engine was asked.
      if (!mounted || !identical(_edit, edit)) return;
    }
    if (!await _tryAsync(() => widget.api.saveRoute(route))) return;
    // The engine follows its own copy of the route: after editing the
    // active route, hand it the new points.
    final wasActive = _activeRoute?.id == route.id;
    var stillActive = wasActive;
    if (wasActive &&
        !await _tryAsync(() => widget.api.activateRoute(route.id))) {
      stillActive = false;
    }
    if (!mounted) return;
    if (stillActive) _routeRead++;
    // Cancelled while it was being saved: that has closed the edit already.
    final open = identical(_edit, edit);
    setState(() {
      if (open) _edit = null;
      if (stillActive) _activeRoute = route;
    });
    // Refused: the engine may still follow its copy of the old points.
    if (wasActive && !stillActive) _showFollowed();
    if (open) edit.dispose();
    // The saved route is shown, unless it is the one being followed (which
    // is drawn already).
    if (wasActive) {
      _say('${route.name} saved');
    } else {
      _showSaved(route);
    }
  }

  /// After Done: beside the chart Routes opens at [route]; on a phone it is
  /// drawn with its bar.
  void _showSaved(RouteDto route) {
    final saved = '${route.name} saved';
    // After the frame: the sidebar takes places again once the edit bar is
    // gone from it.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      // During a MOB the chart stays where the person is looking.
      if (_edit != null || widget.mob.active) {
        _say(saved);
      } else if (opensInSidebar(context)) {
        _say(saved);
        _places?.popToMenu();
        _openRoutes(route.id);
      } else {
        _showWithBar(route, say: saved);
      }
    });
  }

  /// Leave edit mode, asking first if a change would be lost.
  Future<void> _cancelEdit() async {
    final edit = _edit;
    if (edit == null) return;
    if (edit.canUndo) {
      final ok = await confirmDelete(
        context,
        title: edit.isNew ? 'Discard this route?' : 'Discard your changes?',
        body: edit.isNew
            ? 'The route you are drawing will be lost.'
            : 'Your changes to this route will be lost.',
        cancelLabel: 'Keep',
        confirmLabel: 'Discard',
      );
      if (!ok || !mounted || _edit != edit) return;
    }
    setState(() => _edit = null);
    edit.dispose();
  }

  /// System Back on the chart. Leaving the app ends its Flutter engine on
  /// Android, and with it the alarm sound and the watch, so:
  /// * in route edit mode, clear a selected point, else leave edit mode;
  /// * while the alarm screen is up, do nothing (only Stop silences it);
  /// * while armed, go to the background and keep watching;
  /// * while a download needs the service, go to the background so it
  ///   goes on;
  /// * otherwise leave the app.
  ///
  /// The last three leave the chart: they need a second Back while the
  /// message about it is up.
  void _onBack() {
    final again = _leaveAsked?.isActive ?? false;
    _leaveAsked?.cancel();
    // A sheet's menu of a place is a page of the panel, below.
    if (_placeMenu?.sheet == false) {
      _closePlaceMenu();
    } else if (_cm93Sheet case final sheet?) {
      sheet.close();
    } else if (_placePick?.list != null) {
      _closeMarkList();
    } else if (_panelBackNow case final back?) {
      back();
    } else if (_viewArea != null) {
      _closeViewArea();
    } else if (_placing) {
      widget.mob.cancelPlacing();
    } else if (_areaEdit != null) {
      _finishArea(save: false);
    } else if (_placePick != null) {
      _finishPlace(null);
    } else if (_panel.isOpen) {
      _panelBackOrClose();
    } else if (_places case final places?
        when places.usable &&
            (places.navigator?.canPop() ?? false) &&
            ModalRoute.of(context)?.isCurrent == true) {
      // A place in the sidebar: Back leaves it first.
      // maybePop: the page's PopScope decides, as for the ‹.
      unawaited(places.navigator!.maybePop());
    } else if (_edit case final edit?) {
      if (edit.selected != null) {
        edit.select(null);
      } else {
        _cancelEdit();
      }
    } else if (widget.watch.showAlarmScreen) {
      return;
    } else if (_shownBarUp) {
      _clearShown();
    } else if (!again) {
      _say('Press again to leave', duration: _leaveAgainFor);
      _leaveAsked = Timer(_leaveAgainFor, () {});
    } else {
      ScaffoldMessenger.of(context).hideCurrentSnackBar();
      _leave();
    }
  }

  void _leave() {
    if (widget.watch.armed) {
      widget.watch.moveToBackground();
    } else if (widget.downloads?.moveToBack case final toBack?) {
      // If the move fails, leave as before rather than do nothing.
      unawaited(toBack().catchError((Object _) => SystemNavigator.pop()));
    } else {
      SystemNavigator.pop();
    }
  }

  void _stopFollowing() {
    _try(widget.api.deactivateRoute);
    _showFollowed();
  }

  /// The line with the instruments, while a route is followed. It needs no
  /// position and no status.
  Widget? _followLine() {
    final route = _activeRoute;
    if (route == null) return null;
    return FollowLine(
      name: route.name,
      next: widget.api.activeRouteNext(),
      count: route.points.length,
      onOpen: _openFollowed,
      onStop: () => unawaited(_askStop(route)),
    );
  }

  /// A tap on the line: Routes, which opens at the followed route.
  void _openFollowed() {
    // The chart's taps are for something else: one thing at a time.
    if (_edit != null || _areaEdit != null || _placePick != null) return;
    // Beside the chart: not a second Routes page over the first.
    if (opensInSidebar(context)) _places?.popToMenu();
    _openRoutes();
  }

  Future<void> _askStop(RouteDto route) async {
    bool still() => _activeRoute?.id == route.id;
    final ok = await confirmStopFollowing(
      context,
      route.name,
      changes: _menuTick,
      still: still,
    );
    if (ok && mounted && still()) _stopFollowingAndSay();
  }

  void _stopFollowingAndSay() {
    final id = _activeRoute?.id;
    _stopFollowing();
    // Refused: the engine's reason has been said.
    if (id != null && _activeRoute?.id != id) _say('Stopped following');
  }

  /// Skip and its Undo are on their way to the engine.
  bool _skipping = false;

  /// Go to point [to] instead of [from], the one the screen showed; the
  /// engine refuses if that is no longer so.
  Future<void> _skipTo(String id, int from, int to, {bool undo = false}) async {
    if (_skipping) return;
    _skipping = true;
    final ok = await _tryAsync(() => widget.api.goToRoutePoint(id, from, to));
    _skipping = false;
    if (!ok || !mounted || undo) return;
    // Skipped to a point already reached: that is an arrival.
    if (widget.api.activeRouteId() != id) {
      _say('Route finished');
      return;
    }
    // The boat may have reached point [to] already: then the next one is
    // further on, and Undo must start from there.
    final next = widget.api.activeRouteNext() ?? to;
    _say(
      'Now to point ${next + 1}',
      duration: const Duration(seconds: 8),
      action: (
        label: 'Undo',
        onPressed: () => unawaited(_skipTo(id, next, from, undo: true)),
      ),
    );
  }

  /// After a call or event that may have changed following: show the
  /// route the engine follows now, with its points, not the one the call
  /// meant to leave. If the engine cannot be read, keep the line rather
  /// than hide a route.
  void _showFollowed() {
    _readMissing();
    final String? id;
    try {
      id = widget.api.activeRouteId();
    } on BridgeError {
      return;
    }
    if (!mounted) return;
    if (id != _activeRoute?.id) {
      _routeRead++;
      setState(() {
        _activeRoute = null;
        _follow = null;
      });
      _menuTick.value++;
    }
    // The same route can come back with other points (edited during a
    // MOB): read the engine's copy whenever something is followed.
    if (id != null) unawaited(_readActiveRoute());
  }

  /// A route was deleted from the list. The engine has already stopped
  /// following it: show what it follows now.
  void _routeDeleted(String id) {
    if (_shownRoute?.id == id) _clearShown();
    if (_activeRoute?.id != id) return;
    _showFollowed();
  }

  /// A route has a new name. The followed one is read from the engine
  /// again, which sends no event for a rename; following goes on.
  void _routeRenamed(String id, String name) {
    if (!mounted) return;
    if (_shownRoute case final r? when r.id == id) {
      setState(
        () => _shownRoute = RouteDto(id: id, name: name, points: r.points),
      );
    }
    if (_activeRoute?.id == id) unawaited(_readActiveRoute());
  }

  // Tracks.

  bool _isRecording() {
    try {
      return widget.api.recordingTrack() != null;
    } on BridgeError {
      return false;
    }
  }

  /// Ask which track records, and whether it is paused; a new one has its
  /// path read once. Told on each fix and old position (the menu's tick), on
  /// a MOB and when recording starts or stops.
  void _syncRecording() {
    String? id;
    try {
      id = widget.api.recordingTrack();
    } on BridgeError {
      id = null;
    }
    unawaited(_liveTrack.sync(id));
    _readRecordingState();
  }

  Future<void> _toggleRecording() async {
    if (_isRecording()) {
      if (_try(widget.api.stopTrack)) _say('Recording stopped');
    } else if (_noPosition) {
      // The button is off; the GPS dropped since it was drawn.
      _say('Start track needs GPS.');
    } else {
      final name = 'Track ${stampText(DateTime.now())}';
      if (await _tryAsync(() => widget.api.startTrack(name))) {
        _say('Recording $name');
      }
    }
    if (mounted) _menuTick.value++;
  }

  /// No current position: nothing to mark or to start a track from.
  bool get _noPosition =>
      markHereBlockedReason(
        fix: widget.api.lastFix(),
        gpsOff: widget.gpsOff?.value,
        simulating: widget.api.simulating.value,
        old: widget.api.positionIsOld(),
      ) !=
      null;

  /// Told when what the menu shows may have changed (a fix, a data change,
  /// a track started or stopped): the menu in the sidebar stays open.
  final _menuTick = ValueNotifier<int>(0);

  /// The sidebar's fold, when the app does not own it (tests).
  final _ownSidebarFolded = ValueNotifier<bool>(false);

  /// The menu. [choose] wraps a choice: the bottom sheet closes first, the
  /// sidebar just goes on. It reads the state each time it is built, so the
  /// menu is right while it stays open.
  Widget _menu({
    required void Function(VoidCallback then) choose,
    required bool showCharts,
    bool columns = false,
  }) => ListenableBuilder(
    listenable: Listenable.merge([
      widget.modeListenable,
      ?widget.colours,
      widget.watch,
      _menuTick,
    ]),
    builder: (context, _) {
      return MainMenu(
        mode: widget.modeListenable.value,
        onSetMode: (m) => choose(() => widget.onSetMode(m)),
        auto: widget.colours?.auto ?? false,
        hand: widget.colours?.hand,
        onFollowSun: () => choose(() => widget.colours?.followSun()),
        colourLine: widget.colours?.line,
        recording: _isRecording(),
        showAnchor: widget.watch.allowedHere,
        anchorArmed: widget.watch.armed,
        showCharts: showCharts,
        columns: columns,
        onPlace: (p) => choose(switch (p) {
          MenuPlace.charts => _openCharts,
          MenuPlace.marks => _openMarks,
          MenuPlace.routes => _openRoutes,
          MenuPlace.tracks => _openTracks,
          MenuPlace.anchor => _openAnchor,
          MenuPlace.settings => _openSettings,
        }),
        // One row for each panel a plugin offers, by plugin name.
        extras: [
          for (final p in _pluginPanels.where((p) => p.menu))
            (
              id: '${p.plugin}/${p.panel}',
              label: _panelRowName(p),
              icon: pluginIcon(_pluginIcons[p.plugin]),
              onTap: () => choose(() => _openPluginPanel(p)),
            ),
        ],
      );
    },
  );

  void _openMenu() {
    final side = isOnItsSide(context);
    final size = MediaQuery.sizeOf(context);
    showDhruvaSheet<void>(
      title: 'Menu',
      modal: true,
      bodyScrolls: true,
      context: context,
      isScrollControlled: true,
      tight: side,
      // On its side it takes all the height but the status bar's.
      constraints: side
          ? BoxConstraints(
              maxWidth: DhruvaSizes.of(context).sheetWidth,
              maxHeight: size.height - MediaQuery.paddingOf(context).top,
            )
          : null,
      builder: (sheet) {
        final menu = _menu(
          choose: (then) {
            Navigator.of(sheet).pop();
            then();
          },
          showCharts: false,
          columns: side,
        );
        if (!side) return SingleChildScrollView(child: menu);
        final theme = Theme.of(sheet);
        // The sheet stands off the screen's sides: only what of a notch
        // still reaches it is kept clear.
        final media = MediaQuery.of(sheet);
        final margin = math.max(
          0.0,
          (media.size.width - DhruvaSizes.of(sheet).sheetWidth) / 2,
        );
        final scroll = ScrollWithCue(
          shrinkWrap: true,
          fade: true,
          background:
              theme.bottomSheetTheme.modalBackgroundColor ??
              theme.bottomSheetTheme.backgroundColor ??
              theme.colorScheme.surfaceContainerLow,
          child: menu,
        );
        return MediaQuery(
          data: media.copyWith(
            // The bottom is the sheet's own to keep clear.
            padding: EdgeInsets.only(
              left: math.max(0, media.padding.left - margin),
              right: math.max(0, media.padding.right - margin),
            ),
          ),
          child: scroll,
        );
      },
    );
  }

  /// The plugin's name; with the panel's title after it when the plugin has
  /// more than one row in the Menu.
  String _panelRowName(PluginPanelInfoDto p) {
    final name = _pluginNames[p.plugin] ?? p.plugin;
    final many =
        _pluginPanels.where((q) => q.plugin == p.plugin && q.menu).length > 1;
    return many && p.title.isNotEmpty ? '$name: ${p.title}' : name;
  }

  /// Whether something else has the chart or the screen, so it cannot pick
  /// an area, nor a draft open by itself.
  bool get _viewAreaBlocked =>
      _edit != null ||
      _areaEdit != null ||
      _placePick != null ||
      widget.mob.placingId != null ||
      widget.mob.active ||
      widget.watch.showAlarmScreen ||
      widget.watch.state.isAlarm;

  bool _wantsViewArea(PluginPanelInfoDto p) {
    if (!_mapReady || _viewAreaBlocked) return false;
    try {
      final tree = widget.api.pluginPanel(p.plugin, p.panel);
      return tree != null && viewAreaNode(tree) != null;
    } catch (e) {
      debugPrint('Could not read the panel: $e');
      return false;
    }
  }

  /// What a full area panel leaves to the chart, so that the frame and the
  /// panel's button are still seen together.
  static const _areaKeepsFree = 1 / 3;

  /// The frame in what the panel leaves of a chart of size [chart], and the
  /// camera that shows [camera]'s view inside it.
  ({Rect frame, double zoom, LatLng centre}) _frameOver(
    Size chart,
    MapCamera camera,
  ) {
    final sizes = DhruvaSizes.of(context);
    final body = _bodyKey.currentContext!;
    final size = ChartPanelSize.of(
      page: body.size!,
      safe: MediaQuery.paddingOf(body),
      // Neither moves the part of the chart a half or full panel leaves.
      bars: 0,
      chrome: 0,
      sizes: sizes,
      keepFree: _areaKeepsFree,
      // The time bar lies on the panel while the chart time is not now.
      rider: _timeBarAside ? 0 : (_panelSize?.rider ?? 0),
    );
    return frameView(
      chart: chart,
      free: (Offset.zero & chart).intersect(size.free(_panel.height)),
      before: camera,
      margin: sizes.gap,
    );
  }

  /// Pick the area of [p] from the view. [over]: in the panel over the
  /// chart, which draws back so that all on screen is in the frame beside or
  /// above it; else the panel is beside the chart and the frame is all of it.
  void _openViewArea(PluginPanelInfoDto p, {required bool over}) {
    final camera = _map.camera;
    // The time bar is about to give the chart its room back.
    _chartTime.stopPlay();
    final bar = _timeBarAside ? _timeBarHeight : 0.0;
    final chart = Size(
      camera.nonRotatedSize.width,
      camera.nonRotatedSize.height + bar,
    );
    Rect? frame;
    ({double zoom, LatLng centre})? view;
    if (over) {
      // The same page where it is open already, so that it keeps its state.
      if (!_showsAlready(p.plugin, p.panel)) _showInPanel(p.plugin, p.panel);
      // The frame and the button under it belong together: never low.
      _panel.limit(lowest: PanelHeight.half, keepFree: _areaKeepsFree);
      final v = _frameOver(chart, camera);
      frame = v.frame;
      view = (zoom: v.zoom, centre: v.centre);
    }
    _following = false;
    final open = _ViewArea(
      plugin: p.plugin,
      panel: p.panel,
      entry: over ? _panel.entry : null,
      frame: frame,
      chart: chart,
      before: camera,
      drawnBack: view,
      controller: ViewAreaController(
        map: _map,
        frame: () =>
            _viewArea?.frame ?? Offset.zero & _map.camera.nonRotatedSize,
        send: (node, box) => widget.api.pluginUi(
          p.plugin,
          p.panel,
          node,
          UiActionDto(kind: UiActionKind.setArea, area: box),
        ),
      ),
    );
    setState(() => _viewArea = open);
    _pluginPageTick.value++;
    if (view != null) _map.move(view.centre, view.zoom);
  }

  /// The chart goes back to filling the screen with what is in the frame,
  /// and the panel over it goes too.
  void _closeViewArea() {
    final open = _viewArea;
    if (open == null) return;
    open.controller.dispose();
    final frame = open.frame;
    final camera = _map.camera;
    setState(() {
      _viewArea = null;
      if (!open.over) _pluginSide = null;
    });
    if (frame != null) {
      _map.move(
        camera.screenOffsetToLatLng(frame.center),
        camera.zoom +
            math.log(camera.nonRotatedSize.width / frame.width) / math.ln2,
      );
    }
    // Not what has taken its place.
    if (open.over && identical(_panel.entry, open.entry)) _closePanel();
  }

  /// The open panel changed: with no area item left in it, the chart is
  /// given back. A tree not there yet, or a greyed-out item, keeps it.
  void _checkAreaItem(PluginEventDto e) {
    final open = _viewArea;
    final side = _pluginSide;
    final shown = open != null ? (open.plugin, open.panel) : null;
    // Over the chart, only while the plugin's own page is on top.
    final over = _panel.canGoBack ? null : _panelPlugin;
    final of =
        shown ??
        (side != null
            ? (side.plugin, side.panel)
            : over != null
            ? (over.plugin, over.panel)
            : null);
    if (of == null) return;
    final changed =
        e.kind == PluginEventKind.hostRestarted ||
        (e.kind == PluginEventKind.panelChanged &&
            e.plugin == of.$1 &&
            e.panel == of.$2);
    if (!changed) return;
    if (open == null) {
      // An area item can come, or come back, while the panel is open.
      final info = _pluginPanels
          .where((p) => p.plugin == of.$1 && p.panel == of.$2)
          .firstOrNull;
      if (info != null && _wantsViewArea(info)) {
        _openViewArea(info, over: side == null);
      }
      return;
    }
    try {
      final tree = widget.api.pluginPanel(open.plugin, open.panel);
      if (tree != null && !hasViewArea(tree)) _endViewArea();
    } catch (e) {
      debugPrint('Could not read the panel: $e');
    }
  }

  /// The area is over but its panel stays open: beside the chart, or the
  /// same page over it, which may now go low. The camera stays.
  void _endViewArea() {
    final open = _viewArea;
    if (open == null) return;
    open.controller.dispose();
    setState(() => _viewArea = null);
    if (open.over) {
      _sideFromButton = true;
      _pluginPageTick.value++;
      _panel.limit();
    }
  }

  /// An alarm, MOB or another use of the chart closes it.
  void _checkViewArea() {
    if (!mounted) return;
    _checkPlaceMenu();
    if (_viewArea != null && _viewAreaBlocked) _closeViewArea();
    // An alarm or MOB: a range still open moves the time no more.
    if (_viewAreaBlocked) {
      _panelTime.cancel();
      _readSpan();
    }
  }

  /// The panel changed height, or the chart under it changed size (the
  /// device turned, a strip came): the frame is worked out again. The
  /// keyboard moves neither.
  void _reframe(_ViewArea open, Size chart) {
    if (!mounted || !identical(_viewArea, open)) return;
    if (MediaQueryData.fromView(View.of(context)).viewInsets.bottom > 0) return;
    final frame = _frameOver(chart, _map.camera).frame;
    final same = frame == open.frame;
    open.chart = chart;
    if (same) return;
    setState(() => open.frame = frame);
    open.controller.moved();
  }

  /// As [_reframe], and while the chart is as opening left it, it is drawn
  /// back again so that all that was on screen is still in the frame.
  void _reframeForBar(_ViewArea open) {
    final at = open.drawnBack;
    final camera = _map.camera;
    if (at == null ||
        camera.center != at.centre ||
        camera.zoom != at.zoom ||
        MediaQuery.viewInsetsOf(context).bottom > 0) {
      _reframe(open, open.chart);
      return;
    }
    final v = _frameOver(open.chart, open.before);
    setState(() => open.frame = v.frame);
    _map.move(v.centre, v.zoom);
    open.drawnBack = (zoom: v.zoom, centre: v.centre);
    open.controller.moved();
  }

  /// Tells [_reframe] when the chart under the frame changes size.
  Widget _viewAreaSizer(_ViewArea open) => Positioned.fill(
    child: LayoutBuilder(
      builder: (context, box) {
        if (box.biggest != open.chart) {
          WidgetsBinding.instance.addPostFrameCallback(
            (_) => _reframe(open, box.biggest),
          );
        }
        return const SizedBox.shrink();
      },
    ),
  );

  /// Opens [plugin]'s Menu panel, if it has one.
  VoidCallback? _openPanelOf(String plugin) {
    final p = _pluginPanels
        .where((p) => p.plugin == plugin && p.menu)
        .firstOrNull;
    return p == null ? null : () => _openPluginPanel(p);
  }

  void _openPluginPanel(PluginPanelInfoDto p) {
    // A place being picked was for the panel before this one.
    _finishPlace(null, reopen: false);
    _closedByPerson.remove(p.plugin);
    final beside = _panelHasRoom(_pageWidth);
    final wants = _wantsViewArea(p);
    if (!beside && !wants && _showsAlready(p.plugin, p.panel)) {
      _sideFromButton = false;
      _readJobs();
      return;
    }
    _closePanel();
    _closeViewArea();
    _sideFromButton = false;
    if (beside) {
      setState(() {
        _tidePanelId = null;
        _setPluginSide(p.plugin, p.panel);
      });
    }
    if (wants) {
      _openViewArea(p, over: !beside);
    } else if (!beside) {
      _showInPanel(p.plugin, p.panel);
    }
    // It may take the place of another plugin's panel.
    _readJobs();
  }

  /// A person draws the box for a plugin's area field: two corners to drag
  /// (the chart's own view, shrunk, to start from), then Done or Cancel.
  /// An [initial] box in view is shown again, the chart moved to it when its
  /// corners can't both be dragged; one out of view starts afresh where the
  /// chart is. Answers the box, or null when cancelled.
  Future<GeoBoxDto?> _pickArea(GeoBoxDto? initial, {String? plugin}) {
    // Editing a route takes the chart's taps: one mode at a time.
    if (_edit != null || _placePick != null) return Future.value(null);
    if (_areaDone case final c? when !c.isCompleted) c.complete(null);
    final done = _areaDone = Completer<GeoBoxDto?>();
    final AreaEdit edit;
    if (initial != null && _areaInView(initial)) {
      edit = AreaEdit.fromBox(initial);
      // After the frame: the bar under the chart makes the chart smaller.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && identical(_areaEdit, edit)) _showAreaCorners(initial);
      });
    } else if (_mapReady) {
      final cam = _map.camera;
      final size = cam.nonRotatedSize;
      final inner = Rect.fromLTRB(
        size.width / 4,
        size.height / 4,
        size.width * 3 / 4,
        size.height * 3 / 4,
      );
      // Not visibleBounds, which ends at 180° (#225).
      final lons = lonsUnder(cam, inner);
      final south = cam.screenOffsetToLatLng(inner.bottomLeft).latitude;
      final north = cam.screenOffsetToLatLng(inner.topLeft).latitude;
      edit = AreaEdit(
        LatLonDto(lat: south, lon: lons.west),
        LatLonDto(lat: north, lon: lons.east),
      );
    } else {
      final c = _startCentre;
      edit = AreaEdit(
        LatLonDto(lat: c.latitude - 0.5, lon: c.longitude - 0.5),
        LatLonDto(lat: c.latitude + 0.5, lon: c.longitude + 0.5),
      );
    }
    _chartTime.stopPlay();
    setState(() {
      _areaPlugin = plugin;
      _areaEdit?.dispose();
      _areaEdit = edit;
    });
    return done.future;
  }

  /// Whether any of [b] is on the chart's view. A box without height or
  /// width has no corners to drag, so it counts as out of view.
  bool _areaInView(GeoBoxDto b) {
    if (!_mapReady) return true;
    if (b.south == b.north || b.west == b.east) return false;
    final cam = _map.camera;
    final v = cam.visibleBounds;
    final lons = lonsUnder(cam, Offset.zero & cam.nonRotatedSize);
    final east = b.east < b.west ? b.east + 360 : b.east;
    return b.south <= v.north &&
        b.north >= v.south &&
        [
          -360,
          0,
          360,
        ].any((t) => b.west + t <= lons.east && east + t >= lons.west);
  }

  /// Fits the chart to [b] unless both its corners are in view and far
  /// enough apart to drag each one.
  void _showAreaCorners(GeoBoxDto b) {
    if (!_mapReady) return;
    final cam = _map.camera;
    final floor = DhruvaSizes.of(context).tapFloor;
    final east = b.east < b.west ? b.east + 360 : b.east;
    // The turn of the world nearest the screen.
    final turn =
        lonNear((b.west + east) / 2, cam.center.longitude) -
        (b.west + east) / 2;
    final sw = cam.latLngToScreenOffset(LatLng(b.south, b.west + turn));
    final ne = cam.latLngToScreenOffset(LatLng(b.north, east + turn));
    final view = (Offset.zero & cam.nonRotatedSize).deflate(floor / 2);
    final apart =
        (sw.dx - ne.dx).abs() >= floor || (sw.dy - ne.dy).abs() >= floor;
    if (apart && view.contains(sw) && view.contains(ne)) return;
    _fitBounds(
      BoundsDto(south: b.south, west: b.west, north: b.north, east: b.east),
    );
  }

  void _finishArea({required bool save}) {
    final edit = _areaEdit;
    if (edit == null) return;
    final box = save ? edit.box : null;
    setState(() {
      _areaEdit = null;
      _areaPlugin = null;
    });
    edit.dispose();
    final done = _areaDone;
    _areaDone = null;
    if (done != null && !done.isCompleted) done.complete(box);
  }

  /// A person picks a place for a plugin's position field with one tap (see
  /// [placeAtTap]). Answers null when cancelled, refused or ended.
  /// [reopen] is told whether a panel that closed for the pick comes back.
  Future<PickedPlaceResult?> _pickPlace(
    String plugin,
    String panel,
    String node, [
    Completer<bool>? reopen,
  ]) {
    // Editing a route or an area takes the chart's taps, and the crew
    // placing a MOB mark comes first.
    if (_edit != null || _areaEdit != null || widget.mob.placingId != null) {
      reopen?.complete(true);
      return Future.value(null);
    }
    _finishPlace(null, reopen: false);
    _chartTime.stopPlay();
    var label = '';
    try {
      final tree = widget.api.pluginPanel(plugin, panel);
      if (tree != null) label = panelLabel(tree, node);
    } catch (e) {
      debugPrint('Could not read the panel: $e');
    }
    final pick = _PlacePick(plugin, panel, node, label, reopen);
    setState(() => _placePick = pick);
    _pluginPageTick.value++;
    unawaited(_lookForMarks());
    return pick.done.future;
  }

  /// Whether a pick has marks to offer. Marks that cannot be read offer
  /// none.
  Future<void> _lookForMarks() async {
    final pick = _placePick;
    if (pick == null) return;
    var total = 0;
    try {
      total = (await widget.api.listMarksPage(0, 1)).total;
    } catch (e) {
      debugPrint('Could not read the marks for a pick: $e');
    }
    if (!mounted || _placePick != pick) return;
    setState(() => pick.hasMarks = total > 0);
  }

  /// The button that opens the list, while there is a list to open and a
  /// panel for it.
  VoidCallback? _marksButton(_PlacePick pick) {
    final of = (plugin: pick.plugin, panel: pick.panel);
    final hosted = isWide(context)
        ? _sideShown.value && _pluginSide == of
        : _panelPlugin == of;
    return pick.hasMarks &&
            pick.list == null &&
            _dataStoreError == null &&
            hosted
        ? () => _openMarkList(pick)
        : null;
  }

  /// The saved marks, over the plugin's page: the pick goes on.
  void _openMarkList(_PlacePick pick) {
    if (_placePick != pick || pick.list != null) return;
    // An old position is never measured from.
    final boat = _noPosition ? null : widget.api.lastFix()?.pos;
    if (isWide(context)) {
      setState(() => pick.list = (boat: boat, entry: null));
      return;
    }
    final entry = ChartPanelEntry<void>(
      title: pick.listTitle,
      wholeTitle: true,
      bodyScrolls: true,
      onClose: () => _personClosed(pick.plugin),
      builder: (_) => _markList(pick, boat),
    );
    setState(() => pick.list = (boat: boat, entry: entry));
    unawaited(
      _panel.open<void>(entry, over: true).whenComplete(() {
        // Its Back: the pick goes on, on the chart.
        if (!mounted || _placePick != pick || !_panel.isOpen) return;
        setState(() => pick.list = null);
        _panel.holdLow();
      }),
    );
  }

  Widget _markList(_PlacePick pick, LatLonDto? boat) => _withBearings(
    (mode) => MarkPickList(
      api: widget.api,
      boat: boat,
      bearings: mode,
      onPick: (place) => _pickMark(pick, place),
      // Room for the names above the keyboard.
      onSearchFocus: () {
        if (pick.list?.entry != null) _panel.height = PanelHeight.full;
      },
    ),
  );

  /// Back from the list to picking on the chart.
  void _closeMarkList() {
    final pick = _placePick;
    final list = pick?.list;
    if (pick == null || list == null) return;
    setState(() => pick.list = null);
    if (list.entry case final entry?) {
      _panel.drop(entry);
      _panel.holdLow();
    }
  }

  /// A mark of the list answers the pick as a tap on it does.
  void _pickMark(_PlacePick pick, PickedPlaceResult place) {
    if (_placePick != pick) return;
    _finishPlace(place);
    // It may be far from the chart, unlike a place that was tapped.
    WidgetsBinding.instance.addPostFrameCallback(
      (_) => _bringIntoView(place.at),
    );
  }

  /// Moves the chart, at the zoom it has, so that [place] is in what a half
  /// panel leaves of it. Following pauses, as for a tapped place.
  void _bringIntoView(LatLonDto place) {
    if (!mounted || !_mapReady) return;
    final camera = _map.camera;
    final narrow = !isWide(context);
    var free = Offset.zero & camera.nonRotatedSize;
    if (narrow) {
      final size = _panelSize;
      if (!_panel.isOpen || size == null) return;
      free = free.intersect(size.free(PanelHeight.half));
    }
    final sizes = DhruvaSizes.of(context);
    final room = free.deflate(TapMarker.sizeOf(sizes) / 2 + sizes.gap);
    if (room.width <= 0 || room.height <= 0) return;
    final at = LatLng(place.lat, lonNear(place.lon, camera.center.longitude));
    final on = camera.latLngToScreenOffset(at);
    if (room.contains(on)) return;
    if (narrow) {
      _pauseFollowingForPanel(at);
    } else if (_following) {
      setState(() => _following = false);
    }
    _map.move(
      camera.screenOffsetToLatLng(
        camera.nonRotatedSize.center(on - room.center),
      ),
      camera.zoom,
    );
  }

  /// The field of this panel a place is being picked for.
  String? _pickingIn(String plugin, String panel) {
    final pick = _placePick;
    return pick != null && pick.plugin == plugin && pick.panel == panel
        ? pick.node
        : null;
  }

  Future<void> _takePlace(_PlacePick pick, LatLng at) async {
    final seq = ++_pickSeq;
    final sizes = DhruvaSizes.of(context);
    final place = await placeAtTap(
      widget.api,
      _map.camera,
      at,
      radius: sizes.pickRadius,
      cellPx: sizes.clusterCellPx,
    );
    // Cancelled, ended or tapped again meanwhile.
    if (!mounted || _placePick != pick || seq != _pickSeq) return;
    _finishPlace(place);
  }

  void _finishPlace(PickedPlaceResult? place, {bool reopen = true}) {
    final pick = _placePick;
    if (pick == null) return;
    setState(() => _placePick = null);
    if (pick.list?.entry case final entry?) _panel.drop(entry);
    _panel.release();
    _pluginPageTick.value++;
    pick.end(place, reopen: reopen);
  }

  /// The plugin stopped or changed its panel: a pick whose field is gone or
  /// greyed out ends, and nothing is sent. After a crash the engine keeps
  /// the tree but no longer lists the panel.
  void _checkPlacePick() {
    final pick = _placePick;
    if (pick == null) return;
    UiNodeDto? tree;
    try {
      if (_offersPanel(pick.plugin, pick.panel)) {
        tree = widget.api.pluginPanel(pick.plugin, pick.panel);
      }
    } catch (e) {
      debugPrint('Could not read the panel: $e');
    }
    if (tree != null && canPickPlace(tree, pick.node)) return;
    _finishPlace(null, reopen: tree != null);
  }

  /// An alarm or MOB takes the screen: the pick ends, and no panel comes
  /// back over the chart.
  void _alarmEndsPick() {
    if (_placePick == null || !mounted) return;
    if (widget.watch.showAlarmScreen ||
        widget.mob.showFullScreen ||
        widget.mob.placingId != null) {
      _finishPlace(null, reopen: false);
    }
  }

  void _openGetCharts(LatLng centre, {bool allAreas = false}) {
    final downloads = widget.downloads;
    if (downloads == null) return;
    unawaited(
      openGetCharts(
        context,
        api: widget.api,
        downloads: downloads,
        network: widget.network ?? const DefaultNetworkState(),
        mode: widget.modeListenable,
        centre: centre,
        allAreas: allAreas,
        onShowOnChart: _showPackArea,
        chart: _chartLink(),
      ),
    );
  }

  /// What Get charts beside the chart needs from it.
  ChartLink _chartLink() {
    if (_mapReady) _stillView.value = _map.camera.visibleBounds;
    return ChartLink(
      view: _stillView,
      onOutlines: (o) {
        if (mounted) _packOutlines.value = o;
      },
      onFit: _fitPackArea,
      onOpen: _getChartsPage,
    );
  }

  /// A Get charts page came or went. That is told while the tree is built
  /// or taken down, so the card follows once the frame is done.
  void _getChartsPage(bool open) {
    _getChartsPages += open ? 1 : -1;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _onGetCharts.value = _getChartsPages > 0;
    });
  }

  /// "Show" of a pack: its area, then in to its charts where needed.
  void _showPackArea(PackBoxDto b, String? folder) {
    _showBounds(
      BoundsDto(
        south: b.southDeg,
        west: b.westDeg,
        north: b.northDeg,
        east: b.eastDeg,
      ),
    );
    if (folder != null) unawaited(_zoomToPack(folder, b));
  }

  /// "Show" on a chart folder: go to its charts with "Charts on screen"
  /// open, where it can be switched on.
  Future<void> _showFolder(PackBoxDto b, String folder) async {
    _showBounds(
      BoundsDto(
        south: b.southDeg,
        west: b.westDeg,
        north: b.northDeg,
        east: b.eastDeg,
      ),
    );
    await _zoomToPack(folder, b);
    if (mounted) await _openCharts();
  }

  /// A pack of detailed charts draws nothing when its whole area is on
  /// screen: go where the engine says they do, unless the map has moved.
  Future<void> _zoomToPack(String folder, PackBoxDto area) async {
    if (!_mapReady) return;
    final fitted = _map.camera;
    final PackViewDto? view;
    try {
      view = await widget.api.packView(folder, area, fitted.zoom.round());
    } on BridgeError catch (e) {
      debugPrint('Could not find the pack\'s charts: $e');
      return;
    }
    if (!mounted || view == null) return;
    final now = _map.camera;
    if (now.center != fitted.center || now.zoom != fitted.zoom) return;
    _map.move(LatLng(view.lat, view.lon), view.zoom.toDouble());
  }

  /// What the Settings pages need, from what the chart screen holds.
  SettingsDeps _settingsDeps() => SettingsDeps(
    colours: widget.colours,
    api: widget.api,
    watch: widget.watch,
    mode: widget.modeListenable,
    size: widget.sizeListenable,
    onSizeChanged: widget.onSetSize,
    bearings: widget.bearingsListenable ?? _ownBearings,
    onBearingsChanged: widget.onSetBearings ?? (b) => _ownBearings.value = b,
    mapCentre: () => _mapReady ? _map.camera.center : _startCentre,
    platform: widget.settingsPlatform ?? DefaultSettingsPlatform(),
    tidePrefs: _tidePrefs,
    chartImport: widget.chartImport,
    downloads: widget.downloads,
    network: widget.network,
    onShowOnChart: _showPackArea,
    onShowFolder: _showFolder,
    chart: _chartLink,
    gpsOff: widget.gpsOff,
    onTurnOnGps: _turnOnGps,
  );

  /// The strip's "Set up" (Linux): straight to Settings › GPS.
  void _openGpsSettings() {
    // From the strip above that page: it is open already.
    if (widget.strips?.gpsPageOpen ?? false) return;
    unawaited(
      openPlace<void>(
        context,
        (page) => GpsSettingsPage(deps: _settingsDeps()),
      ),
    );
  }

  void _openSettings() {
    unawaited(
      openPlace<void>(
        context,
        (page) => SettingsScreen(
          colours: widget.colours,
          api: widget.api,
          watch: widget.watch,
          mode: widget.modeListenable,
          size: widget.sizeListenable,
          onSizeChanged: widget.onSetSize,
          bearings: widget.bearingsListenable,
          onBearingsChanged: widget.onSetBearings,
          platform: widget.settingsPlatform,
          tidePrefs: _tidePrefs,
          chartImport: widget.chartImport,
          downloads: widget.downloads,
          network: widget.network,
          mapCentre: () => _mapReady ? _map.camera.center : _startCentre,
          onShowOnChart: _showPackArea,
          onShowFolder: _showFolder,
          chart: _chartLink,
          gpsOff: widget.gpsOff,
          onTurnOnGps: _turnOnGps,
          onChartSettings: _openChartLook,
        ),
      ),
    );
  }

  /// Chart settings over the map, from the Settings page [page] or, without
  /// one, from the restore strip. Back from a sheet opens Settings again.
  Future<void> _openChartLook([BuildContext? page]) async {
    final back = await showChartLook(
      from: page ?? context,
      chart: context,
      api: widget.api,
      camera: _cameraNote,
    );
    if (back && page != null && mounted) _openSettings();
  }

  void _openAnchor() {
    // From a strip above the Anchor page: it is open already.
    if (widget.strips?.anchorOnTop ?? false) return;
    unawaited(
      openPlace<void>(
        context,
        (page) => AnchorSheet(
          api: widget.api,
          watch: widget.watch,
          limitation: alarmLimitation,
          onPreviewRadius: (r) {
            if (mounted) _anchorPreview.value = r;
          },
        ),
      ),
    );
  }

  /// A GPX file another app opened with Dhruva: the same preview.
  void _importOpened(OpenedFile file) {
    if (!mounted) return;
    final path = file.path;
    if (path == null) {
      // The copy failed: say so, never silence.
      _say(file.error ?? 'Could not open the file');
      return;
    }
    importGpx(
      context,
      api: widget.api,
      files: _gpx,
      path: path,
      onShow: _showBounds,
    );
  }

  void _openMarks() {
    unawaited(
      openPlace<void>(
        context,
        (page) => MarksScreen(
          api: widget.api,
          files: _gpx,
          onShowBounds: _showBounds,
          onPreview: _fitBounds,
          onChanged: _reloadMarks,
          onGoTo: (mark) {
            // Narrow: back to the chart. Wide: the list stays.
            if (SidebarScope.maybeOf(page) == null) Navigator.of(page).pop();
            unawaited(_goTo(mark));
          },
        ),
      ).then((_) {
        // Marks may have been deleted there (the engine sends no event).
        if (mounted) _reloadMarks();
      }),
    );
  }

  /// Zoom the chart to the box of an import. The pages are closed first.
  /// A box over the date line is fitted around longitude 0 and moved
  /// back, so the way round stays the short one.
  void _showBounds(BoundsDto b) {
    Navigator.of(context).popUntil((r) => r.isFirst);
    _places?.popToMenu();
    _fitBounds(b);
  }

  /// Get charts: a tap on a pack's name moves the chart to it; the place
  /// stays open.
  void _fitPackArea(PackBoxDto b) => _fitBounds(
    BoundsDto(
      south: b.southDeg,
      west: b.westDeg,
      north: b.northDeg,
      east: b.eastDeg,
    ),
  );

  void _fitBounds(BoundsDto b, {EdgeInsets? padding}) {
    if (!_mapReady) return;
    if (b.south == b.north && b.west == b.east) {
      // A point: centre on it; zoom in to 12 if further out, never out.
      setState(() => _following = false);
      _map.move(LatLng(b.south, b.west), math.max(_map.camera.zoom, 12));
      return;
    }
    final span = b.west <= b.east ? b.east - b.west : b.east - b.west + 360;
    final centreLon = ((b.west + span / 2 + 180) % 360 + 360) % 360 - 180;
    final fit = CameraFit.bounds(
      bounds: LatLngBounds(
        LatLng(b.south, -span / 2),
        LatLng(b.north, span / 2),
      ),
      padding: padding ?? EdgeInsets.all(DhruvaSizes.of(context).tile),
      maxZoom: 16,
    ).fit(_map.camera);
    setState(() => _following = false);
    // Uneven padding puts the middle of the screen beside the box's middle.
    final lon = (centreLon + fit.center.longitude + 540) % 360 - 180;
    _map.move(LatLng(fit.center.latitude, lon), fit.zoom);
  }

  /// Opens Routes, at [openId] if given.
  void _openRoutes([String? openId]) {
    // This page's mark on the route it shows.
    final mark = Object();
    unawaited(
      openPlace<void>(
        context,
        (page) => RoutesScreen(
          files: _gpx,
          onShowBounds: _showBounds,
          api: widget.api,
          bearings: widget.bearingsListenable,
          activeId: _activeRoute?.id,
          initialOpenId: openId,
          onShow: (route) {
            // Only a page beside the chart sends null, maybe as it goes.
            if (route == null || SidebarScope.maybeOf(page) != null) {
              _showFromList(mark, route);
              return;
            }
            // Narrow: Show, back to the chart.
            Navigator.of(page).pop();
            _showWithBar(route);
          },
          onActivate: (route) {
            _setFollowed(route);
            _menuTick.value++;
            // Narrow: back to the chart. Wide: the list stays.
            if (SidebarScope.maybeOf(page) == null) Navigator.of(page).pop();
          },
          onEdit: (route) {
            Navigator.of(page).pop();
            _startEdit(route);
          },
          onNew: () {
            Navigator.of(page).pop();
            _startEdit();
          },
          onRouteDeleted: _routeDeleted,
          onRenamed: _routeRenamed,
          changes: _menuTick,
          readActiveId: () => _activeRoute?.id,
          // The page closes itself (or stays) as its own button decides.
          onStopFollowing: _stopFollowingAndSay,
          onSkip: (id, from) => unawaited(_skipTo(id, from, from + 1)),
        ),
      ),
    );
  }

  void _openTracks() {
    unawaited(
      openPlace<void>(
        context,
        (page) => TracksScreen(
          files: _gpx,
          onShowBounds: _showBounds,
          api: widget.api,
          shownId: _shownTrack?.id,
          onToggleTrack: _toggleRecording,
          noPosition: () => _noPosition,
          recordingState: _recordingState,
          changes: Listenable.merge([
            _menuTick,
            widget.gpsOff,
            widget.api.simulating,
          ]),
          onRecordingMaybeChanged: () => _menuTick.value++,
          onPreview: _fitBounds,
          onRenamed: (id, name) {
            final shown = _shownTrack;
            if (!mounted || shown == null || shown.id != id) return;
            setState(
              () => _shownTrack = TrackDto(
                id: id,
                name: name,
                points: shown.points,
              ),
            );
          },
          onShow: (track) {
            setState(() {
              _shownTrack = track;
              _shownUpTo = track.id == _liveTrack.recordingId
                  ? _liveTrack.points.lastOrNull
                  : null;
            });
            // Narrow: back to the chart. Wide: the list stays.
            if (SidebarScope.maybeOf(page) == null) Navigator.of(page).pop();
          },
          onHide: () {
            setState(() => _shownTrack = null);
            if (SidebarScope.maybeOf(page) == null) Navigator.of(page).pop();
          },
          onDeleted: (id) {
            if (_shownTrack?.id == id) setState(() => _shownTrack = null);
            // Deleting the recorded track stops it: the menu follows.
            _menuTick.value++;
          },
        ),
      ),
    );
  }

  /// The chart's top left corner: the recording's chip, the plugins' job
  /// chips, then the pointer readout. They keep to the left of the map
  /// buttons. The job chips are away while the chart's taps are for
  /// something else.
  Widget _topLeft(bool wide) => Positioned.fill(
    child: LayoutBuilder(
      builder: (context, page) => _topLeftIn(wide, page.maxWidth),
    ),
  );

  Widget _topLeftIn(bool wide, double pageWidth) => _clearOfPanel(
    (context, _) => SafeArea(
      child: LayoutBuilder(
        builder: (context, box) {
          final sizes = DhruvaSizes.of(context);
          final inset = MapButtons.inset(context);
          final buttons = wide
              ? 0.0
              : inset +
                    MapButtons.widthFor(
                      sizes,
                      box.maxHeight - inset,
                      box.maxWidth - inset,
                    );
          return Padding(
            padding: EdgeInsets.only(
              left: sizes.gap,
              top: sizes.gap,
              right: buttons + sizes.gap,
            ),
            child: Align(
              alignment: Alignment.topLeft,
              // The recording's chip has a row of its own, above the jobs'.
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  _noChartCard(box.maxHeight, pageWidth),
                  _recordingChip(box.maxHeight),
                  Flexible(
                    child: ListenableBuilder(
                      listenable: widget.mob,
                      builder: (context, _) => JobChips(
                        jobs:
                            _viewArea != null ||
                                _edit != null ||
                                _areaEdit != null ||
                                _placePick != null ||
                                widget.mob.placingId != null
                            ? const []
                            : _jobs,
                        names: _pluginNames,
                        openPanel: _jobPanelPlugin,
                        canOpen: (j) => _jobPanel(j) != null,
                        onOpen: _openJobPanel,
                        onCancel: (j) => _try(
                          () => widget.api.pluginCancelJob(j.plugin, j.job),
                        ),
                        onDismiss: (j) => _try(
                          () => widget.api.pluginDismissJob(j.plugin, j.job),
                        ),
                        // No range and bearing from where the boat was.
                        below: _fix == null || _old ? null : _readout(),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          );
        },
      ),
    ),
  );

  /// Away while a MOB point is placed, and on a chart too low for it.
  Widget _recordingChip(double height) => ListenableBuilder(
    listenable: Listenable.merge([_liveTrack, widget.mob, _recordingState]),
    builder: (context, _) {
      final sizes = DhruvaSizes.of(context);
      if (_liveTrack.recordingId == null ||
          widget.mob.placingId != null ||
          height < sizes.button + sizes.gap) {
        return const SizedBox.shrink();
      }
      return Padding(
        padding: EdgeInsets.only(bottom: sizes.gapSmall),
        child: RecordingChip(
          key: const Key('recordingChip'),
          state: _recordingState.value,
          maxHeight: height - sizes.gap,
          onTap: _openTracks,
        ),
      );
    },
  );

  Widget _readout() => IgnorePointer(
    child: ValueListenableBuilder<LatLng?>(
      valueListenable: _hover,
      builder: (context, at, _) => at == null
          ? const SizedBox.shrink()
          : _PointerReadout(
              api: widget.api,
              boat: _fix!.pos,
              at: LatLonDto(lat: at.latitude, lon: at.longitude),
              bearings: widget.bearingsListenable,
            ),
    ),
  );

  /// The height of the pick bar and of the figures' first row, both across
  /// the whole page, and what they depended on.
  (Object, double, double)? _pickBarWhole;

  /// The height of the figures' first row, as last laid out.
  double? _figuresFloor;
  double _pickBarHeight = 0;

  /// All that the pick bar's height across the whole page comes from, read
  /// from the chart page's own context: parts of the page see other insets.
  Object _pickBarKey(_PlacePick pick) => (
    MediaQuery.sizeOf(context),
    MediaQuery.textScalerOf(context),
    MediaQuery.paddingOf(context),
    DhruvaSizes.of(context),
    pick.label,
    _marksButton(pick) != null,
  );

  /// A place is being picked on a phone on its side, with the panel at the
  /// right of the window.
  ChartPanelSize? _pickBesidePanel(BuildContext context) {
    final size = _panelSize;
    return _placePick != null &&
            size != null &&
            _panel.isOpen &&
            size.side &&
            !isWide(context) &&
            MediaQuery.orientationOf(context) == Orientation.landscape
        ? size
        : null;
  }

  /// Whether the panel lies on the pick bar, so the bar keeps left of it.
  bool _pickBarCovered(BuildContext context) {
    final size = _pickBesidePanel(context);
    if (size == null ||
        MediaQuery.sizeOf(context).width - size.width - size.safe.right <
            DhruvaSizes.of(context).stripBesideMin) {
      return false;
    }
    // By the panel's height as chosen, not as drawn: the bar stays put under
    // a finger that drags the panel.
    if (_panel.height != PanelHeight.low) return true;
    // Can the low card stand over the bar, with the figures' first row
    // under it? Asked of nothing that the answer changes.
    final whole = _pickBarWhole;
    return whole != null &&
        whole.$1 == _pickBarKey(_placePick!) &&
        size.chrome + size.safe.top + whole.$2 + whole.$3 > size.page.height;
  }

  /// The height the page keeps over the figures during a pick on a phone on
  /// its side: the figures give way, and leave the bar and some chart to tap.
  double? _pickKeep(BuildContext context) {
    if (_placePick == null || !panelTakesSide(context)) return null;
    final least =
        DhruvaSizes.of(context).chartLeastHeight +
        _pickBarHeight +
        _timeBarPlace;
    final size = _pickBesidePanel(context);
    if (size == null || _pickBarCovered(context)) return least;
    // A low card stands on the bar, never over it.
    return math.max(
      least,
      size.chrome + size.safe.top + _pickBarHeight + _timeBarPlace,
    );
  }

  /// The pick bar under a phone's chart. On its side it keeps to what is
  /// left of the panel wherever the panel would lie on it.
  Widget _phonePickBar(_PlacePick pick, double page) => ListenableBuilder(
    listenable: _panelBars,
    builder: (context, _) {
      final covered = _pickBarCovered(context);
      final key = _pickBarKey(pick);
      final size = _panelSize;
      return MeasureProbe(
        // A new one for each place, so its height is told again.
        key: ValueKey((key, covered)),
        measure: (box) => box.size.height,
        onMeasured: (h) {
          if (!mounted) return;
          final whole = covered
              ? _pickBarWhole
              : (
                  key,
                  h,
                  _figuresFloor ?? DhruvaSizes.of(context).instrumentFloor,
                );
          if (h == _pickBarHeight && whole == _pickBarWhole) return;
          setState(() {
            _pickBarHeight = h;
            _pickBarWhole = whole;
          });
        },
        child: Padding(
          padding: EdgeInsets.only(
            right: covered ? size!.width + size.safe.right : 0,
          ),
          // Never more than the page has: past that it scrolls.
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxHeight: math.max(0, page - _timeBarPlace),
            ),
            child: SingleChildScrollView(
              child: MediaQuery.removePadding(
                context: context,
                removeRight: covered,
                child: PlacePickBar(
                  label: pick.label,
                  onMarks: _marksButton(pick),
                  onCancel: () => _finishPlace(null),
                ),
              ),
            ),
          ),
        ),
      );
    },
  );

  /// The plugin panel beside the chart, if one is open.
  Widget? _pluginSidePanel(double pageWidth) {
    final side = _pluginSide;
    // No room (strips came up beside the chart): the chart wins, and the
    // panel waits until there is.
    final shown = side != null && _panelHasRoom(pageWidth);
    if (shown != _sideShown.value) {
      // This runs while the page is laid out: told after the frame.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        setState(() => _sideShown.value = shown);
        if (shown) _readJobs();
      });
    }
    if (!shown) return null;
    PluginPanelInfoDto? info;
    for (final p in _pluginPanels) {
      if (p.plugin == side.plugin && p.panel == side.panel) info = p;
    }
    // The list of marks takes its place, and it keeps what it holds.
    final pick = _placePick;
    final list =
        pick != null &&
            pick.plugin == side.plugin &&
            pick.panel == side.panel &&
            pick.list?.entry == null
        ? pick.list
        : null;
    final panel = _withBearings(
      (mode) => ValueListenableBuilder<TidePrefs>(
        valueListenable: _tidePrefs,
        builder: (context, prefs, _) => PluginSidePanel(
          key: ValueKey(side),
          availableWidth: pageWidth,
          api: widget.api,
          plugin: side.plugin,
          pluginName: _pluginNames[side.plugin] ?? side.plugin,
          icon: _pluginIcons[side.plugin],
          panel: side.panel,
          title: info?.title,
          bearings: mode,
          pickPlace: (node) => _pickPlace(side.plugin, side.panel, node),
          picking: _pickingIn(side.plugin, side.panel),
          back: _panelBack,
          pickArea: _pickArea,
          live: _live,
          onActed: () => _pressed(side.plugin),
          viewArea:
              _viewArea?.plugin == side.plugin && _viewArea?.panel == side.panel
              ? _viewArea?.controller
              : null,
          units: PanelUnits.fromPrefs(prefs),
          onClose: _closeSide,
        ),
      ),
    );
    return Stack(
      fit: StackFit.passthrough,
      children: [
        Visibility(
          visible: list == null,
          maintainState: true,
          maintainAnimation: true,
          maintainSize: true,
          child: panel,
        ),
        if (list != null)
          Positioned.fill(
            child: MarkPickSide(
              title: pick!.listTitle,
              onBack: _closeMarkList,
              onClose: _closeSide,
              child: _markList(pick, list.boat),
            ),
          ),
      ],
    );
  }

  /// The Close of the panel beside the chart.
  void _closeSide() {
    final side = _pluginSide;
    if (side == null) return;
    _personClosed(side.plugin);
    if (_viewArea != null) return _closeViewArea();
    _finishPlace(null, reopen: false);
    setState(() => _pluginSide = null);
  }

  /// The safety strips, in their order (the SIMULATOR banner goes above
  /// them). The app shows the same ones above a full page (#124).
  List<Widget> _safetyStrips() => [
    if (widget.watch.soundMayBeOn) SoundMayBeOnStrip(watch: widget.watch),
    if (widget.watch.soundPlayerWarning case final why?)
      SoundPlayerStrip(text: why),
    // A quiet GPS gives no reason: say when the last position came.
    if (widget.gpsOff?.value case final why?)
      GpsOffBanner(
        why: why,
        onPressed: defaultTargetPlatform == TargetPlatform.linux
            ? _setUpGps
            : _turnOnGps,
        onNotNow: _gpsAsks ? _answerGps : null,
      )
    else if (_lastAtShown)
      GpsOffBanner.lastAt(formatFixTime(_fix!.timeMs))
    // On a route or a MOB with no position at all.
    else if (_missingShown)
      const GpsOffBanner.missing()
    // Only before there ever was a position: never instead of the above.
    else if (_first.looking)
      const LookingForGpsStrip(),
    if (widget.watch.restoreError != null)
      RestoreErrorBanner(watch: widget.watch, onOpen: _openAnchor),
    if (_s52RestoreError != null)
      S52RestoreStrip(
        safetyM: _s52SafetyM,
        onOpen: () => unawaited(_openChartLook()),
      ),
    if (widget.watch.monitorLost) const MonitorLostStrip(),
    if (widget.watch.armed)
      AnchorStrip(watch: widget.watch, onTap: _openAnchor),
    // Last: under every safety strip, which keep priority. In the side
    // column it is reached by scrolling.
    if (_dataStoreError case final err?)
      DataStoreStrip(
        error: err,
        onStartNew: _startNewDataFile,
        dialogContext: () => context,
      ),
  ];

  /// All the strips of the chart page under the SIMULATOR banner.
  List<Widget> _pageStrips() => [
    ..._safetyStrips(),
    // Plugins, after everything above: they never push a safety strip or
    // the SIMULATOR banner away.
    if (_drafts.isNotEmpty)
      DraftsStrip(
        draft: _drafts.first,
        more: _drafts.length - 1,
        onShow: () => _showDraft(_drafts.first),
      ),
    if (_filePicks.pending.isNotEmpty && !_alarmSounding())
      FilePickStrip(
        request: _filePicks.pending.first,
        more: _filePicks.pending.length - 1,
        busy: _filePicks.picking,
        onChoose: () => unawaited(_filePicks.choose(_filePicks.pending.first)),
        onDismiss: () => _filePicks.dismiss(_filePicks.pending.first),
      ),
    if (_notices.current case final n?)
      NoticeBanner(notice: n, onClose: _notices.dismiss),
  ];

  /// The chart-only strips' state the app was last told of.
  (String?, double?, DataStoreErrorDto?, int?, bool, bool, bool, bool)?
  _toldStrips;

  /// Tells the app when a strip only the chart knows of came or went, so
  /// the copy above a page follows.
  void _tellStrips() {
    final now = (
      _s52RestoreError,
      _s52SafetyM,
      _dataStoreError,
      _lastAtShown ? _fix!.timeMs : null,
      // What else [_figuresAtSide] reads, the app hears of by itself.
      _activeRoute != null &&
          _edit == null &&
          _areaEdit == null &&
          _placePick == null &&
          _viewArea == null,
      _gpsAsks,
      _first.looking,
      _missingShown,
    );
    if (_toldStrips == now) return;
    _toldStrips = now;
    widget.strips?.changed();
  }

  /// [build] with the Bearings choice; True when the app gives none.
  Widget _withBearings(Widget Function(BearingMode) build) {
    final l = widget.bearingsListenable;
    if (l == null) return build(BearingMode.trueOnly);
    return ValueListenableBuilder<BearingMode>(
      valueListenable: l,
      builder: (context, mode, _) => build(mode),
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final wide = isWide(context);
    final initial = _startCentre;
    // Each route followed starts with the time bar folded.
    if (_activeRoute?.id != _timeBarRoute) {
      _timeBarRoute = _activeRoute?.id;
      _timeBarOpen = false;
    }
    _tellStrips();
    _checkOpenPluginSoon();
    _readSpanSoon();
    _tellBarSoon();
    // Drawing a route or an area, or placing a mark, takes the panel away.
    final mode =
        _edit != null || _areaEdit != null || widget.mob.placingId != null;
    if (mode && !_panelModeSeen) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _closePanel();
      });
    }
    _panelModeSeen = mode;
    // A mode took the chart: the menu of a place goes.
    if (_placeMenu != null && _modeHasChart) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _modeHasChart) _closePlaceMenu();
      });
    }
    return PopScope(
      // Back is decided in _onBack, never by a canPop that could be stale.
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _onBack();
      },
      child: AnnotatedRegion<SystemUiOverlayStyle>(
        value: DhruvaTheme.overlay(widget.mode),
        child: ListenableBuilder(
          listenable: Listenable.merge([
            widget.watch,
            widget.mob,
            widget.gpsOff,
            widget.api.simulating,
            _notices,
            _filePicks,
            ?widget.strips,
          ]),
          builder: (context, page) {
            final children = _pageStrips();
            final simulating = widget.api.simulating.value;
            final atSide = _figuresAtSide(context);
            _atSide = atSide;
            final beside =
                widget.strips?.overChart?.call(context) ??
                (atSide || (_panel.isOpen && panelTakesSide(context)));
            final mob = beside
                ? widget.strips?.mobStrips?.call(context) ?? const <Widget>[]
                : const <Widget>[];
            final over =
                beside && (simulating || mob.isNotEmpty || children.isNotEmpty);
            if (over != _overChart) {
              _overChart = over;
              // Not known until it is laid out: no time bar until then.
              if (over) _pageHeight = null;
              // The time bar in the page asks for it too.
              WidgetsBinding.instance.addPostFrameCallback((_) {
                if (!mounted) return;
                setState(() => _pageHeight ??= _pageSeen);
              });
            }
            return _SafetyStrips(
              simulating: simulating,
              first: mob,
              besidePanel: _overChart && !atSide ? _panel.sideWidth : null,
              column: atSide
                  ? DhruvaSizes.of(context).followColumnWidth +
                        MediaQuery.paddingOf(context).right
                  : null,
              covered: widget.strips?.top != null,
              keep: _followKeep(context),
              page: page!,
              panel: _panelLayer(),
              placing: _placing,
              figures: _figuresShown,
              figuresGiveWay: _pickKeep(context) != null,
              onFiguresFloor: (floor) {
                if (_figuresFloor == floor) return;
                _figuresFloor = floor;
                if (_placePick != null) setState(() {});
              },
              onBottomHeight: (height) {
                if (_placing) {
                  _panelHeight = height;
                } else {
                  // The column is beside the page, not under it.
                  _instrumentsHeight = atSide ? 0 : height;
                }
                _noteHeights();
                _noteBars();
              },
              bottom: _placing
                  ? PlaceMarkPanel(
                      onPlace: _placePicked,
                      onCancel: widget.mob.cancelPlacing,
                    )
                  // Only the room the phone's own bar takes.
                  : !_figuresShown
                  ? ColoredBox(
                      color: theme.scaffoldBackgroundColor,
                      child: SizedBox(
                        width: double.infinity,
                        height: MediaQuery.paddingOf(context).bottom,
                      ),
                    )
                  : atSide
                  ? _followColumn()
                  : _besidePanel(
                      Material(
                        color: theme.scaffoldBackgroundColor,
                        child: _instruments(),
                      ),
                    ),
              children: children,
            );
          },
          child: _withSidebar(
            wide,
            Scaffold(
              key: _scaffoldKey,
              backgroundColor: theme.scaffoldBackgroundColor,
              body: MeasureProbe(
                measure: (box) => box.size.height,
                onMeasured: (h) {
                  _pageSeen = h;
                  if (!mounted || _pageHeight == h) return;
                  final noRoom = _timeBarNoRoom;
                  final fits = _sliderFits;
                  _pageHeight = h;
                  if (noRoom != _timeBarNoRoom ||
                      (_atSide && fits != _sliderFits)) {
                    setState(() {});
                  }
                },
                // The pick bar is held to the page's height.
                child: LayoutBuilder(
                  builder: (_, body) => Column(
                    key: _bodyKey,
                    children: [
                      TideBeside(
                        api: widget.api,
                        prefs: _tidePrefs,
                        stationId: _tidePanelId,
                        onClose: () => setState(() => _tidePanelId = null),
                        at: _chartTime.chosen,
                        sidePanel: _pluginSidePanel,
                        child: Stack(
                          children: [
                            MouseRegion(
                              onHover: (e) {
                                if (_mapReady) {
                                  _hover.value = _map.camera
                                      .screenOffsetToLatLng(e.localPosition);
                                }
                              },
                              onExit: (_) => _hover.value = null,
                              child: Listener(
                                key: _bodyMapKey,
                                onPointerDown: _onChartDown,
                                // The wheel moves the chart.
                                onPointerSignal: (_) => _closePopupMenu(),
                                child: TrackpadZoom(
                                  map: _map,
                                  minZoom: ChartView.minZoom,
                                  maxZoom: ChartView.maxZoom,
                                  onZoom: _trackpadZoom,
                                  child: FlutterMap(
                                    mapController: _map,
                                    options: MapOptions(
                                      initialCenter: initial,
                                      initialZoom: _startZoom,
                                      minZoom: ChartView.minZoom,
                                      maxZoom: ChartView.maxZoom,
                                      backgroundColor:
                                          theme.scaffoldBackgroundColor,
                                      interactionOptions:
                                          const InteractionOptions(
                                            flags:
                                                InteractiveFlag.all &
                                                ~InteractiveFlag.rotate,
                                          ),
                                      onMapReady: () {
                                        _mapReady = true;
                                        _cameraNote.value = _map.camera;
                                        _updateCredit();
                                        _tides.viewChanged(
                                          TideView.fromCamera(_map.camera),
                                        );
                                        _chartTime.readGaps();
                                      },
                                      onPositionChanged: (camera, byHand) {
                                        _onMapMoved(
                                          camera,
                                          byHand || _trackpadMove,
                                        );
                                        _gapsSettle?.cancel();
                                        _gapsSettle = Timer(
                                          const Duration(milliseconds: 300),
                                          _chartTime.readGaps,
                                        );
                                      },
                                      onTap: (_, at) => _onMapTap(at),
                                      onLongPress: (_, at) => _onMapHold(at),
                                      onSecondaryTap: (_, at) => unawaited(
                                        _placeMenuAt(at, touch: false),
                                      ),
                                    ),
                                    children: [
                                      ..._bandLayers(),
                                      // Field layers, drawn for the chart time:
                                      // above the charts, under the plugin layers.
                                      // Neither is drawn while an area is chosen
                                      // (the time bar steps aside with them).
                                      if (_viewArea == null)
                                        FieldLayers(
                                          api: widget.api,
                                          mode: widget.mode,
                                          controller: _chartTime,
                                          dangerMarks: _dangerMarks,
                                        )
                                      else
                                        const SizedBox.shrink(),
                                      // Where each plugin's fields end.
                                      if (_viewArea == null)
                                        FieldEdge(
                                          api: widget.api,
                                          controller: _chartTime,
                                        )
                                      else
                                        const SizedBox.shrink(),
                                      // Plugin layers: above the charts, packs and
                                      // fields, below the track, tides, marks,
                                      // anchor ring and boat.
                                      PluginLayers(
                                        api: widget.api,
                                        mode: widget.mode,
                                        chartTime: _chartTime,
                                        dangerMarks: _dangerMarks,
                                      ),
                                      ValueListenableBuilder<List<LatLng>?>(
                                        valueListenable: _cm93Outline,
                                        builder: (context, pts, _) =>
                                            pts == null
                                            ? const SizedBox.shrink()
                                            : PolylineLayer(
                                                polylines: [
                                                  Polyline(
                                                    points: _closed(pts),
                                                    strokeWidth: DhruvaSizes.of(
                                                      context,
                                                    ).outlineWidth,
                                                    color: Theme.of(context)
                                                        .colorScheme
                                                        .primary,
                                                  ),
                                                ],
                                              ),
                                      ),
                                      ValueListenableBuilder<LatLngBounds?>(
                                        valueListenable: _folderOutline,
                                        builder: (context, b, _) => b == null
                                            ? const SizedBox.shrink()
                                            : PolylineLayer(
                                                key: const Key('folderOutline'),
                                                polylines: [
                                                  Polyline(
                                                    points: [
                                                      b.northWest,
                                                      b.northEast,
                                                      b.southEast,
                                                      b.southWest,
                                                      b.northWest,
                                                    ],
                                                    strokeWidth: DhruvaSizes.of(
                                                      context,
                                                    ).outlineWidth,
                                                    color: Theme.of(context)
                                                        .colorScheme
                                                        .primary,
                                                    pattern:
                                                        StrokePattern.dashed(
                                                          segments: [
                                                            DhruvaSizes.of(
                                                                  context,
                                                                ).outlineWidth *
                                                                4,
                                                            DhruvaSizes.of(
                                                                  context,
                                                                ).outlineWidth *
                                                                3,
                                                          ],
                                                        ),
                                                  ),
                                                ],
                                              ),
                                      ),
                                      if (_shownTrack != null)
                                        TrackLayer(track: _shownTrack!),
                                      LiveTrackLayer(
                                        live: _liveTrack,
                                        from:
                                            _shownTrack?.id ==
                                                _liveTrack.recordingId
                                            ? _shownUpTo
                                            : null,
                                      ),
                                      // While a place is picked, a tap on a station
                                      // or a mark is a pick, not a way to open it.
                                      // Tide markers show the chart time: with an
                                      // area chosen, they go too where the bar
                                      // steps aside from a time that is not now.
                                      if (_viewArea == null)
                                        IgnorePointer(
                                          ignoring:
                                              _placing || _placePick != null,
                                          child: TideStationsLayer(
                                            controller: _tides,
                                            onTap: _openStation,
                                          ),
                                        )
                                      else
                                        ListenableBuilder(
                                          listenable: _chartTime,
                                          builder: (context, _) =>
                                              _timeBarAside &&
                                                  !_chartTime.time.isNow
                                              ? const SizedBox.shrink()
                                              : IgnorePointer(
                                                  child: TideStationsLayer(
                                                    controller: _tides,
                                                    onTap: _openStation,
                                                  ),
                                                ),
                                        ),
                                      IgnorePointer(
                                        ignoring:
                                            _placing ||
                                            _placePick != null ||
                                            _viewArea != null,
                                        child: MarksLayer(
                                          hideMobNames: _placing,
                                          api: widget.api,
                                          version: _marksVersion,
                                          onTap: _openMark,
                                          onError: _marksFailed,
                                        ),
                                      ),
                                      // A route looked at, under the followed one,
                                      // which is never drawn twice.
                                      if (_shownRoute case final route?
                                          when route.id != _activeRoute?.id &&
                                              _edit == null)
                                        ShownRouteLayer(route: route),
                                      // The followed route is above the marks and their
                                      // clusters: a badge never covers a route point.
                                      if (_activeRoute != null)
                                        ActiveRouteLayer(
                                          route: _activeRoute!,
                                          nextIndex: _follow?.nextIndex,
                                        ),
                                      ValueListenableBuilder<DraftDto?>(
                                        valueListenable: _draftOnChart,
                                        builder: (context, d, _) => d == null
                                            ? const SizedBox.shrink()
                                            : DraftChartLayer(draft: d),
                                      ),
                                      IgnorePointer(
                                        ignoring: _placing,
                                        child: MobLayer(
                                          mob: widget.mob,
                                          boat: _fix?.pos,
                                          onTapMark: _openMobMark,
                                        ),
                                      ),
                                      // Redrawn by the watch: with no GPS there
                                      // is no fix to redraw it (#312).
                                      ListenableBuilder(
                                        listenable: widget.watch,
                                        builder: (context, _) {
                                          final cfg = widget.watch.config;
                                          if (cfg == null) {
                                            return const SizedBox.shrink();
                                          }
                                          return Stack(
                                            fit: StackFit.expand,
                                            children: anchorLayers(
                                              context,
                                              cfg,
                                              alarm: widget.watch.state.isAlarm,
                                            ),
                                          );
                                        },
                                      ),
                                      ValueListenableBuilder<double?>(
                                        valueListenable: _anchorPreview,
                                        builder: (context, radius, _) {
                                          final fix = _fix;
                                          if (radius == null || fix == null) {
                                            return const SizedBox.shrink();
                                          }
                                          return anchorPreviewLayer(
                                            context,
                                            toLatLng(fix.pos),
                                            radius,
                                          );
                                        },
                                      ),
                                      ValueListenableBuilder<List<PackOutline>>(
                                        valueListenable: _packOutlines,
                                        builder: (context, outlines, _) =>
                                            packOutlinesLayer(
                                              context,
                                              outlines,
                                            ),
                                      ),
                                      if (_edit != null)
                                        ListenableBuilder(
                                          listenable: _edit!,
                                          builder: (context, _) =>
                                              RouteEditLayer(edit: _edit!),
                                        ),
                                      if (_areaEdit != null)
                                        AreaEditLayer(edit: _areaEdit!),
                                      // Under the boat. Always here: it ends a
                                      // drag itself when something takes over.
                                      ListenableBuilder(
                                        listenable: Listenable.merge([
                                          widget.watch,
                                          widget.mob,
                                        ]),
                                        builder: (context, _) => PlaceDragLayer(
                                          api: widget.api,
                                          mode: widget.mode,
                                          places: _pluginPlaces,
                                          blocked: () =>
                                              _viewArea != null ||
                                              _viewAreaBlocked,
                                          onMove: _movePlace,
                                        ),
                                      ),
                                      BoatLayer(
                                        fix: _fix,
                                        cogDeg: _boatCogDeg,
                                        old: _old,
                                      ),
                                      if (_tapped
                                              .where((s) => s.ringed)
                                              .lastOrNull
                                          case final spot?)
                                        MarkerLayer(
                                          markers: [
                                            Marker(
                                              point: spot.at,
                                              width: TapMarker.sizeOf(
                                                DhruvaSizes.of(context),
                                              ),
                                              height: TapMarker.sizeOf(
                                                DhruvaSizes.of(context),
                                              ),
                                              child: TapMarker(
                                                key: const Key('tapMarker'),
                                                api: widget.api,
                                                mode: widget.mode,
                                              ),
                                            ),
                                          ],
                                        ),
                                    ],
                                  ),
                                ),
                              ),
                            ),
                            // Bottom left: the plugins' buttons and the
                            // credit. Licences (CC BY-SA,
                            // ODbL) need it seen: it ends short of the map
                            // buttons' real width, every column included. On
                            // wide it sits in the sidebar, and over the chart
                            // only while the sidebar is folded.
                            ValueListenableBuilder<bool>(
                              valueListenable:
                                  widget.sidebarFoldedListenable ??
                                  _ownSidebarFolded,
                              builder: (context, folded, _) {
                                final credit =
                                    !wide ||
                                    (_menuFolded(folded) && _edit == null) ||
                                    _sidebarTooNarrow;
                                return Positioned.fill(
                                  child: _clearOfPanel((context, box) {
                                    // The map buttons' box: the chart less
                                    // their inset and the safe area (as laid
                                    // out below). None on wide.
                                    final sizes = DhruvaSizes.of(context);
                                    final inset = MapButtons.inset(context);
                                    final pad = MediaQuery.paddingOf(context);
                                    final buttons = wide
                                        ? 0.0
                                        : _edit != null || _placing
                                        ? sizes.mobButton
                                        : MapButtons.widthFor(
                                            sizes,
                                            box.maxHeight -
                                                inset -
                                                pad.vertical,
                                            box.maxWidth -
                                                inset -
                                                pad.horizontal,
                                          );
                                    return Padding(
                                      padding: EdgeInsets.only(
                                        left: sizes.gapSmall,
                                        bottom: sizes.gapSmall,
                                        right: wide
                                            ? sizes.gapSmall
                                            : inset +
                                                  pad.right +
                                                  buttons +
                                                  sizes.gapSmall,
                                      ),
                                      child: SafeArea(
                                        top: false,
                                        right: false,
                                        child: Align(
                                          alignment: Alignment.bottomLeft,
                                          child: MeasureProbe(
                                            measure: (box) => box.size.height,
                                            onMeasured: (h) {
                                              if (mounted) {
                                                _bottomLeftHeight.value = h;
                                              }
                                            },
                                            child: _chartControls(
                                              box.maxWidth -
                                                  sizes.gapSmall -
                                                  (wide
                                                      ? sizes.gapSmall
                                                      : inset +
                                                            pad.right +
                                                            buttons +
                                                            sizes.gapSmall),
                                              box.maxHeight,
                                              credit: credit,
                                            ),
                                          ),
                                        ),
                                      ),
                                    );
                                  }, onChart: (size) => _chartSize = size),
                                );
                              },
                            ),
                            _topLeft(wide),
                            // On a wide window MOB, Centre and the menu are in the
                            // sidebar.
                            if (_viewArea case final open?) ...[
                              // Beside the chart the area is all of it.
                              ViewAreaFrame(frame: open.frame),
                              if (open.over) _viewAreaSizer(open),
                            ],
                            // Under MOB and its buttons, never over them.
                            if (_placeMenu case final menu? when !menu.sheet)
                              _placePopup(menu),
                            // A sheet over the chart carries MOB itself.
                            if (wide || (_viewArea?.over ?? false))
                              const SizedBox.shrink()
                            else if (_edit == null)
                              Positioned.fill(
                                key: const ValueKey('mapButtons'),
                                child: _clearOfPanel(
                                  (context, box) => Padding(
                                    // Full width, so the buttons know how much
                                    // room there is (see [MapButtons]); they
                                    // sit at the right edge, in a bounded
                                    // height, so they wrap into another column
                                    // on a short screen instead of going off it.
                                    padding: EdgeInsets.only(
                                      right: MapButtons.inset(context),
                                      bottom: MapButtons.inset(context),
                                    ),
                                    child: SafeArea(
                                      child: ValueListenableBuilder<double>(
                                        valueListenable: _lift,
                                        builder: (context, lift, _) =>
                                            MapButtons(
                                              placing: _placing,
                                              lift: lift,
                                              // The panel's header has it.
                                              showMob: !_panel.isOpen,
                                              following: _following,
                                              old: _old,
                                              noFix: _fix == null,
                                              onGroup: _openCharts,
                                              onMenu: _openMenu,
                                              onCentre: _onCentrePressed,
                                              onMob: widget.mob.press,
                                            ),
                                      ),
                                    ),
                                  ),
                                ),
                              )
                            else
                              // Route editing has no map buttons, but MOB stays, in
                              // a place of its own.
                              ValueListenableBuilder<double>(
                                key: const ValueKey('mobEdit'),
                                valueListenable: _lift,
                                builder: (context, lift, child) => Positioned(
                                  right: MapButtons.inset(context),
                                  // While placing the edit bar is away: MOB
                                  // stays where it was, never under the panel.
                                  bottom:
                                      MapButtons.inset(context) +
                                      math.max(0, -lift),
                                  child: child!,
                                ),
                                child: SafeArea(
                                  // Over it a sheet, page, dialog or menu brings
                                  // another MOB; this keeps its place, unseen.
                                  child: MobPlace(
                                    child: Visibility(
                                      visible:
                                          !_panel.isOpen &&
                                          ModalRoute.of(context)?.isCurrent !=
                                              false,
                                      maintainSize: true,
                                      maintainAnimation: true,
                                      maintainState: true,
                                      child: MobButton(
                                        onPressed: widget.mob.press,
                                      ),
                                    ),
                                  ),
                                ),
                              ),
                            if (_placing) const _PickCross(),
                            // Wide: over the chart's lower edge, so the chart
                            // neither moves nor changes size.
                            if (_placePick case final pick? when wide)
                              Positioned(
                                left: 0,
                                right: 0,
                                bottom: 0,
                                child: PlacePickBar(
                                  label: pick.label,
                                  click: true,
                                  onMarks: _marksButton(pick),
                                  onCancel: () => _finishPlace(null),
                                ),
                              ),
                          ],
                        ),
                      ),
                      // The time bar: under the chart, above the instrument strip
                      // (which is outside this column), so it covers no strip.
                      // See [_timeBarShown].
                      MeasureProbe(
                        measure: (box) => box.size.height,
                        onMeasured: (h) {
                          final changed = h != _timeBarHeight;
                          _timeBarHeight = h;
                          if (!_timeBarOpen && !_timeBarRides && !_atSide) {
                            _timeBarLine = h;
                          }
                          // The figures make room for it.
                          if (changed &&
                              mounted &&
                              _followKeep(context) != null) {
                            setState(() {});
                          }
                          // Beside the column it is the slider alone.
                          if (!_timeBarRides && !_atSide) _timeBarSlot = h;
                          _noteBars();
                        },
                        child: ListenableBuilder(
                          listenable: Listenable.merge([
                            _tidePrefs,
                            _chartTime,
                          ]),
                          builder: (context, _) => _timeBarRides
                              ? SizedBox(height: _timeBarPlace)
                              : (_atSide
                                        ? _sliderFits
                                              ? _timeBar(
                                                  key: _timeBarKey,
                                                  part: TimeBarPart.slider,
                                                )
                                              : null
                                        : _timeBar(key: _timeBarKey)) ??
                                    const SizedBox.shrink(),
                        ),
                      ),
                      // The panel for placing takes the chart: these wait.
                      MeasureProbe(
                        measure: (box) => box.size.height,
                        onMeasured: (h) {
                          if (!_placing) _barsHeight = h;
                          _noteBars();
                        },
                        child: _placing
                            ? const SizedBox.shrink()
                            : Column(
                                mainAxisSize: MainAxisSize.min,
                                crossAxisAlignment: CrossAxisAlignment.stretch,
                                children: [
                                  if (_areaEdit != null)
                                    AreaEditBar(
                                      edit: _areaEdit!,
                                      onDone: () => _finishArea(save: true),
                                      onCancel: () => _finishArea(save: false),
                                    ),
                                  if (_placePick case final pick? when !wide)
                                    _phonePickBar(pick, body.maxHeight),
                                  // The shown route's name, Close and Follow.
                                  if (_shownBarUp) _shownRouteBar(_shownRoute!),
                                  // On a wide window the bar is in the sidebar
                                  // instead, on a phone on its side down the left.
                                  if (_edit != null &&
                                      !_editAtSide &&
                                      !(wide && !_sidebarTooNarrow))
                                    _editBar(sidebar: false),
                                ],
                              ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// The sidebar has no room beside the chart, so a route is edited under it.
  bool _sidebarTooNarrow = false;

  // Whether the time bar and the boat's figures are on the page: the one
  // place for each.

  /// Not while a route is drawn (the edit bar says a time that is not now),
  /// nor while an area is chosen (see [_timeBarAside]).
  bool get _timeBarShown =>
      _edit == null && !(_viewArea != null && _timeBarAside) && !_timeBarNoRoom;

  /// Not while a route is drawn on a phone, unless a route is followed or a
  /// MOB is active: those numbers are steered by.
  bool get _figuresShown =>
      _edit == null ||
      isWide(context) ||
      widget.mob.active ||
      _activeRoute != null ||
      _follow != null;

  /// The route edit bar goes down the left of a phone on its side. Not in a
  /// MOB: with the bar and the figures under the chart, the panel for
  /// placing a mark fits in their room, and the MOB button keeps its place.
  bool get _editAtSide =>
      _edit != null && !widget.mob.active && isOnItsSide(context);

  /// The route edit bar: under the chart, or (wide) in the sidebar.
  Widget _editBar({required bool sidebar, bool atSide = false}) =>
      _withBearings(
        (mode) => ListenableBuilder(
          listenable: Listenable.merge([_tidePrefs, _chartTime]),
          builder: (context, _) => RouteEditBar(
            edit: _edit!,
            api: widget.api,
            bearings: mode,
            inSidebar: sidebar,
            atSide: atSide,
            chartTime: _chartTime.time.isNow
                ? null
                : chartTimeText(
                    _chartTime.time,
                    PanelUnits.fromPrefs(_tidePrefs.value),
                  ),
            gaps: [
              for (final g in _chartTime.gaps)
                (
                  g.plugin,
                  fieldGapText(g, PanelUnits.fromPrefs(_tidePrefs.value)),
                ),
            ],
            onDone: _finishEdit,
            onCancel: _cancelEdit,
          ),
        ),
      );

  /// On a wide window the chart and the sidebar side by side. The sidebar
  /// folds by itself when the chart would be left under
  /// [DhruvaSizes.sideChartFloor] (the strips' column is already out of this
  /// width); that fold is not saved. Narrow: the chart alone, as ever.
  Widget _withSidebar(bool wide, Widget chart) {
    if (!wide) {
      _sidebarOpen = false;
      // The column is outside the page, so its sheets and messages never
      // cover it. (The page keeps its state: see [_scaffoldKey].)
      final atSide = _editAtSide;
      return Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (atSide) _editBar(sidebar: false, atSide: true),
          Expanded(
            child: Builder(
              builder: (context) => MediaQuery.removePadding(
                context: context,
                removeLeft: atSide,
                child: chart,
              ),
            ),
          ),
        ],
      );
    }
    final sizes = DhruvaSizes.of(context);
    final foldedListenable =
        widget.sidebarFoldedListenable ?? _ownSidebarFolded;
    return LayoutBuilder(
      builder: (context, box) {
        final tooNarrow =
            box.maxWidth - sizes.sidebarWidth < sizes.sideChartFloor;
        if (tooNarrow != _sidebarTooNarrow) {
          // The edit bar moves between the sidebar and the chart's foot.
          WidgetsBinding.instance.addPostFrameCallback((_) {
            if (mounted) setState(() => _sidebarTooNarrow = tooNarrow);
          });
        }
        final editing = _edit != null && !tooNarrow;
        final places = _places;
        if (places != null) {
          places.editing = editing;
          places.tooNarrow = tooNarrow;
          places.foldedNow = () => _menuFolded(foldedListenable.value);
          places.unfold = () => _foldMenu(false);
        }
        _sidebarOpen =
            editing || !(_menuFolded(foldedListenable.value) || tooNarrow);
        return Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(child: chart),
            ListenableBuilder(
              listenable: Listenable.merge([foldedListenable, _credit]),
              builder: (context, _) => Sidebar(
                onMob: widget.mob.press,
                onCentre: _onCentrePressed,
                following: _following,
                escapeTaken: (e) => identical(e, _escapeUsed),
                old: _old,
                noFix: _fix == null,
                menu: _menu(choose: (then) => then(), showCharts: true),
                // Editing a route shows the sidebar, folded or not (that is
                // not saved).
                folded:
                    (_menuFolded(foldedListenable.value) && !editing) ||
                    tooNarrow,
                editing: editing ? _editBar(sidebar: true) : null,
                onFolded: _foldMenu,
                credit: switch (_credit.value) {
                  final text? => '$text · $notForNavigation',
                  null => null,
                },
              ),
            ),
          ],
        );
      },
    );
  }
}

/// The least share of the window's height the chart keeps while a route is
/// followed on an upright phone; the figures scroll past that.
const _followChartShare = 0.5;

/// The SIMULATOR banner and the safety strips, with the chart page.
/// Across the top of the page, clear of the status bar; on a short, wide
/// screen (see [stripsBeside]) in a column at its left instead, so they do
/// not eat the chart's height. The column widens until the strips fit the
/// height, keeping [DhruvaSizes.sideChartFloor] for the chart.
/// The strips sit outside the page's [Scaffold], so its sheets and
/// messages never cover them; modal sheets leave the column clear too (see
/// [SideStripsInset]). Nothing at all when there are none, so the chart
/// then reaches the top.
class _SafetyStrips extends StatefulWidget {
  const _SafetyStrips({
    required this.simulating,
    required this.children,
    this.first = const [],
    this.besidePanel,
    this.column,
    this.covered = false,
    this.keep,
    required this.page,
    required this.panel,
    required this.bottom,
    required this.placing,
    required this.figures,
    required this.onBottomHeight,
    required this.onFiguresFloor,
    this.figuresGiveWay = false,
  });

  /// A pick needs the room: the figures may scroll past their first row,
  /// down to the theme's least.
  final bool figuresGiveWay;

  /// Told the height of the figures' first row when it is measured.
  final ValueChanged<double> onFiguresFloor;

  final bool simulating;
  final List<Widget> children;

  /// Over the SIMULATOR banner: the MOB strip, when the chart page has it.
  final List<Widget> first;

  /// Not null: a panel is open at the right of the window, at least this
  /// wide. The strips are then across what it leaves, over the chart, and the
  /// panel is as high as the window.
  final double? besidePanel;

  /// Not null: [bottom] is a column of this width at the right of the
  /// window, as high as it, and the strips are across what it leaves.
  final double? column;

  /// A full page is over the chart, with the strips in the app's own column:
  /// this one is not laid out, and its last width says nothing.
  final bool covered;

  /// Not null: the height the page keeps over [bottom], which scrolls past
  /// it but for its first row.
  final double? keep;

  /// The page with the chart: takes the room the strips leave.
  final Widget page;

  /// The panel over the live chart: over the page and [bottom], never over
  /// the strips.
  final Widget panel;

  /// The instrument strip, under the chart and the strips alike. The
  /// strips have priority: when they want more room than there is, this
  /// keeps its first row, measured, and scrolls (see [_SafetyLayout]).
  final Widget bottom;

  /// [bottom] is the panel for placing a mark, not the instruments: it
  /// must show its buttons, and the page keep room for MOB, whatever the
  /// strips take.
  final bool placing;

  /// [bottom] shows the figures. Without them it is only the phone's inset,
  /// and nothing of their first row is kept.
  final bool figures;

  /// The height [bottom] has, told after each change.
  final ValueChanged<double> onBottomHeight;

  @override
  State<_SafetyStrips> createState() => _SafetyStripsState();
}

class _SafetyStripsState extends State<_SafetyStrips> {
  /// Measured from the real layout (null until the first frame is done):
  /// the instruments' first row, and the tallest strip.
  double? _floor;
  double? _tallest;

  /// The same for the row of the first number alone, which is all that is
  /// kept beside a panel where large text puts SOG and COG in two rows.
  double? _firstRow;

  /// The strips' column beside the page, as last laid out.
  double _columnWidth = 0;

  /// The height the follow line adds above the first row.
  double _lineHeight = 0;

  bool get simulating => widget.simulating;
  List<Widget> get children => widget.children;
  Widget get page => widget.page;
  Widget get bottom => widget.bottom;

  @override
  Widget build(BuildContext context) =>
      LayoutBuilder(builder: (context, box) => _build(context, box.maxWidth));

  Widget _build(BuildContext context, double pageWidth) {
    final sizes = DhruvaSizes.of(context);
    final strips = [
      ...widget.first,
      if (simulating) const SimulatorBanner(),
      ...children,
    ];
    final inset = SideStripsScope.maybeOf(context);
    final theme = Theme.of(context);
    // What the strips' own SafeArea takes inside their room.
    final pad = MediaQuery.paddingOf(context);
    final atPanel = widget.besidePanel;
    final column = widget.column;
    // What a panel or the column at the right leaves of the window, for
    // the strips.
    final left = column != null
        ? pageWidth - column
        : atPanel == null
        ? null
        : pageWidth -
              pad.right -
              ChartPanelSize.besideWidth(
                pageWidth,
                pad,
                sizes,
                sideWidth: atPanel,
                leave: sizes.sideStripWidth,
              );
    final beside = left == null && stripsBeside(context);
    // The column says its own width when it is laid out: until then the last.
    inset?.value = widget.covered
        ? 0
        // With no strips, sheets have the whole width beside the column.
        : column != null && strips.isEmpty
        ? 0
        : left ?? (beside && strips.isNotEmpty ? pad.left + _columnWidth : 0);
    // The banner keeps clear of the status bar itself.
    final bannerFirst = simulating && widget.first.isEmpty;
    final stripsPad = strips.isEmpty
        ? 0.0
        : beside
        ? pad.top
        : (bannerFirst ? 0.0 : pad.top);
    final Widget top;
    if (strips.isEmpty) {
      top = const SizedBox.shrink();
    } else if (beside) {
      final left = MediaQuery.paddingOf(context).left;
      final right = MediaQuery.paddingOf(context).right;
      // The MOB button must stay reachable: the chart keeps the button's
      // width (and the insets' and gaps') even when that makes the strips
      // narrower than usual, never under [sideStripMin].
      final forButton = pageWidth - left - right - _mobRoom(sizes);
      final stripsMin = math.min(
        sizes.sideStripWidth,
        math.max(sizes.sideStripMin, forButton),
      );
      // On a wide window the folded sidebar's room is the chart's too.
      final stripsMax = math.max(
        stripsMin,
        math.min(
          pageWidth -
              left -
              sizes.sideChartFloor -
              (isWide(context) ? sizes.sidebarFoldedWidth : 0),
          forButton,
        ),
      );
      top = Material(
        key: const Key('sideStrips'),
        color: theme.scaffoldBackgroundColor,
        child: SafeArea(
          right: false,
          // The instruments under the column take the bottom inset.
          bottom: false,
          child: FitWidth(
            minWidth: stripsMin,
            maxWidth: stripsMax,
            onWidth: (w) {
              _columnWidth = w;
              inset?.value = left + w;
            },
            shrinkHeight: true,
            // Past the widest the chart allows, the strips scroll, with a
            // cue: never cut.
            child: ScrollWithCue(
              child: _tallestProbe(
                Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: strips,
                ),
              ),
            ),
          ),
        ),
      );
    } else {
      // On a short, narrow window the strips can be taller than the
      // room: they scroll, with a cue, in all the room the instrument
      // strip's floor leaves, and each is reached whole by scrolling.
      // Never cut.
      top = Material(
        key: const Key('topStrips'),
        color: theme.scaffoldBackgroundColor,
        child: SafeArea(
          top: !bannerFirst,
          // The panel is past the system's bar there.
          right: left == null,
          bottom: false,
          child: ScrollWithCue(
            shrinkWrap: true,
            child: _tallestProbe(
              Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: strips,
              ),
            ),
          ),
        ),
      );
    }
    // One layout either way round, with the same three children, so
    // turning the phone keeps the page's state.
    final layout = CustomMultiChildLayout(
      delegate: _SafetyLayout(
        beside: beside,
        bottomPad: pad.bottom,
        // Measured from the real layout; the theme's number until then.
        column: column,
        floor: widget.figures
            ? widget.figuresGiveWay
                  ? sizes.instrumentFloor + MediaQuery.paddingOf(context).bottom
                  : (left == null ? _floor : _firstRow) ?? sizes.instrumentFloor
            : MediaQuery.paddingOf(context).bottom,
        minInstruments:
            (widget.figures ? sizes.gapSmall : 0) +
            MediaQuery.paddingOf(context).bottom,
        // Beside a panel MOB is in its header.
        // Beside the column MOB is on the page.
        pageMin:
            widget.keep ??
            (left == null || column != null
                ? _mobRoom(sizes)
                : sizes.chartLeastHeight),
        // The room a pick takes from the figures is not the strips' to give.
        stripsPageMin: widget.figuresGiveWay
            ? (left == null ? _mobRoom(sizes) : sizes.chartLeastHeight)
            : null,
        stripsWidth: left,
        // On a wide window the sidebar, with its MOB, is in the page.
        pageMinBelow: isWide(context) ? sidebarFloor(sizes) : 0,
        placing: widget.placing,
        mobHeight: sizes.mobButton + sizes.mapButtonGap,
        tallest: (_tallest ?? 0) + stripsPad,
        hasStrips: strips.isNotEmpty,
      ),
      children: [
        LayoutId(id: _SafetyPart.top, child: top),
        LayoutId(
          id: _SafetyPart.page,
          child: MediaQuery.removePadding(
            context: context,
            removeTop: strips.isNotEmpty && !beside,
            removeLeft: strips.isNotEmpty && beside,
            // The column is past the system's bar there.
            removeRight: column != null,
            // The instrument strip under the page takes the phone's bar:
            // nothing above it keeps clear of the bar a second time.
            removeBottom: true,
            child: page,
          ),
        ),
        LayoutId(
          id: _SafetyPart.bottom,
          child: MeasureProbe(
            // A new one for the panel, so its height is always told.
            key: ValueKey(widget.placing),
            measure: (box) => box.size.height,
            onMeasured: (h) {
              if (mounted) widget.onBottomHeight(h);
            },
            // The panel is laid out as it is: its words give way by
            // themselves, its buttons never.
            child: widget.placing || !widget.figures || column != null
                ? widget.bottom
                : LayoutBuilder(
                    builder: (context, room) => FollowLinePlace(
                      // No room for the line over the first row without
                      // taking the MOB button's: it goes after the numbers.
                      last:
                          room.maxHeight <
                          (_floor ?? sizes.instrumentFloor) + _lineHeight - 0.5,
                      // Shown whole when there is room; otherwise it
                      // scrolls.
                      child: ScrollWithCue(
                        shrinkWrap: true,
                        // No bar over the numbers: the first row stays whole
                        // at the top, and the scroll bar says there is more.
                        showCue: false,
                        child: MeasureProbe(
                          // The row with SOG and COG, from the real fonts and
                          // text scale, in the current bearing mode, and the
                          // line apart, wherever it is.
                          measure: (box) {
                            _measureLine(box);
                            final pad =
                                sizes.instrumentPadV +
                                MediaQuery.paddingOf(context).bottom;
                            final first = _numbersHeight(
                              box,
                              wrapRowsHeight(box, 0, pad),
                            );
                            if (mounted && first != _firstRow) {
                              setState(() => _firstRow = first);
                            }
                            return _numbersHeight(
                              box,
                              wrapRowsHeight(
                                box,
                                InstrumentStrip.firstRowCells - 1,
                                sizes.instrumentPadV +
                                    MediaQuery.paddingOf(context).bottom,
                              ),
                            );
                          },
                          onMeasured: (v) {
                            if (mounted && _floor != v) {
                              setState(() => _floor = v);
                              widget.onFiguresFloor(v);
                            }
                          },
                          child: widget.bottom,
                        ),
                      ),
                    ),
                  ),
          ),
        ),
        // Last: over the page and the instruments.
        LayoutId(
          id: _SafetyPart.panel,
          child: MediaQuery.removePadding(
            context: context,
            removeTop: strips.isNotEmpty && !beside && left == null,
            removeLeft: strips.isNotEmpty && beside,
            child: widget.panel,
          ),
        ),
      ],
    );
    // The same wrapper in both orientations, so turning the phone keeps the
    // page's state. Beside, under a short strip column it is the only colour.
    return ColoredBox(color: theme.scaffoldBackgroundColor, child: layout);
  }

  /// Keeps [_lineHeight] as the line in [strip] is now.
  void _measureLine(RenderBox strip) {
    final line = findFollowLineBox(strip);
    final h = line == null || !line.stacked ? 0.0 : line.size.height;
    if (mounted && h != _lineHeight) setState(() => _lineHeight = h);
  }

  /// [measured], the first row's bottom in [strip], less the follow line
  /// when that is counted in it: above the row, or anywhere in a folded
  /// strip, which is measured whole.
  double _numbersHeight(RenderBox strip, double measured) {
    final line = findFollowLineBox(strip);
    return line != null && line.counted
        ? measured - line.size.height
        : measured;
  }

  /// The width the MOB button needs in the chart page, with its gaps.
  static double _mobRoom(DhruvaSizes sizes) =>
      sizes.mobButton + 2 * sizes.mapButtonGap;

  Widget _tallestProbe(Widget column) => MeasureProbe(
    measure: tallestChild,
    onMeasured: (v) {
      if (mounted && _tallest != v) setState(() => _tallest = v);
    },
    child: column,
  );
}

enum _SafetyPart { top, page, bottom, panel }

/// Lays out the strips, the chart page and the instrument strip, the same
/// way round in portrait and landscape: the strips first, in up to all the
/// height but the instruments' [floor] (their first row, measured), but never
/// less than the [tallest] strip, so each can be seen whole: the strips win
/// if both cannot fit. Then the instruments, scrolling in what is left; the
/// page gets the rest. Across the top (portrait) the instruments span the
/// bottom; beside (landscape) the strips are a column at the left and the
/// instruments run under the column and the page.
class _SafetyLayout extends MultiChildLayoutDelegate {
  _SafetyLayout({
    required this.beside,
    this.column,
    required this.bottomPad,
    required this.floor,
    required this.minInstruments,
    required this.pageMin,
    this.stripsPageMin,
    this.stripsWidth,
    required this.pageMinBelow,
    required this.placing,
    required this.mobHeight,
    required this.tallest,
    required this.hasStrips,
  });

  final bool beside;

  /// Not null: the bottom is a column of this width at the right.
  final double? column;

  /// The system's bar at the foot, which the page beside the column keeps
  /// clear of.
  final double bottomPad;
  final double floor;
  final double minInstruments;

  /// Beside the chart: the least height the page keeps for its buttons.
  final double pageMin;

  /// What the strips leave the page, when not [pageMin].
  final double? stripsPageMin;

  /// Not null: a panel is at the right, over all the height, and the strips
  /// are across the top of this width at its left. The page keeps [pageMin].
  final double? stripsWidth;

  /// Strips across the top: the least height the page keeps under them
  /// (on a wide window, the sidebar's top row with MOB). The strips and the
  /// instruments scroll in what is left.
  final double pageMinBelow;

  /// The bottom is the panel for placing a mark. It is laid out first, and
  /// the page keeps [mobHeight] for MOB: the strips scroll in what is left.
  final bool placing;
  final double mobHeight;
  final double tallest;
  final bool hasStrips;

  @override
  void performLayout(Size size) {
    final w = size.width;
    final h = size.height;
    if (placing) {
      _layoutPlacing(w, h);
      return;
    }
    if (column case final column?) {
      _layoutColumn(w, h, column);
      return;
    }
    // The strips win, but leave a sliver (and the bottom inset) for the
    // instruments, so they are still there to scroll to.
    final keep = beside ? 0.0 : pageMinBelow;
    final stripRoom = hasStrips
        ? math.max(
            0.0,
            math.min(
              h - minInstruments - keep,
              math.max(
                h -
                    floor -
                    (stripsWidth == null ? 0 : stripsPageMin ?? pageMin),
                tallest,
              ),
            ),
          )
        : 0.0;
    final t = layoutChild(
      _SafetyPart.top,
      BoxConstraints(maxWidth: stripsWidth ?? w, maxHeight: stripRoom),
    );
    positionChild(_SafetyPart.top, Offset.zero);
    // Beside, the strips are a column: the instruments go under it too.
    final b = layoutChild(
      _SafetyPart.bottom,
      BoxConstraints(
        maxWidth: w,
        // Beside the chart the instruments leave the page room for its map
        // buttons (the MOB button above all), but never less than their
        // first row.
        // Across the top the same holds: what is over the first row (the
        // follow line among it) never takes the MOB button's room.
        maxHeight: math.max(
          0,
          math.min(
            h - t.height - keep,
            math.max(floor, h - t.height - math.max(keep, pageMin)),
          ),
        ),
      ),
    );
    positionChild(_SafetyPart.bottom, Offset(0, h - b.height));
    final room = math.max(0.0, h - b.height - (beside ? 0 : t.height));
    layoutChild(
      _SafetyPart.page,
      BoxConstraints.tight(Size(math.max(0, w - (beside ? t.width : 0)), room)),
    );
    positionChild(
      _SafetyPart.page,
      Offset(beside ? t.width : 0, beside ? 0 : t.height),
    );
    _layoutPanel(w, h, t);
  }

  /// The column first, at the right. The strips are across the rest, and
  /// the page under them keeps [pageMin] for the MOB button: they scroll
  /// in what is left.
  void _layoutColumn(double w, double h, double column) {
    layoutChild(_SafetyPart.bottom, BoxConstraints.tight(Size(column, h)));
    positionChild(_SafetyPart.bottom, Offset(w - column, 0));
    final rest = math.max(0.0, w - column);
    final t = layoutChild(
      _SafetyPart.top,
      BoxConstraints(
        maxWidth: rest,
        maxHeight: hasStrips ? math.max(0, h - bottomPad - pageMin) : 0,
      ),
    );
    positionChild(_SafetyPart.top, Offset.zero);
    layoutChild(
      _SafetyPart.page,
      BoxConstraints.tight(Size(rest, math.max(0, h - bottomPad - t.height))),
    );
    positionChild(_SafetyPart.page, Offset(0, t.height));
    _layoutPanel(w, h, t);
  }

  /// All of the page's side of the strips, down to the screen's foot.
  void _layoutPanel(double w, double h, Size t) {
    final at = stripsWidth != null
        ? Offset.zero
        : Offset(beside ? t.width : 0, beside ? 0 : t.height);
    layoutChild(
      _SafetyPart.panel,
      BoxConstraints.tight(
        Size(math.max(0, w - at.dx), math.max(0, h - at.dy)),
      ),
    );
    positionChild(_SafetyPart.panel, at);
  }

  void _layoutPlacing(double w, double h) {
    final keep = math.max(mobHeight, pageMinBelow);
    final b = layoutChild(
      _SafetyPart.bottom,
      BoxConstraints(maxWidth: w, maxHeight: math.max(0, h - keep)),
    );
    positionChild(_SafetyPart.bottom, Offset(0, h - b.height));
    final stripRoom = hasStrips
        ? math.max(
            0.0,
            math.min(
              math.max(h - floor, tallest),
              h - b.height - (beside ? 0 : keep),
            ),
          )
        : 0.0;
    final t = layoutChild(
      _SafetyPart.top,
      BoxConstraints(maxWidth: w, maxHeight: stripRoom),
    );
    positionChild(_SafetyPart.top, Offset.zero);
    final room = math.max(0.0, h - b.height - (beside ? 0 : t.height));
    layoutChild(
      _SafetyPart.page,
      BoxConstraints.tight(Size(math.max(0, w - (beside ? t.width : 0)), room)),
    );
    positionChild(
      _SafetyPart.page,
      Offset(beside ? t.width : 0, beside ? 0 : t.height),
    );
    _layoutPanel(w, h, t);
  }

  @override
  bool shouldRelayout(_SafetyLayout old) =>
      beside != old.beside ||
      column != old.column ||
      bottomPad != old.bottomPad ||
      placing != old.placing ||
      mobHeight != old.mobHeight ||
      floor != old.floor ||
      minInstruments != old.minInstruments ||
      pageMin != old.pageMin ||
      stripsPageMin != old.stripsPageMin ||
      stripsWidth != old.stripsWidth ||
      pageMinBelow != old.pageMinBelow ||
      tallest != old.tallest ||
      hasStrips != old.hasStrips;
}

/// The column beside the chart: the time, the route and the figures in one
/// scroll. Where the first figures would not be in view under the route's
/// line, the line goes after them.
class _FollowColumn extends StatefulWidget {
  const _FollowColumn({required this.time, required this.figures});

  final Widget time;
  final Widget figures;

  @override
  State<_FollowColumn> createState() => _FollowColumnState();
}

class _FollowColumnState extends State<_FollowColumn> {
  double _time = 0;
  double _line = 0;
  double _first = 0;

  void _measure(RenderBox strip) {
    final line = findFollowLineBox(strip);
    final h = line?.size.height ?? 0;
    final rows = wrapRowsHeight(
      strip,
      InstrumentStrip.firstRowCells - 1,
      DhruvaSizes.of(context).instrumentPadV,
    );
    final first = line != null && line.counted ? rows - h : rows;
    if (mounted && (h != _line || first != _first)) {
      setState(() {
        _line = h;
        _first = first;
      });
    }
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, room) => FollowLinePlace(
      last: room.maxHeight < _time + _line + _first - 0.5,
      child: ScrollWithCue(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            MeasureProbe(
              measure: (box) => box.size.height,
              onMeasured: (h) {
                if (mounted && h != _time) setState(() => _time = h);
              },
              child: widget.time,
            ),
            MeasureProbe(
              // Its height, so that any change is looked at again.
              measure: (box) {
                _measure(box);
                return box.size.height;
              },
              onMeasured: (_) {},
              child: widget.figures,
            ),
          ],
        ),
      ),
    ),
  );
}

/// The engine's events ended: the watch is no longer being monitored.
class MonitorLostStrip extends StatelessWidget {
  const MonitorLostStrip({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final short = isShortScreen(context);
    return Material(
      color: theme.colorScheme.primary,
      child: Padding(
        padding: EdgeInsets.all(short ? 6 : 12),
        child: Text(
          monitorLostText,
          key: const Key('monitorLost'),
          style:
              (short ? theme.textTheme.titleMedium : theme.textTheme.titleLarge)
                  ?.copyWith(
                    color: theme.colorScheme.onPrimary,
                    fontWeight: FontWeight.w900,
                  ),
        ),
      ),
    );
  }
}

/// The saved depth settings (shallow, safety, deep) could not be read, so
/// the charts use the defaults, which may be shallower than the boat
/// needs. It can't be closed. "Depths" (or a tap on it) opens Chart
/// settings; a depth saved there clears it.
class S52RestoreStrip extends StatelessWidget {
  const S52RestoreStrip({
    super.key,
    required this.safetyM,
    required this.onOpen,
  });

  /// The safety depth in use now; null when not known.
  final double? safetyM;
  final VoidCallback onOpen;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    final short = isShortScreen(context);
    final beside = stripsBeside(context);
    final style = short
        ? theme.textTheme.bodyMedium
        : theme.textTheme.titleMedium;
    final words = Text(
      s52StripText(safetyM),
      style: style?.copyWith(
        color: scheme.primary,
        fontWeight: FontWeight.w800,
      ),
    );
    final button = OutlinedButton(
      key: const Key('s52RestoreDepths'),
      style: OutlinedButton.styleFrom(
        minimumSize: Size(sizes.buttonMinWidth, sizes.button),
      ),
      onPressed: onOpen,
      child: const Text('Depths'),
    );
    return Material(
      key: const Key('s52RestoreStrip'),
      color: scheme.surface,
      child: InkWell(
        onTap: onOpen,
        child: Container(
          constraints: BoxConstraints(minHeight: sizes.bannerMin),
          padding: EdgeInsets.symmetric(
            horizontal: sizes.gapLarge,
            vertical: short ? 2 : sizes.gapSmall,
          ),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: scheme.primary, width: 3)),
          ),
          child: Row(
            children: [
              Icon(Icons.warning_amber, color: scheme.primary),
              SizedBox(width: sizes.gap),
              Expanded(
                child: beside
                    ? Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          words,
                          SizedBox(height: sizes.gapSmall),
                          button,
                        ],
                      )
                    : words,
              ),
              if (!beside) ...[SizedBox(width: sizes.gap), button],
            ],
          ),
        ),
      ),
    );
  }
}

/// No GPS. Either the device's own is off (location off, permission
/// missing, stream failed: the boat position and the anchor watch get
/// nothing from this device), with the one button that can put it right, or
/// positions just stopped coming.
class GpsOffBanner extends StatelessWidget {
  const GpsOffBanner({
    super.key,
    required GpsOff this.why,
    this.onPressed,
    this.onNotNow,
  }) : _lastAt = null;

  /// The last position came at [time].
  const GpsOffBanner.lastAt(String time, {super.key})
    : why = null,
      onPressed = null,
      onNotNow = null,
      _lastAt = time;

  /// No position has come at all, though one is needed.
  const GpsOffBanner.missing({super.key})
    : why = null,
      onPressed = null,
      onNotNow = null,
      _lastAt = null;

  final GpsOff? why;
  final VoidCallback? onPressed;

  /// The first start's question: why GPS is asked for, and "Not now".
  final VoidCallback? onNotNow;
  final String? _lastAt;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final sizes = DhruvaSizes.of(context);
    final words = why == null
        ? null
        : gpsOffWords(
            why!,
            linux: defaultTargetPlatform == TargetPlatform.linux,
          );
    final button = onPressed == null ? null : words?.button;
    final style = theme.textTheme.titleMedium?.copyWith(color: scheme.primary);
    // With two buttons the words take the width and the buttons go under
    // them sooner: MOB needs the height.
    final asks = onNotNow != null;
    final buttonStyle = asks
        ? EdgeInsets.symmetric(horizontal: sizes.gapSmall)
        : null;
    final says = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(Icons.gps_off, color: scheme.primary),
        const SizedBox(width: 12),
        Flexible(
          child: ConstrainedBox(
            // Beside a button, long words wrap rather than push it down.
            constraints: BoxConstraints(
              maxWidth: button == null
                  ? double.infinity
                  : asks
                  ? 2 * sizes.stripTextMax
                  : sizes.stripTextMax,
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  words?.title ??
                      (_lastAt == null
                          ? 'NO GPS POSITION'
                          : 'NO GPS POSITION — last one at $_lastAt'),
                  style: style?.copyWith(fontWeight: FontWeight.w800),
                ),
                if (onNotNow != null)
                  Text(
                    'It shows where you are.',
                    style: theme.textTheme.bodyMedium?.copyWith(
                      color: scheme.primary,
                    ),
                  ),
                if (words?.detail case final detail?)
                  Text(detail, style: style),
              ],
            ),
          ),
        ),
      ],
    );
    return Material(
      key: const Key('gpsOffBanner'),
      color: scheme.surface,
      child: Container(
        constraints: BoxConstraints(
          minHeight: isShortScreen(context) ? 0 : sizes.bannerMin,
        ),
        padding: EdgeInsets.symmetric(
          horizontal: 16,
          // The button brings its own room.
          vertical: isShortScreen(context) || button != null ? 4 : 8,
        ),
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: scheme.primary, width: 3)),
        ),
        child: button == null
            ? Row(children: [Expanded(child: says)])
            // In a narrow column the button goes under the words.
            : Wrap(
                alignment: WrapAlignment.spaceBetween,
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: sizes.gapSmall,
                children: [
                  says,
                  // Two buttons go under the words together.
                  Wrap(
                    spacing: sizes.gapSmall,
                    runSpacing: sizes.gapSmall,
                    children: [
                      if (onNotNow != null)
                        TextButton(
                          key: const Key('gpsNotNow'),
                          onPressed: onNotNow,
                          style: TextButton.styleFrom(
                            padding: buttonStyle,
                            minimumSize: Size(sizes.tapFloor, sizes.tapFloor),
                          ),
                          child: const Text('Not now'),
                        ),
                      OutlinedButton(
                        key: const Key('gpsFixButton'),
                        onPressed: onPressed,
                        style: OutlinedButton.styleFrom(
                          padding: buttonStyle,
                          minimumSize: Size(sizes.tapFloor, sizes.tapFloor),
                        ),
                        child: Text(button),
                      ),
                    ],
                  ),
                ],
              ),
      ),
    );
  }
}

/// No sound player for the alarm (Linux): told across the top of the
/// chart while a watch is armed, so it is known before an alarm.
class SoundPlayerStrip extends StatelessWidget {
  const SoundPlayerStrip({super.key, required this.text});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final short = isShortScreen(context);
    return Material(
      key: const Key('soundPlayerStrip'),
      color: scheme.surface,
      child: Container(
        constraints: BoxConstraints(
          minHeight: short ? 0 : DhruvaSizes.of(context).bannerMin,
        ),
        padding: EdgeInsets.symmetric(horizontal: 16, vertical: short ? 4 : 8),
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: scheme.primary, width: 3)),
        ),
        child: Row(
          children: [
            Icon(Icons.volume_off, color: scheme.primary),
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                text,
                style: theme.textTheme.titleMedium?.copyWith(
                  color: scheme.primary,
                  fontWeight: FontWeight.w800,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// The anchor watch's state across the top of the chart while armed. Tap
/// for the anchor page.
class AnchorStrip extends StatelessWidget {
  const AnchorStrip({super.key, required this.watch, required this.onTap});

  final AnchorWatch watch;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final alarm = watch.state.isAlarm;
    final problem = watch.serviceError;
    final short = isShortScreen(context);
    return Material(
      color: alarm ? scheme.primary : scheme.surface,
      child: InkWell(
        key: const Key('anchorStrip'),
        onTap: onTap,
        child: Container(
          constraints: BoxConstraints(
            // Compact type never shrinks a tap target.
            minHeight: short
                ? DhruvaSizes.of(context).tapFloor
                : DhruvaSizes.of(context).stripMin,
          ),
          padding: EdgeInsets.symmetric(
            horizontal: 16,
            vertical: short ? 4 : 8,
          ),
          decoration: BoxDecoration(
            border: Border(bottom: BorderSide(color: scheme.primary, width: 3)),
          ),
          child: Row(
            children: [
              Icon(Icons.anchor, color: alarm ? scheme.onPrimary : null),
              const SizedBox(width: 12),
              Expanded(
                child: Text(
                  problem == null
                      ? watch.statusText
                      : '${watch.statusText}\n$problem',
                  style:
                      (short
                              ? theme.textTheme.titleMedium
                              : theme.textTheme.titleLarge)
                          ?.copyWith(
                            color: alarm ? scheme.onPrimary : null,
                            fontWeight: FontWeight.w800,
                          ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Desktop pointer readout: range and bearing from the boat to the pointer,
/// and the variation at the boat when bearings are magnetic. Only built while a mouse hovers over the chart.
class _PointerReadout extends StatelessWidget {
  const _PointerReadout({
    required this.api,
    required this.boat,
    required this.at,
    required this.bearings,
  });

  final EngineApi api;
  final LatLonDto boat;
  final LatLonDto at;
  final ValueListenable<BearingMode>? bearings;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final mode = bearings?.value ?? BearingMode.trueOnly;
    String text;
    try {
      // Everything is the engine's, and the magnetic bearing and the Var
      // both use the variation at the boat, so the two agree.
      final rb = api.rangeBearing(boat, at);
      final magnetic = mode != BearingMode.trueOnly;
      final m = magnetic
          ? api.magneticBearing(boat.lat, boat.lon, rb.bearingDeg)
          : null;
      final v = magnetic ? api.variationAt(boat.lat, boat.lon).varDeg : null;
      text =
          'From boat ${InstrumentStrip.distance(rb.distanceNm)} nm · '
          '${bearingLabel(rb.bearingDeg, m, mode)}'
          '${v == null ? '' : ' · Var ${formatVariation(v)}'}';
    } catch (_) {
      text = 'No reading';
    }
    return Material(
      key: const Key('pointerReadout'),
      color: theme.scaffoldBackgroundColor,
      shape: RoundedRectangleBorder(
        side: BorderSide(
          color: theme.colorScheme.onSurface,
          width: sizes.noteBorder,
        ),
        borderRadius: BorderRadius.circular(sizes.gapSmall),
      ),
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: sizes.gap,
          vertical: sizes.gapSmall,
        ),
        child: Text(text, style: theme.textTheme.titleMedium),
      ),
    );
  }
}

/// One place being picked for the position field [node] of a plugin's panel.
/// A panel picking its area from the view.
class _ViewArea {
  _ViewArea({
    required this.plugin,
    required this.panel,
    required this.entry,
    required this.frame,
    required this.chart,
    required this.before,
    required this.drawnBack,
    required this.controller,
  });

  final String plugin;
  final String panel;

  /// Its page in the panel over the chart; null when the panel is beside the
  /// chart.
  final Object? entry;
  bool get over => entry != null;

  /// The frame over the chart; null beside the chart, where it is all of it.
  Rect? frame;

  /// The chart's size the frame was worked out for.
  Size chart;

  /// The camera when it opened, and where opening moved it to.
  final MapCamera before;
  ({double zoom, LatLng centre})? drawnBack;
  final ViewAreaController controller;
}

class _PlacePick {
  _PlacePick(this.plugin, this.panel, this.node, this.label, this.reopen);

  /// There are saved marks to pick from.
  bool hasMarks = false;

  /// The list of marks, while it is open: where the boat was when it opened,
  /// and its page in the panel over the chart (none beside the chart).
  ({LatLonDto? boat, ChartPanelEntry<void>? entry})? list;

  String get listTitle => label.isEmpty ? 'Marks' : '$label: marks';

  /// The field's label, named by the bar.
  final String label;

  final String plugin;
  final String panel;
  final String node;
  final Completer<bool>? reopen;
  final done = Completer<PickedPlaceResult?>();

  void end(PickedPlaceResult? place, {bool reopen = false}) {
    if (done.isCompleted) return;
    this.reopen?.complete(reopen);
    done.complete(place);
  }
}

/// Placing a MOB mark: the cross at the middle of the chart that is left.
/// Move the chart under it, then Place (on the panel below).
class _PickCross extends StatelessWidget {
  const _PickCross();

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Positioned.fill(
      child: Center(
        child: IgnorePointer(
          child: SizedBox(
            key: const Key('pickCrosshair'),
            width: sizes.mobButton,
            height: sizes.mobButton,
            child: CustomPaint(
              painter: _CrossPainter(
                color: Theme.of(context).extension<DhruvaColors>()!.mob,
                width: sizes.noteBorder * 1.5,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _CrossPainter extends CustomPainter {
  const _CrossPainter({required this.color, required this.width});

  final Color color;
  final double width;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = color
      ..strokeWidth = width
      ..strokeCap = StrokeCap.round;
    final c = size.center(Offset.zero);
    canvas.drawLine(Offset(0, c.dy), Offset(size.width, c.dy), paint);
    canvas.drawLine(Offset(c.dx, 0), Offset(c.dx, size.height), paint);
    canvas.drawCircle(
      c,
      size.shortestSide * 0.12,
      paint..style = PaintingStyle.stroke,
    );
  }

  @override
  bool shouldRepaint(_CrossPainter o) => o.color != color || o.width != width;
}

/// The outline as a closed ring: the first point is repeated at the end.
List<LatLng> _closed(List<LatLng> pts) =>
    pts.length > 1 && pts.first != pts.last ? [...pts, pts.first] : pts;
