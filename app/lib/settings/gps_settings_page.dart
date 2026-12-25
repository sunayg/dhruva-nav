// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../anchor/anchor_sheet.dart' show anchorNotHereText, boatGpsQuestion;
import '../engine/engine_api.dart';
import '../widgets/dhruva_page.dart';
import 'settings_deps.dart';
import 'settings_widgets.dart';

const boatGpsOffWhileArmed =
    'The anchor alarm is on. Turning this off will set off the GPS lost '
    'alarm. Turn off?';
const simulatorWhileArmed =
    'The anchor alarm is on. It will keep using the real GPS once it has '
    'a fix.';

/// Settings › GPS: the Boat GPS switch (or why it is not here) and the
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

  final _speed = TextEditingController(text: '5');
  final _course = TextEditingController(text: '0');
  String? _simError;

  @override
  void initState() {
    super.initState();
    final running = _api.simConfig;
    if (running != null) {
      _speed.text = _fmt(running.sogKn);
      _course.text = _fmt(running.cogDeg);
    }
    try {
      _boat = _api.boatGps() ?? false;
    } on BridgeError {
      _boat = false;
    }
  }

  @override
  void dispose() {
    _speed.dispose();
    _course.dispose();
    super.dispose();
  }

  String _fmt(double v) => v == v.roundToDouble() ? '${v.round()}' : '$v';

  String _say(BridgeError e) =>
      e.message.isEmpty ? 'Engine error: ${e.kind.name}' : e.message;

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
      setState(() => _boatError = _say(e));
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
    final speed = _number(_speed.text);
    final course = _number(_course.text);
    if (speed == null || speed < 0 || speed > 99) {
      setState(() => _simError = 'Speed must be 0 to 99 knots.');
      return;
    }
    if (course == null || course < 0 || course > 360) {
      setState(() => _simError = 'Course must be 0 to 360 degrees.');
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
          sogKn: speed,
          cogDeg: course % 360,
        ),
      ),
    );
  }

  void _try(void Function() action) {
    try {
      action();
    } on BridgeError catch (e) {
      setState(() => _simError = _say(e));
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
    final heading = theme.textTheme.headlineSmall?.copyWith(
      fontWeight: FontWeight.w800,
    );
    return DhruvaPage(
      key: const Key('gpsSettingsPage'),
      api: _api,
      title: 'GPS',
      child: ListView(
        padding: const EdgeInsets.all(24),
        children: [
          Text('Boat GPS', style: heading),
          const SizedBox(height: 8),
          if (_deps.watch.allowedHere)
            _switchRow(
              theme,
              switchKey: const Key('boatGpsSwitch'),
              title: 'This device is the boat GPS',
              subtitle: boatGpsQuestion,
              value: _boat,
              onChanged: _setBoat,
            )
          else
            Text(
              anchorNotHereText,
              key: const Key('anchorNotHere'),
              style: theme.textTheme.titleMedium,
            ),
          if (_boatError != null) _notice(theme, _boatError!),
          const SizedBox(height: 32),
          Text('Simulator', style: heading),
          const SizedBox(height: 8),
          ..._simulator(theme),
        ],
      ),
    );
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
                'A pretend boat that starts at the centre of the chart. '
                'It is off again after the app restarts.',
            value: on,
            onChanged: _setSimulator,
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: TextField(
                  key: const Key('simSpeedField'),
                  controller: _speed,
                  enabled: !on,
                  keyboardType: const TextInputType.numberWithOptions(
                    decimal: true,
                  ),
                  style: theme.textTheme.titleLarge,
                  decoration: const InputDecoration(
                    labelText: 'Speed (kn)',
                    border: OutlineInputBorder(),
                  ),
                ),
              ),
              const SizedBox(width: 16),
              Expanded(
                child: TextField(
                  key: const Key('simCourseField'),
                  controller: _course,
                  enabled: !on,
                  keyboardType: const TextInputType.numberWithOptions(
                    decimal: true,
                  ),
                  style: theme.textTheme.titleLarge,
                  decoration: const InputDecoration(
                    labelText: 'Course (°)',
                    border: OutlineInputBorder(),
                  ),
                ),
              ),
            ],
          ),
          if (_simError != null)
            _notice(theme, _simError!, key: const Key('simError')),
        ],
      ),
    ),
  ];
}
