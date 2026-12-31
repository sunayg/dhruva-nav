// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../anchor/anchor_sheet.dart' show anchorNotHereText;
import '../engine/engine_api.dart';
import '../gps/gps_off.dart';
import '../theme.dart';
import '../widgets/page_ink.dart';
import '../widgets/auto_save_field.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/page_strips.dart';
import 'settings_deps.dart';
import 'settings_widgets.dart';

const boatGpsOffWhileArmed =
    'The anchor alarm is on. Turning this off will set off the GPS lost '
    'alarm. Turn off?';
const batteryRowLine = 'Keeps recording with the screen off';
const simulatorWhileArmed =
    'The anchor alarm is on. It will keep using the real GPS once it has '
    'a fix.';

/// Settings › GPS: the GPS's state, the Boat GPS switch (or why it is not here) and the
/// simulator.
class GpsSettingsPage extends StatefulWidget {
  const GpsSettingsPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  State<GpsSettingsPage> createState() => _GpsSettingsPageState();
}

class _GpsSettingsPageState extends State<GpsSettingsPage> {
  SettingsDeps get _deps => widget.deps;
  EngineApi get _api => _deps.api;

  bool _boat = false;
  String? _boatError;

  /// The measured seconds between fixes; null until there are fixes.
  double? _fixIntervalS;
  StreamSubscription<EngineEventDto>? _events;

  /// The speed and course the simulator starts with (the last ones used).
  double _speedKn = 5;
  double _courseDeg = 0;
  String? _simError;

  /// Shows "Not saved: …" after the page is gone.
  ScaffoldMessengerState? _messenger;

  @override
  void initState() {
    super.initState();
    final running = _api.simConfig;
    if (running != null) {
      _speedKn = running.sogKn;
      _courseDeg = running.cogDeg;
    }
    try {
      _boat = _api.boatGps() ?? false;
    } on BridgeError {
      _boat = false;
    }
    _readInterval();
    _events = _api.events().listen((e) {
      if ((e.kind == EngineEventKind.fix ||
              e.kind == EngineEventKind.positionOld) &&
          mounted) {
        setState(_readInterval);
      }
    });
  }

  void _readInterval() {
    try {
      _fixIntervalS = _api.fixIntervalS();
    } on BridgeError {
      _fixIntervalS = null;
    }
  }

  ChartStripsLink? _strips;

  @override
  void dispose() {
    _strips?.gpsPageOut(this);
    unawaited(_events?.cancel());
    super.dispose();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _messenger = ScaffoldMessenger.maybeOf(context);
    _strips = ChartStripsLink.maybeOf(context)?..gpsPageIn(this);
  }

