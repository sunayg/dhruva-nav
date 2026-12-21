// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/settings_platform.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'tide_credits_screen.dart';
import 'tide_prefs.dart';

/// Settings → Tide data: the sources (built-in sets and the user's
/// files), the height unit and the time zone. The Tides on/off switch is
/// in the chart's Menu, not here.
class TideSettingsScreen extends StatefulWidget {
  const TideSettingsScreen({
    super.key,
    required this.api,
    required this.prefs,
    this.platform,
  });

  final EngineApi api;
  final TidePrefsController prefs;
  final SettingsPlatform? platform;

  @override
  State<TideSettingsScreen> createState() => _TideSettingsScreenState();
}

class _TideSettingsScreenState extends State<TideSettingsScreen> {
  List<TideSourceDto> _sources = const [];
  String? _error;
  bool _busy = false;

  /// The picker is missing; the user types a path instead.
  bool _typing = false;
  final _path = TextEditingController();
  StreamSubscription<EngineEventDto>? _sub;

  EngineApi get _api => widget.api;
  late final SettingsPlatform _platform =
      widget.platform ?? DefaultSettingsPlatform();

  @override
  void initState() {
    super.initState();
    // Subscribe first, then read (as the chart screen does).
    _sub = _api.events().listen((e) {
      if (e.kind != EngineEventKind.tidesChanged || !mounted) return;
      setState(_load);
    });
    _load();
  }

  @override
  void dispose() {
    _sub?.cancel();
    _path.dispose();
    super.dispose();
  }

  void _load() {
    try {
      _sources = _api.tideSources();
    } catch (e) {
      _error = errorText(e);
    }
  }

  /// Run an engine call; show its error, then read the list again.
  Future<void> _run(FutureOr<void> Function() call) async {
    try {
      await call();
      _error = null;
    } catch (e) {
      _error = errorText(e);
    }
    if (!mounted) return;
    setState(_load);
  }

  Future<void> _addFiles() async {
    List<String>? picked;
    try {
      picked = await _platform.pickFiles();
    } on PickerUnavailable {
      if (!mounted) return;
      setState(() {
        _typing = true;
        _error =
            "The file picker isn't available here. Type the file path "
            'instead.';
      });
      return;
    }
    if (!mounted || picked == null || picked.isEmpty) return;
    setState(() => _busy = true);
    await _run(() => _api.addTideFiles(picked!));
    if (mounted) setState(() => _busy = false);
  }

  Future<void> _addTyped() async {
    final path = _path.text.trim();
    if (path.isEmpty) return;
    setState(() => _busy = true);
    await _run(() => _api.addTideFiles([path]));
    if (!mounted) return;
    setState(() {
      _busy = false;
      if (_error == null) {
        _typing = false;
        _path.clear();
      }
    });
  }

