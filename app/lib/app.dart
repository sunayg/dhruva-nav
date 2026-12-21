// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart'
    show ValueListenable, defaultTargetPlatform;
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter_map/flutter_map.dart';
import 'package:material_ui/material_ui.dart';

import 'anchor/alarm_screen.dart';
import 'alarm/alarm_hub.dart';
import 'anchor/alarm_service.dart';
import 'anchor/anchor_watch.dart';
import 'engine/engine_api.dart';
import 'map/chart_screen.dart';
import 'mob/mob_button_layer.dart';
import 'mob/mob_screen.dart';
import 'mob/mob_strip.dart';
import 'mob/mob_watch.dart';
import 'settings/colour_mode_store.dart';
import 'settings/ui_prefs.dart';
import 'theme.dart';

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
    this.initialMode = ColourModeDto.day,
    this.modeStore,
    this.initialSize = UiSize.auto,
    this.initialInstrumentsFolded = false,
    this.initialBearings = BearingMode.trueOnly,
    this.uiPrefsStore,
  });

  /// The Size choice and instrument-strip fold saved last time.
  final UiSize initialSize;
  final bool initialInstrumentsFolded;
  final BearingMode initialBearings;

  /// Where those are saved; none in tests.
  final UiPrefsStore? uiPrefsStore;

  /// The colour mode to open in (the one saved last time).
  final ColourModeDto initialMode;

  /// Where a changed colour mode is saved; none in tests.
  final ColourModeStore? modeStore;

  final EngineApi api;

  /// Why the device GPS is off, if it is (DeviceGps.off); shown on the
  /// chart. Null in tests that do not use it.
  final ValueListenable<String?>? gpsOff;
  final AlarmService? alarmService;
  final AlarmPlayer? alarmPlayer;
  final MapController? mapController;

  @override
  State<DhruvaApp> createState() => _DhruvaAppState();
}

class _DhruvaAppState extends State<DhruvaApp> {
  late ColourModeDto _mode = widget.initialMode;
  late final _modeNotifier = ValueNotifier(widget.initialMode);
  late final _sizeNotifier = ValueNotifier(widget.initialSize);
  late final _bearingsNotifier = ValueNotifier(widget.initialBearings);
  late final _foldedNotifier = ValueNotifier(widget.initialInstrumentsFolded);

  /// Reaches the pages (pop back to the chart to pick a point).
  final _navKey = GlobalKey<NavigatorState>();

  /// How far above the screen's bottom the chart's map area ends; the MOB
  /// button keeps above the instrument strip.
  final _chartBottom = ValueNotifier<double>(0);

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

  @override
  void initState() {
    super.initState();
    _hub = AlarmHub(
      service: widget.alarmService ?? defaultAlarmService(),
      player: widget.alarmPlayer ?? defaultAlarmPlayer(),
    );
    _watch = AnchorWatch(api: widget.api, hub: _hub)..start();
    _mob = MobWatch(api: widget.api, hub: _hub)..start();
    HardwareKeyboard.instance.addHandler(_mob.handleKey);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_mob.handleKey);
    _mob.dispose();
    _watch.dispose();
    _hub.dispose();
    _modeNotifier.dispose();
    _sizeNotifier.dispose();
    _bearingsNotifier.dispose();
    _foldedNotifier.dispose();
    _chartBottom.dispose();
    super.dispose();
  }

  void _setMode(ColourModeDto m) {
    setState(() => _mode = m);
    _modeNotifier.value = m;
    final store = widget.modeStore;
    if (store != null) {
      unawaited(
        store.save(m).catchError((Object e) {
          debugPrint('Colour mode not saved: $e');
        }),
      );
    }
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

  void _save(Future<void>? saving, String what) {
    if (saving == null) return;
    unawaited(
      saving.catchError((Object e) {
        debugPrint('$what not saved: $e');
      }),
    );
  }

  /// Place mark [id] by hand: back to the chart, then pick a point there.
  void _placeByHand(String id) {
    _navKey.currentState?.popUntil((r) => r.isFirst);
    _mob.startPlacing(id);
    _mob.showChart();
  }

  void _cycleMode() => _setMode(switch (_mode) {
    ColourModeDto.day => ColourModeDto.dusk,
    ColourModeDto.dusk => ColourModeDto.night,
    ColourModeDto.night => ColourModeDto.day,
  });

  @override
  Widget build(BuildContext context) => MaterialApp(
    title: 'Dhruva',
    debugShowCheckedModeBanner: false,
    theme: DhruvaTheme.of(
      _mode,
      density: resolveUiSize(_sizeNotifier.value, defaultTargetPlatform),
    ),
    navigatorKey: _navKey,
    // The alarm screens, the MOB strip and the MOB button sit above every
    // page, sheet and dialog. The strip is a row above the pages (they move
    // down); MOB comes before the anchor alarm.
    builder: (context, child) => ListenableBuilder(
      listenable: _mob,
      builder: (context, _) {
        final mobFull = _mob.active && _mob.showFullScreen;
        final error = _mob.error != null && !mobFull;
        final strip = _mob.stripShown;
        return Column(
          children: [
            // Always the first child, so the pages below keep their state.
            if (error || strip)
              SafeArea(
                bottom: false,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    // A failed press with no MOB up yet; once a MOB is up the
                    // error is the strip's own line.
                    if (error && !strip) MobErrorStrip(why: _mob.error!),
                    if (strip)
                      MobStrip(
                        error: _mob.error,
                        mob: _mob,
                        bearings: _bearingsNotifier,
                        onPlaceByHand: _placeByHand,
                      ),
                  ],
                ),
              )
            else
              const SizedBox.shrink(),
            Expanded(
              child: MediaQuery.removePadding(
                context: context,
                removeTop: error || strip,
                child: Stack(
                  children: [
                    ?child,
                    Positioned.fill(
                      child: AlarmOverlay(
                        watch: _watch,
                        api: widget.api,
                        mode: _mode,
                        mobButtonBelow: true,
                      ),
                    ),
                    Positioned.fill(
                      child: MobOverlay(
                        mob: _mob,
                        bearings: _bearingsNotifier,
                        onPlaceByHand: _placeByHand,
                      ),
                    ),
                    Positioned.fill(
                      child: MobButtonLayer(
                        onPressed: _mob.press,
                        chartBottom: _chartBottom,
                        changes: Listenable.merge([_mob, _watch]),
                        coveredByScreen: () =>
                            _watch.showAlarmScreen || mobFull,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        );
      },
    ),
    home: ChartScreen(
      api: widget.api,
      watch: _watch,
      mob: _mob,
      mobBottom: _chartBottom,
      mode: _mode,
      onCycleMode: _cycleMode,
      modeListenable: _modeNotifier,
      onSetMode: _setMode,
      sizeListenable: _sizeNotifier,
      onSetSize: _setSize,
      bearingsListenable: _bearingsNotifier,
      onSetBearings: _setBearings,
      foldedListenable: _foldedNotifier,
      onSetFolded: _setFolded,
      mapController: widget.mapController,
      gpsOff: widget.gpsOff,
    ),
  );
}
