// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart'
    show ValueListenable, defaultTargetPlatform;
import 'package:flutter/scheduler.dart' show SchedulerPhase;
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter_map/flutter_map.dart';
import 'package:material_ui/material_ui.dart';

import 'anchor/alarm_screen.dart';
import 'alarm/alarm_hub.dart';
import 'anchor/alarm_service.dart';
import 'gps/device_gps.dart';
import 'gps/gps_link.dart';
import 'anchor/anchor_sheet.dart' show RestoreErrorBanner, SoundMayBeOnStrip;
import 'anchor/anchor_watch.dart';
import 'downloads/downloads_controller.dart';
import 'downloads/network_state.dart';
import 'engine/engine_api.dart';
import 'gpx/gpx_actions.dart';
import 'layout/chart_panel.dart';
import 'layout/places.dart';
import 'layout/sidebar.dart';
import 'layout/wide.dart';
import 'map/chart_screen.dart';
import 'mob/mob_scope.dart';
import 'mob/mob_screen.dart';
import 'mob/mob_strip.dart';
import 'mob/mob_watch.dart';
import 'plugins/notice_sound.dart';
import 'settings/chart_import_controller.dart';
import 'settings/chart_view.dart';
import 'settings/colour_mode_store.dart';
import 'settings/colours.dart';
import 'settings/settings_platform.dart';
import 'settings/ui_prefs.dart';
import 'theme.dart';
import 'tides/tide_prefs.dart';
import 'widgets/page_strips.dart';
import 'widgets/side_strips.dart';

/// The app once the engine is open. Owns the colour mode, since it sets
/// the whole theme.
class DhruvaApp extends StatefulWidget {
  const DhruvaApp({
    super.key,
    required this.api,
    this.mapController,
    this.alarmService,
    this.alarmPlayer,
    this.gpsOff,
    this.deviceGps,
    this.initialMode = ColourModeDto.day,
    this.modeStore,
    this.colours,
    this.initialSize = UiSize.auto,
    this.initialInstrumentsFolded = false,
    this.initialSidebarFolded = false,
    this.initialHoldHintSeen = false,
    this.initialBearings = BearingMode.trueOnly,
    this.initialChartView,
    this.uiPrefsStore,
    this.tidePrefs,
    this.gpxFiles,
    this.openedGpx,
    this.noticeSound,
    this.chartImport,
    this.downloads,
    this.networkState,
    this.settingsPlatform,
  });

  /// The files GPX needs (picker, cache); the real ones when null.
  final GpxFiles? gpxFiles;

  /// The sound of a plugin notice; the real one when null.
  final NoticeSound? noticeSound;

  /// Paths of GPX files opened from outside ("Open with"), already copied
  /// to the cache. Each opens the import preview.
  final Stream<OpenedFile>? openedGpx;

  /// The one chart import (Android), made once above the routes so it
  /// goes on when its screen is left.
  final ChartImportController? chartImport;

  /// What Settings asks of the device (Android or not, pickers, including
  /// the picker for a plugin's file request); the real one when null. For
  /// tests.
  final SettingsPlatform? settingsPlatform;

  /// The chart downloads shown in Get charts; the app makes its own when
  /// null. Nothing is asked of the engine until Get charts is opened.
  final DownloadsController? downloads;

  /// Whether the network is metered; reports unmetered when null.
  final NetworkState? networkState;

  /// The Size choice and instrument-strip fold saved last time.
  final UiSize initialSize;
  final bool initialInstrumentsFolded;

  /// Whether the sidebar (wide windows) starts folded.
  final bool initialSidebarFolded;

  /// "Hold for more" was said on this device before.
  final bool initialHoldHintSeen;
  final BearingMode initialBearings;

  /// Where the chart was looking last time; the whole world when null.
  final ChartView? initialChartView;

  /// Where those are saved; none in tests.
  final UiPrefsStore? uiPrefsStore;

  /// The tide preferences, loaded at start; defaults when none.
  final TidePrefsController? tidePrefs;

  /// Without [colours]: Auto is off, and this is the colour mode.
  final ColourModeDto initialMode;

  /// Without [colours], where a changed colour mode is saved.
  final ColourModeStore? modeStore;