  void _leftInvalid(String message) {
    final messenger = _messenger;
    if (messenger == null) return;
    // This runs while the page is being taken down: show it once the frame
    // is done.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!messenger.mounted) return;
      messenger.showSnackBar(SnackBar(content: Text(notSavedText(message))));
    });
  }

  String _fmt(double v) => v == v.roundToDouble() ? '${v.round()}' : '$v';

  // ---- Boat GPS ----

  Future<void> _setBoat(bool on) async {
    setState(() => _boatError = null);
    if (!on && _deps.watch.armed) {
      final ok = await _confirm(
        title: 'Turn off Boat GPS?',
        body: boatGpsOffWhileArmed,
        okLabel: 'Turn off',
      );
      if (!ok || !mounted) return;
    }
    try {
      _api.setBoatGps(on);
      setState(() => _boat = on);
    } on BridgeError catch (e) {
      setState(() => _boatError = errorText(e));
    }
  }

  // ---- Simulator ----

  double? _number(String text) =>
      double.tryParse(text.trim().replaceAll(',', '.'));

  Future<void> _setSimulator(bool on) async {
    setState(() => _simError = null);
    if (!on) {
      _try(() => _api.setSimulator(null));
      return;
    }
    if (_deps.watch.armed) {
      final ok = await _confirm(
        title: 'Start the simulator?',
        body: simulatorWhileArmed,
        okLabel: 'Start',
      );
      if (!ok || !mounted) return;
    }
    final at = _deps.mapCentre();
    _try(
      () => _api.setSimulator(
        SimConfigDto(
          start: LatLonDto(lat: at.latitude, lon: at.longitude),
          sogKn: _speedKn,
          cogDeg: _courseDeg,
        ),
      ),
    );
  }

  String? _checkSpeed(String text) {
    final v = _number(text);
    return v == null || v < 0 || v > 99 ? 'Speed must be 0 to 99 knots.' : null;
  }

  String? _checkCourse(String text) {
    final v = _number(text);
    return v == null || v < 0 || v > 360
        ? 'Course must be 0 to 360 degrees.'
        : null;
  }

  /// The running simulator takes the new speed and course and carries on
  /// from where the boat is now, not from where it started.
  Future<void> _saveSim({String? speed, String? course}) async {
    final running = _api.simConfig;
    if (speed != null) _speedKn = _number(speed)!;
    if (course != null) _courseDeg = _number(course)! % 360;
    // A save at dispose time after Off must not restart it.
    if (running == null) return;
    final last = _api.lastFix();
    final from = last != null && last.source == FixSourceDto.simulator
        ? last.pos
        : running.start;
    _api.setSimulator(
      SimConfigDto(start: from, sogKn: _speedKn, cogDeg: _courseDeg),
    );
  }

  void _try(void Function() action) {
    try {
      action();
    } on BridgeError catch (e) {
      setState(() => _simError = errorText(e));
    }
  }

  Future<bool> _confirm({
    required String title,
    required String body,
    required String okLabel,
  }) => settingsConfirm(context, title: title, body: body, okLabel: okLabel);

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return DhruvaPage(
      key: const Key('gpsSettingsPage'),
      api: _api,
      title: 'GPS',
      child: ListView(
        padding: EdgeInsets.all(sizes.pagePad),
        children: [
          _state(theme, sizes),
          SizedBox(height: sizes.sectionGap),
          if (_deps.watch.allowedHere)
            _switchRow(
              theme,
              switchKey: const Key('boatGpsSwitch'),
              title: 'Boat GPS',
              subtitle:
                  'On if this device stays aboard. The anchor alarm needs it.',
              value: _boat,
              onChanged: _setBoat,
            )
          else
            Text(
              anchorNotHereText,
              key: const Key('anchorNotHere'),
              style: sizes.rowDetail(theme.textTheme),
            ),
          if (_boatError != null) _notice(theme, _boatError!),
          SizedBox(height: sizes.gapSmall),
          Text(
            _fixIntervalS == null
                ? 'No position yet'
                : 'A position every ${_fixIntervalS!.toStringAsFixed(1)} s',
            key: const Key('fixInterval'),
            style: sizes.rowDetail(theme.textTheme),
          ),
          if (defaultTargetPlatform == TargetPlatform.android) ...[
            SizedBox(height: sizes.gapSmall),
            PageInk(
              key: const Key('batteryRow'),
              reach: sizes.pagePad,
              onTap: _openBattery,
              child: ConstrainedBox(
                constraints: BoxConstraints(minHeight: sizes.button),
                child: Padding(
                  padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
                  child: Row(
                    children: [
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              'Battery',
                              style: sizes.rowTitle(theme.textTheme),
                            ),
                            Text(
                              batteryRowLine,
                              style: sizes.rowDetail(theme.textTheme),
                            ),
                          ],
                        ),
                      ),
                      SizedBox(width: sizes.gapLarge),
                      const Icon(Icons.chevron_right),
                    ],
                  ),
                ),
              ),
            ),
          ],
          SizedBox(height: sizes.sectionGap),
          ..._simulator(theme),
        ],
      ),
    );
  }

  Future<void> _openBattery() async {
    if (await _deps.platform.openBatterySettings() || !mounted) return;
    _messenger?.showSnackBar(
      const SnackBar(content: Text('Open battery in Android settings.')),
    );
  }

  /// "GPS is working", "Looking for GPS" or off, with the strip's button.
  Widget _state(ThemeData theme, DhruvaSizes sizes) => ListenableBuilder(
    listenable: Listenable.merge([_deps.gpsOff, _api.simulating]),
    builder: (context, _) {
      final linux = defaultTargetPlatform == TargetPlatform.linux;
      final off = _deps.gpsOff?.value;
      final String title;
      final String? line;
      String? button;
      if (off != null) {
        final words = gpsOffWords(off, linux: linux);
        title = words.title;
        if (linux) {
          line =
              "Turn on location in this computer's settings. "
              'Dhruva keeps looking.';
        } else {
          line = words.detail ?? 'Dhruva needs it to show your boat.';
          button = words.button;
        }
      } else if (_deviceFix() case final fix?) {
        title = 'GPS is working';
        final acc = fix.accuracyM;
        line = acc == null ? null : 'Position is good to ${acc.round()} m.';
      } else {
        title = 'Looking for GPS';
        line =
            'The first position can take a minute. '
            'A clear view of the sky helps.';
      }
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            title,
            key: const Key('gpsState'),
            style: sizes.rowTitle(theme.textTheme),
          ),
          if (line != null) Text(line, style: sizes.rowDetail(theme.textTheme)),
          if (button != null && _deps.onTurnOnGps != null) ...[
            SizedBox(height: sizes.gapSmall),
            FilledButton(
              key: const Key('gpsStateButton'),
              onPressed: _deps.onTurnOnGps,
              style: FilledButton.styleFrom(
                minimumSize: Size(sizes.tapFloor, sizes.button),
              ),
              child: Text(button),
            ),
          ],
        ],
      );
    },
  );

  /// The device's position, if it is current.
  PositionFixDto? _deviceFix() {
    try {
      final fix = _api.lastFix();
      return fix != null &&
              fix.source == FixSourceDto.device &&
              !_api.positionIsOld()
          ? fix
          : null;
    } on BridgeError {
      return null;
    }
  }

  Widget _notice(ThemeData theme, String text, {Key? key}) =>
      settingsNotice(theme, text, key: key);

  Widget _switchRow(
    ThemeData theme, {
    required Key switchKey,
    required String title,
    String? subtitle,
    required bool value,
    required ValueChanged<bool>? onChanged,
  }) => settingsSwitchRow(
    context,
    theme,
    switchKey: switchKey,
    title: title,
    subtitle: subtitle,
    value: value,
    onChanged: onChanged,
  );

  List<Widget> _simulator(ThemeData theme) => [
    ValueListenableBuilder<bool>(
      valueListenable: _api.simulating,
      builder: (context, on, _) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _switchRow(
            theme,
            switchKey: const Key('simulatorSwitch'),
            title: 'Simulator',
            subtitle:
                "A pretend boat at the chart's centre. "
                'Turns off on restart.',
            value: on,
            onChanged: _setSimulator,
          ),
          if (on) ...[
            SizedBox(height: DhruvaSizes.of(context).gapSmall),
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: AutoSaveField(
                    key: const Key('simSpeedField'),
                    label: 'Speed (kn)',
                    initial: _fmt(_speedKn),
                    validate: _checkSpeed,
                    save: (t) => _saveSim(speed: t),
                    onLeftInvalid: _leftInvalid,
                  ),
                ),
                SizedBox(width: DhruvaSizes.of(context).gapLarge),
                Expanded(
                  child: AutoSaveField(
                    key: const Key('simCourseField'),
                    label: 'Course (°T)',
                    initial: _fmt(_courseDeg),
                    validate: _checkCourse,
                    save: (t) => _saveSim(course: t),
                    onLeftInvalid: _leftInvalid,
                  ),
                ),
              ],
            ),
          ],
          if (_simError != null)
            _notice(theme, _simError!, key: const Key('simError')),
        ],
      ),
    ),
  ];
}