  Future<void> _remove(TideSourceDto s) async {
    final ok = await confirmDelete(
      context,
      title: 'Remove tide file?',
      body:
          '"${s.name}" will no longer be used. Your original file is not '
          'deleted.',
      confirmLabel: 'Remove',
    );
    if (!ok || !mounted) return;
    await _run(() => _api.removeTideSource(s.key));
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final heading = theme.textTheme.titleLarge?.copyWith(
      fontWeight: FontWeight.w800,
    );
    final users = [
      for (final s in _sources)
        if (!s.builtin) s,
    ];
    final anyOn = _sources.any((s) => s.builtin ? s.enabled : true);
    return DhruvaPage(
      api: _api,
      title: 'Tide data',
      child: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Text('Data sets', style: heading),
          const SizedBox(height: 8),
          if (!anyOn)
            _notice(
              theme,
              'No tide data: every set is off and no files are added',
              const Key('tideNoData'),
            ),
          for (final s in _sources) _row(theme, sizes, s, users),
          const SizedBox(height: 8),
          SizedBox(
            height: sizes.button,
            child: FilledButton.icon(
              key: const Key('tideAddFiles'),
              onPressed: _busy ? null : _addFiles,
              icon: const Icon(Icons.note_add),
              label: const Text('Add tide files'),
            ),
          ),
          if (!_typing)
            SizedBox(
              height: sizes.button,
              child: TextButton(
                key: const Key('tideTypePath'),
                onPressed: _busy ? null : () => setState(() => _typing = true),
                child: const Text('Type a path instead'),
              ),
            ),
          if (_typing) ...[
            const SizedBox(height: 8),
            TextField(
              key: const Key('tidePathField'),
              controller: _path,
              style: theme.textTheme.titleLarge,
              decoration: const InputDecoration(
                labelText: 'File path',
                border: OutlineInputBorder(),
              ),
              onSubmitted: (_) => _addTyped(),
            ),
            const SizedBox(height: 8),
            SizedBox(
              height: sizes.button,
              child: OutlinedButton(
                key: const Key('tidePathAdd'),
                onPressed: _busy ? null : _addTyped,
                child: const Text('Add this file'),
              ),
            ),
          ],
          if (_error != null) _notice(theme, _error!, const Key('tideError')),
          const SizedBox(height: 24),
          Text('Height unit', style: heading),
          const SizedBox(height: 8),
          ValueListenableBuilder<TidePrefs>(
            valueListenable: widget.prefs,
            builder: (context, p, _) => Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                _choices(sizes, [
                  _choice(
                    sizes,
                    const Key('tideUnitMetres'),
                    'Metres',
                    p.unit == HeightUnit.metres,
                    () => widget.prefs.value = p.copyWith(
                      unit: HeightUnit.metres,
                    ),
                  ),
                  _choice(
                    sizes,
                    const Key('tideUnitFeet'),
                    'Feet',
                    p.unit == HeightUnit.feet,
                    () =>
                        widget.prefs.value = p.copyWith(unit: HeightUnit.feet),
                  ),
                ]),
                const SizedBox(height: 24),
                Text('Time zone of the times', style: heading),
                const SizedBox(height: 8),
                _choices(sizes, [
                  _choice(
                    sizes,
                    const Key('tideZoneDevice'),
                    'Device',
                    p.zone == TideTimeZone.device,
                    () => widget.prefs.value = p.copyWith(
                      zone: TideTimeZone.device,
                    ),
                  ),
                  _choice(
                    sizes,
                    const Key('tideZoneStation'),
                    'Station',
                    p.zone == TideTimeZone.station,
                    () => widget.prefs.value = p.copyWith(
                      zone: TideTimeZone.station,
                    ),
                  ),
                  _choice(
                    sizes,
                    const Key('tideZoneUtc'),
                    'UTC',
                    p.zone == TideTimeZone.utc,
                    () =>
                        widget.prefs.value = p.copyWith(zone: TideTimeZone.utc),
                  ),
                ]),
              ],
            ),
          ),
          const SizedBox(height: 24),
          SizedBox(
            height: sizes.button,
            child: OutlinedButton.icon(
              key: const Key('tideCreditsLink'),
              onPressed: () => Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => TideCreditsScreen(api: _api),
                ),
              ),
              icon: const Icon(Icons.info_outline),
              label: const Text('Credits'),
            ),
          ),
        ],
      ),
    );
  }

  Widget _choices(DhruvaSizes sizes, List<Widget> children) =>
      Wrap(spacing: 8, runSpacing: 8, children: children);

  Widget _choice(
    DhruvaSizes sizes,
    Key key,
    String label,
    bool on,
    VoidCallback onTap,
  ) {
    final style = ButtonStyle(
      minimumSize: WidgetStatePropertyAll(
        Size(sizes.smallButton, sizes.smallButton),
      ),
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
      // Desktop density would shrink the floor.
      visualDensity: VisualDensity.standard,
    );
    return on
        ? FilledButton(
            key: key,
            style: style,
            onPressed: onTap,
            child: Text(label),
          )
        : OutlinedButton(
            key: key,
            style: style,
            onPressed: onTap,
            child: Text(label),
          );
  }

  Widget _notice(ThemeData theme, String text, Key key) => Container(
    key: key,
    width: double.infinity,
    margin: const EdgeInsets.symmetric(vertical: 8),
    padding: const EdgeInsets.all(16),
    decoration: BoxDecoration(
      border: Border.all(color: theme.colorScheme.primary, width: 3),
      borderRadius: BorderRadius.circular(8),
    ),
    child: Text(text, style: theme.textTheme.titleMedium),
  );

  Widget _row(
    ThemeData theme,
    DhruvaSizes sizes,
    TideSourceDto s,
    List<TideSourceDto> users,
  ) {
    final kind = s.builtin ? 'Built in' : 'Your file';
    final detail = s.loading
        ? '$kind · Loading'
        : s.error != null
        ? kind
        : '$kind · ${s.stations} stations';
    Widget icon(Key key, IconData i, String tip, VoidCallback? onTap) =>
        IconButton(
          key: key,
          tooltip: tip,
          constraints: BoxConstraints.tightFor(
            width: sizes.smallButton,
            height: sizes.smallButton,
          ),
          onPressed: _busy ? null : onTap,
          icon: Icon(i),
        );
    final i = users.indexOf(s);
    return ConstrainedBox(
      constraints: BoxConstraints(minHeight: sizes.tile),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Row(
          children: [
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(s.name, style: sizes.rowTitle(theme.textTheme)),
                  Text(detail, style: sizes.rowDetail(theme.textTheme)),
                  if (s.error != null)
                    Text(
                      s.error!,
                      style: sizes
                          .rowDetail(theme.textTheme)
                          ?.copyWith(color: theme.colorScheme.error),
                    ),
                  for (final w in s.warnings)
                    Text(w, style: sizes.rowDetail(theme.textTheme)),
                ],
              ),
            ),
            if (s.builtin)
              // Desktop density would shrink the switch under the floor.
              Theme(
                data: theme.copyWith(
                  visualDensity: VisualDensity.standard,
                  materialTapTargetSize: sizes.isCompact
                      ? MaterialTapTargetSize.shrinkWrap
                      : MaterialTapTargetSize.padded,
                ),
                child: Switch(
                  key: Key('tideBuiltinSwitch_${s.key}'),
                  value: s.enabled,
                  onChanged: (on) =>
                      _run(() => _api.setBuiltinTidesEnabled(s.key, on)),
                ),
              )
            else ...[
              icon(
                Key('tideMoveUp_${s.key}'),
                Icons.arrow_upward,
                'Move up',
                i > 0
                    ? () => _run(() => _api.moveTideSource(s.key, true))
                    : null,
              ),
              icon(
                Key('tideMoveDown_${s.key}'),
                Icons.arrow_downward,
                'Move down',
                i < users.length - 1
                    ? () => _run(() => _api.moveTideSource(s.key, false))
                    : null,
              ),
              icon(
                Key('tideRemove_${s.key}'),
                Icons.delete,
                'Remove file',
                () => _remove(s),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