  /// The colour choice as kept from last time.
  final ColoursStore? colours;

  final EngineApi api;

  /// Why the device GPS is off, if it is (DeviceGps.off); shown on the
  /// chart. Null in tests that do not use it.
  final ValueListenable<GpsOff?>? gpsOff;

  /// The device GPS, so the engine's request (interval, keep running with
  /// the screen off) can be applied to it. Null in tests that do not use
  /// it.
  final DeviceGps? deviceGps;
  final AlarmService? alarmService;
  final AlarmPlayer? alarmPlayer;
  final MapController? mapController;

  @override
  State<DhruvaApp> createState() => _DhruvaAppState();
}

class _DhruvaAppState extends State<DhruvaApp> with WidgetsBindingObserver {
  /// Which colours to show. Made after the watches, so its first question
  /// knows of a restored alarm.
  late final ColoursController _colours;
  late final ValueNotifier<ColourModeDto> _modeNotifier;
  ColourModeDto get _mode => _colours.mode;
  late final _sizeNotifier = ValueNotifier(widget.initialSize);
  late final _bearingsNotifier = ValueNotifier(widget.initialBearings);
  late final _foldedNotifier = ValueNotifier(widget.initialInstrumentsFolded);
  late final _sidebarFoldedNotifier = ValueNotifier(
    widget.initialSidebarFolded,
  );

  /// The wide layout's MOB slot, and whether a dialog is open over it.
  final _chartPanel = ChartPanelController();
  final _mobLink = SidebarMobLink();

  /// The chart's safety strips, drawn above a full page too (#124).
  final _chartStrips = ChartStripsLink();

  /// The MOB screen's own Navigator, for its question.
  final _mobNavKey = GlobalKey<NavigatorState>();

  /// System Back closes the question on the MOB screen. The app's Navigator
  /// is under that screen and would take it; this is asked first, being
  /// registered before the app is built.
  @override
  Future<bool> didPopRoute() async {
    final mob = _mobNavKey.currentState;
    if (mob == null || !mob.canPop()) return false;
    await mob.maybePop();
    return true;
  }

  /// Reaches the pages (pop back to the chart to pick a point).
  final _navKey = GlobalKey<NavigatorState>();

  /// Which routes are open, so a place-by-hand never closes a dialog.
  late final _routes = () {
    final watch = _RouteWatch(_mobLink, _chartStrips);
    _mobLink.places.rootRoutes = () => watch.routes;
    return watch;
  }();

  /// Lives as long as the app, whichever page is open, so the alarm sounds
  /// from anywhere. Started at once, not at first use: a restored armed
  /// watch must restart the background service and sound any alarm.
  late final AnchorWatch _watch;

  /// The one owner of the background service and the alarm sound, shared
  /// by the anchor watch and the MOB watch.
  late final AlarmHub _hub;

  /// The app-wide man-overboard watch; Ctrl+Space and Pause mark it from
  /// anywhere, even with a text field focused.
  late final MobWatch _mob;

  late final DownloadsController _downloads =
      widget.downloads ?? DownloadsController(api: widget.api);

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _chartStrips
      ..mobStrips = _mobStrips
      ..overChart = _stripsOverChart;
    _hub = AlarmHub(
      service: widget.alarmService ?? defaultAlarmService(),
      player: widget.alarmPlayer ?? defaultAlarmPlayer(),
    );
    _watch = AnchorWatch(api: widget.api, hub: _hub)..start();
    _mob = MobWatch(
      api: widget.api,
      hub: _hub,
      anchorAlarmUp: () => _watch.showAlarmScreen,
      onPressed: () => unawaited(widget.deviceGps?.askForMob()),
    )..start();
    // The platform's copy of what is watched (to sound by when the app is
    // gone) may be left from an earlier run: replace it, but only once
    // both states were read. A watch that may be on keeps the old copy.
    if (_watch.stateRead && _mob.stateRead) _hub.confirmWatching();
    _colours = ColoursController(
      api: widget.api,
      store:
          widget.colours ??
          ModeColoursStore(widget.initialMode, widget.modeStore),
      alarmUp: () =>
          _watch.showAlarmScreen ||
          _watch.state.isAlarm ||
          (_mob.active && _mob.showFullScreen) ||
          _mob.alarmSounding,
      alarms: Listenable.merge([_watch, _mob]),
    );
    _modeNotifier = ValueNotifier(_colours.mode);
    _colours.addListener(_onColours);
    final gps = widget.deviceGps;
    if (gps != null) _gpsLink = GpsLink(widget.api, gps, _hub)..start();
    _lifecycle = AppLifecycleListener(
      onResume: () {
        // Perhaps back from a settings page: the GPS may work now.
        unawaited(widget.deviceGps?.recheck());
        unawaited(_hub.recheckWarnings());
        _colours.check();
      },
      onShow: () => widget.api.setAppVisible(true),
      onHide: () => widget.api.setAppVisible(false),
    );
    HardwareKeyboard.instance.addHandler(_mob.handleKey);
  }

  /// Back from the system settings: the full-screen alarm or notifications
  /// may have been turned on (or off).
  late final AppLifecycleListener _lifecycle;

  GpsLink? _gpsLink;

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _lifecycle.dispose();
    _gpsLink?.dispose();
    HardwareKeyboard.instance.removeHandler(_mob.handleKey);
    _colours.dispose();
    _mob.dispose();
    _watch.dispose();
    _hub.dispose();
    _modeNotifier.dispose();
    _sizeNotifier.dispose();
    _bearingsNotifier.dispose();
    _foldedNotifier.dispose();
    _sidebarFoldedNotifier.dispose();
    _mobLink.dispose();
    _chartPanel.dispose();
    _chartStrips.dispose();
    _routes.pageOverChart.dispose();
    if (widget.downloads == null) _downloads.dispose();
    super.dispose();
  }

  void _onColours() {
    if (_colours.mode == _modeNotifier.value) return;
    setState(() {});
    _modeNotifier.value = _colours.mode;
  }

  void _setSize(UiSize s) {
    setState(() => _sizeNotifier.value = s);
    _save(widget.uiPrefsStore?.saveSize(s), 'Size');
  }

  void _setBearings(BearingMode b) {
    _bearingsNotifier.value = b;
    _save(widget.uiPrefsStore?.saveBearings(b), 'Bearings');
  }

  void _setFolded(bool folded) {
    _foldedNotifier.value = folded;
    _save(
      widget.uiPrefsStore?.saveInstrumentsFolded(folded),
      'Instrument fold',
    );
  }

  late var _holdHintSeen = widget.initialHoldHintSeen;

  void _holdHintShown() {
    _holdHintSeen = true;
    _save(widget.uiPrefsStore?.saveHoldHintSeen(), 'Hold hint');
  }

  void _setSidebarFolded(bool folded) {
    _sidebarFoldedNotifier.value = folded;
    _save(widget.uiPrefsStore?.saveSidebarFolded(folded), 'Sidebar fold');
  }

  void _setChartView(ChartView v) =>
      _save(widget.uiPrefsStore?.saveChartView(v), 'Chart view');

  void _save(Future<void>? saving, String what) {
    if (saving == null) return;
    unawaited(
      saving.catchError((Object e) {
        debugPrint('$what not saved: $e');
      }),
    );
  }

  /// Place mark [id] by hand: close the pages and sheets that hide the chart
  /// (never a dialog), then pick a point there.
  void _placeByHand(String id) {
    if (_watch.showAlarmScreen) {
      _mob.sayPlaceBlocked('Stop the anchor alarm first, then place the mark');
      return;
    }
    if (_routes.hasDialog) {
      _mob.sayPlaceBlocked('Close the open dialog first, then place the mark');
      return;
    }
    _navKey.currentState?.popUntil((r) => r.isFirst);
    _mob.startPlacing(id);
    _mob.showChart();
  }

  /// Chart on the MOB screen: close the pages and sheets that hide the chart
  /// (never a dialog, which may hold a decision), then show it.
  void _showChart() {
    if (!_routes.hasDialog) {
      _navKey.currentState?.popUntil((r) => r.isFirst);
    }
    _mob.showChart();
  }

  Widget _mobStrip({required bool beside, double? linesMax}) => MobStrip(
    error: _mob.error,
    mob: _mob,
    bearings: _bearingsNotifier,
    onPlaceByHand: _placeByHand,
    beside: beside,
    linesMax: linesMax,
    gpsOff: widget.gpsOff?.value,
  );

  /// The MOB strip, or a failed press with no MOB up yet, for the chart page
  /// to show while [_stripsOverChart].
  /// Its numbers and buttons are whole there; large text under them scrolls,
  /// so that it leaves some chart.
  List<Widget> _mobStrips(BuildContext context) => [
    if (_mob.error != null && !_mob.stripShown) MobErrorStrip(why: _mob.error!),
    if (_mob.stripShown)
      _mobStrip(beside: true, linesMax: 1.5 * DhruvaSizes.of(context).tapFloor),
  ];

  /// A panel is open at the side of the chart, or the followed route's
  /// figures are, so the strips go over what is left of it. Not under a
  /// page, nor may a dialog dim the MOB strip: it is in its own column then.
  bool _stripsOverChart(BuildContext context) =>
      (_chartPanel.isOpen && panelTakesSide(context) ||
          (_chartStrips.figuresAtSide?.call(context) ?? false)) &&
      _routes.pageOverChart.value == null &&
      !(_routes.coversChart && _mobStrips(context).isNotEmpty) &&
      !(_mob.active && _mob.showFullScreen) &&
      !_watch.showAlarmScreen;

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'Dhruva',
    debugShowCheckedModeBanner: false,
    theme: DhruvaTheme.of(
      _mode,
      density: resolveUiSize(_sizeNotifier.value, defaultTargetPlatform),
    ),
    navigatorKey: _navKey,
    navigatorObservers: [_routes],
    // The alarm screens, the MOB strip and the MOB button sit above every
    // page, sheet and dialog. The strip is a row above the pages (they move
    // down); MOB comes before the anchor alarm. While a full page covers the
    // chart, the chart's own safety strips come under the MOB strip, so no
    // page hides them (#124); on the chart they stay in the chart's layout.
    builder: (context, child) => WideScope(
      child: SidebarMobLinkScope(
        link: _mobLink,
        child: ListenableBuilder(
          listenable: Listenable.merge([
            _mob,
            _watch,
            widget.gpsOff,
            widget.api.simulating,
            _routes.pageOverChart,
            _chartStrips,
            _chartPanel,
          ]),
          builder: (context, _) {
            final mobFull = _mob.active && _mob.showFullScreen;
            final error = _mob.error != null && !mobFull;
            final strip = _mob.stripShown;
            // With a panel at the side the chart page shows them, over the
            // chart: a column here would leave the panel all of the rest.
            final inChart = _stripsOverChart(context);
            // Not over the full-screen alarm or MOB screen, which cover the
            // pages as they cover the chart's strips.
            // (A page shows its own SIMULATOR banner; the Anchor page its
            // own watch notices.)
            final lifted =
                _routes.pageOverChart.value != null &&
                    !mobFull &&
                    !_watch.showAlarmScreen
                ? [
                    for (final s in _chartStrips.strips())
                      if (!_chartStrips.anchorOnTop || !_anchorNotice(s)) s,
                  ]
                : const <Widget>[];
            final shown = ((error || strip) && !inChart) || lifted.isNotEmpty;
            // On a short, wide screen the strip is a column beside the pages
            // instead of a row above them, so it does not eat their height.
            final beside = stripsBeside(context);
            final sizes = DhruvaSizes.of(context);
            final liftedStrips = lifted.isEmpty
                ? null
                : ScrollWithCue(
                    key: const Key('pageStrips'),
                    shrinkWrap: !beside,
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: lifted,
                    ),
                  );
            final mobFirst = beside && strip && liftedStrips != null;
            final column = mobFirst
                // Beside the page the MOB strip comes first: its numbers stay
                // whole, and the chart's strips scroll in what is left (a
                // slice is always kept for them).
                ? PriorityColumn(
                    first: _mobStrip(beside: true),
                    second: liftedStrips,
                    secondFloor: 2 * sizes.tapFloor,
                  )
                : Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      // A failed press with no MOB up yet; once a MOB is up the
                      // error is the strip's own line.
                      if (error && !strip) MobErrorStrip(why: _mob.error!),
                      if (strip)
                        // Beside the pages the strip gets at most the column's height
                        // and scrolls its lower lines if they do not fit.
                        beside
                            ? Flexible(child: _mobStrip(beside: true))
                            : _mobStrip(beside: false),
                      // The chart's strips, over a page: they scroll, with a cue,
                      // in the room the MOB strip and the page's floor leave.
                      // Never cut.
                      if (liftedStrips != null) Flexible(child: liftedStrips),
                    ],
                  );
            // Above a page the chart's strips leave the page its header
            // (with its MOB) and a row; past that they scroll. The MOB strip
            // alone keeps its whole height, as it always has.
            final strips = beside || lifted.isEmpty
                ? column
                : ConstrainedBox(
                    constraints: BoxConstraints(
                      maxHeight: math.max(
                        0,
                        MediaQuery.sizeOf(context).height -
                            MediaQuery.paddingOf(context).vertical -
                            pageFloorUnderStrips(sizes),
                      ),
                    ),
                    child: column,
                  );
            // One Flex either way round, so turning the phone keeps the pages'
            // state.
            return Flex(
              direction: beside ? Axis.horizontal : Axis.vertical,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                // Always the first child, so the pages below keep their state.
                if (!shown)
                  const SizedBox.shrink()
                else if (beside)
                  ColoredBox(
                    color: Theme.of(context).scaffoldBackgroundColor,
                    child: SafeArea(
                      right: false,
                      // As narrow as the MOB lines allow, but never so wide that
                      // the chart page has no room for its own strips and the
                      // chart: past that the strip's lower lines scroll.
                      child: FitWidth(
                        minWidth: sizes.sideStripWidth,
                        maxWidth: math.min(
                          sizes.sideMobMax,
                          MediaQuery.sizeOf(context).width -
                              sizes.sideStripWidth -
                              sizes.sideChartFloor -
                              // The folded sidebar's room, on a wide window.
                              (isWide(context) ? sizes.sidebarFoldedWidth : 0),
                        ),
                        child: strips,
                      ),
                    ),
                  )
                else
                  ColoredBox(
                    color: Theme.of(context).scaffoldBackgroundColor,
                    child: SafeArea(bottom: false, child: strips),
                  ),
                Expanded(
                  // A page's barrier hides from screen readers what is painted
                  // before it, up to the nearest container: without this one
                  // that took the strips above too.
                  child: Semantics(
                    container: true,
                    explicitChildNodes: true,
                    child: MediaQuery.removePadding(
                      context: context,
                      removeTop: shown && !beside,
                      removeLeft: shown && beside,
                      child: Stack(
                        children: [
                          if (child != null)
                            MobScope(
                              onPress: _mob.press,
                              child: ChartStripsScope(
                                link: _chartStrips,
                                child: child,
                              ),
                            ),
                          // Over a dialog, pop-up menu or sheet without its own
                          // MOB (they cover the MOB button): the one MOB, at
                          // the covered MOB's place (the sidebar's, the chart's
                          // or a page header's).
                          Positioned.fill(
                            child: DialogMob(link: _mobLink, onMob: _mob.press),
                          ),
                          Positioned.fill(
                            child: AlarmOverlay(
                              watch: _watch,
                              api: widget.api,
                              mode: _mode,
                              onMob: _mob.press,
                            ),
                          ),
                          Positioned.fill(
                            child: MobOverlay(
                              navigatorKey: _mobNavKey,
                              mob: _mob,
                              bearings: _bearingsNotifier,
                              gpsOff: widget.gpsOff,
                              onPlaceByHand: _placeByHand,
                              onChart: _showChart,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ],
            );
          },
        ),
      ),
    ),
    // The chart page's strip column, so sheets over the chart leave it
    // clear.
    home: SideStripsScope(
      child: ChartPanelHost(
        controller: _chartPanel,
        child: ChartScreen(
          api: widget.api,
          watch: _watch,
          mob: _mob,
          mode: _mode,
          modeListenable: _modeNotifier,
          onSetMode: _colours.pick,
          colours: _colours,
          sizeListenable: _sizeNotifier,
          onSetSize: _setSize,
          bearingsListenable: _bearingsNotifier,
          onSetBearings: _setBearings,
          foldedListenable: _foldedNotifier,
          onSetFolded: _setFolded,
          sidebarFoldedListenable: _sidebarFoldedNotifier,
          onSetSidebarFolded: _setSidebarFolded,
          holdHintSeen: _holdHintSeen,
          onHoldHintShown: _holdHintShown,
          mapController: widget.mapController,
          initialView: widget.initialChartView,
          onViewChanged: _setChartView,
          gpsOff: widget.gpsOff,
          onTurnOnGps: widget.deviceGps?.turnOn,
          tidePrefs: widget.tidePrefs,
          gpxFiles: widget.gpxFiles,
          openedGpx: widget.openedGpx,
          noticeSound: widget.noticeSound,
          chartImport: widget.chartImport,
          settingsPlatform: widget.settingsPlatform,
          downloads: _downloads,
          network: widget.networkState ?? const DefaultNetworkState(),
          strips: _chartStrips,
        ),
      ),
    ),
  );
}

/// A strip the Anchor page shows in its own body.
bool _anchorNotice(Widget strip) =>
    strip is SoundMayBeOnStrip ||
    strip is RestoreErrorBanner ||
    strip is MonitorLostStrip ||
    strip is SoundPlayerStrip;

/// The least height a page keeps under the strips above it: its own
/// SIMULATOR banner, its header (with its MOB button) and one row.
double pageFloorUnderStrips(DhruvaSizes sizes) =>
    sizes.bannerMin + sizes.button + 2 * sizes.pageHeaderPad + sizes.tapFloor;

/// Keeps the open routes, to tell whether a dialog is up.
class _RouteWatch extends NavigatorObserver {
  _RouteWatch(this._link, this._strips);

  final SidebarMobLink _link;
  final ChartStripsLink _strips;
  final _routes = <Route<dynamic>>[];

  /// The full page (an opaque route) on top of the chart, which is then
  /// offstage: the app shows the chart's safety strips above it. Null on
  /// the chart.
  final pageOverChart = ValueNotifier<Route<dynamic>?>(null);

  Route<dynamic>? get _pageOver {
    for (final r in _routes.reversed) {
      if (r is TransitionRoute && r.opaque) {
        return r == _routes.first ? null : r;
      }
    }
    return null;
  }

  bool get hasDialog => _routes.any((r) => r is RawDialogRoute);

  /// A page, sheet or dialog is over the chart; not a drop-down or pop-up
  /// menu, which hangs on a button that must stay where it is.
  bool get coversChart => _routes
      .skip(1)
      .any(
        (r) =>
            r is! PopupRoute ||
            r is RawDialogRoute ||
            r is ModalBottomSheetRoute,
      );
  bool _coversSeen = false;

  /// The route on top puts a barrier over the MOB button below it (a dialog,
  /// a pop-up menu, a sheet without its own MOB).
  bool get covered => _routes.isNotEmpty && coversMob(_routes.last);

  /// The topmost route that is not such a cover: where the covered MOB is.
  Route<dynamic>? get under {
    for (final r in _routes.reversed) {
      if (!coversMob(r)) return r;
    }
    return null;
  }

  List<Route<dynamic>> get routes => List.of(_routes);

  /// Tells the listeners at once, so there is never a frame with no MOB or
  /// two: the route that covers the chart changes in the same frame. While
  /// the tree is building it waits for the frame's end.
  void _tell() {
    void set() {
      try {
        final under = covered ? this.under : null;
        if (_link.under.value != under) _link.under.value = under;
        if (_link.dialogOpen.value != covered) {
          _link.dialogOpen.value = covered;
        }
        final top = _pageOver;
        _strips.top = top;
        pageOverChart.value = top;
        if (_coversSeen != coversChart) {
          _coversSeen = coversChart;
          _strips.changed();
        }
      } on FlutterError {
        // The app is gone.
      }
    }

    if (WidgetsBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      WidgetsBinding.instance.addPostFrameCallback((_) => set());
    } else {
      set();
    }
  }

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) {
    _routes.add(route);
    _tell();
  }

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) {
    _routes.remove(route);
    _tell();
  }

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) {
    _routes.remove(route);
    _tell();
  }

  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) {
    _routes.remove(oldRoute);
    if (newRoute != null) _routes.add(newRoute);
    _tell();
  }
}
