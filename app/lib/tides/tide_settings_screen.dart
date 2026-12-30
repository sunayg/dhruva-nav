// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../settings/settings_platform.dart';
import '../theme.dart';
import '../widgets/clear_dialog.dart';
import '../widgets/dhruva_page.dart';
import 'tide_credits_screen.dart';
import 'tide_prefs.dart';
import 'tides_layer_switch.dart';

/// Settings → Tides: tides on the chart, the sources (built-in sets and the
/// user's files), the height unit and the time zone.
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
    super.dispose();
  }

  void _load() {
    try {
      _sources = _api.tideSources();
      _error = null;
    } catch (e) {
      _error = errorText(e);
    }
  }

  /// Run an engine call; show its error, then read the list again.
  Future<void> _run(FutureOr<void> Function() call) async {
    String? failed;
    try {
      await call();
    } catch (e) {
      failed = errorText(e);
    }
    if (!mounted) return;
    setState(() {
      _load();
      if (failed != null) _error = failed;
    });
  }

  /// "+ Add tide files": a small choice, then the picker or a typed path.
  Future<void> _addFiles() async {
    final how = await showClearDialog<String>(
      context: context,
      builder: (dialog) => SimpleDialog(
        children: [
          for (final (key, label, value) in const [
            ('tideChooseFiles', 'Choose files', 'pick'),
            ('tideTypePath', 'Type a path', 'type'),
          ])
            SimpleDialogOption(
              key: Key(key),
              onPressed: () => Navigator.of(dialog).pop(value),
              child: SizedBox(
                height: DhruvaSizes.of(dialog).button,
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: Text(
                    label,
                    style: Theme.of(dialog).textTheme.titleLarge,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
    if (how == null || !mounted) return;
    List<String>? picked;
    if (how == 'type') {
      final path = await _typePath(pickerMissing: false);
      if (path != null) picked = [path];
    } else {
      try {
        picked = await _platform.pickFiles();
      } on PickerUnavailable {
        if (!mounted) return;
        final path = await _typePath(pickerMissing: true);
        if (path != null) picked = [path];
      }
    }
    if (!mounted || picked == null || picked.isEmpty) return;
    setState(() => _busy = true);
    await _run(() => _api.addTideFiles(picked!));
    if (mounted) setState(() => _busy = false);
  }

  Future<String?> _typePath({required bool pickerMissing}) =>
      showClearDialog<String>(
        context: context,
        builder: (_) => _TypePathDialog(pickerMissing: pickerMissing),
      );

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
      key: const Key('tideSettingsPage'),
      api: _api,
      title: 'Tides',
      child: ListView(
        padding: EdgeInsets.all(sizes.pagePad),
        children: [
          TidesLayerSwitch(prefs: widget.prefs),
          SizedBox(height: sizes.sectionGap),
          Text('Tide files', style: heading),
          SizedBox(height: sizes.gap),
          if (!anyOn)
            _notice(
              theme,
              sizes,
              'No tide data: every set is off and no files are added',
              const Key('tideNoData'),
            ),
          for (final s in _sources) _row(theme, sizes, s, users),
          SizedBox(height: sizes.gap),
          SizedBox(
            height: sizes.button,
            child: OutlinedButton(
              key: const Key('tideAddFiles'),
              onPressed: _busy ? null : _addFiles,
              child: const Text('+ Add tide files'),
            ),
          ),
          if (_error != null)
            _notice(theme, sizes, _error!, const Key('tideError')),
          SizedBox(height: sizes.sectionGap),
          Text('Height', style: heading),
          SizedBox(height: sizes.gap),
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
                SizedBox(height: sizes.sectionGap),
                Text('Time zone', style: heading),
                SizedBox(height: sizes.gap),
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
          SizedBox(height: sizes.sectionGap),
          SizedBox(
            height: sizes.button,
            child: OutlinedButton.icon(
              key: const Key('tideCreditsLink'),
              onPressed: () => unawaited(
                openPlace<void>(context, (_) => TideCreditsScreen(api: _api)),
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
      Wrap(spacing: sizes.gap, runSpacing: sizes.gap, children: children);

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

  Widget _notice(ThemeData theme, DhruvaSizes sizes, String text, Key key) =>
      Container(
        key: key,
        width: double.infinity,
        margin: EdgeInsets.symmetric(vertical: sizes.gap),
        padding: EdgeInsets.all(sizes.noticePad),
        decoration: BoxDecoration(
          border: Border.all(
            color: theme.colorScheme.primary,
            width: sizes.noticeBorder,
          ),
          borderRadius: BorderRadius.circular(sizes.noticeRadius),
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
        padding: EdgeInsets.symmetric(vertical: sizes.rowPadV),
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
                  onChanged: _busy
                      ? null
                      : (on) =>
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
              SizedBox(
                width: sizes.smallButton,
                height: sizes.smallButton,
                child: PopupMenuButton<String>(
                  key: Key('tideMenu_${s.key}'),
                  tooltip: 'More',
                  enabled: !_busy,
                  padding: EdgeInsets.zero,
                  icon: const Icon(Icons.more_horiz),
                  onSelected: (_) => _remove(s),
                  itemBuilder: (_) => [
                    PopupMenuItem<String>(
                      key: Key('tideRemove_${s.key}'),
                      value: 'remove',
                      height: sizes.button,
                      child: const Text('Remove'),
                    ),
                  ],
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// The typed-path box of the add step.
class _TypePathDialog extends StatefulWidget {
  const _TypePathDialog({required this.pickerMissing});

  /// The picker failed: say so above the box.
  final bool pickerMissing;

  @override
  State<_TypePathDialog> createState() => _TypePathDialogState();
}

class _TypePathDialogState extends State<_TypePathDialog> {
  final _controller = TextEditingController();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _done() {
    final path = _controller.text.trim();
    if (path.isNotEmpty) Navigator.of(context).pop(path);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final button = sizes.dialogButton;
    return AlertDialog(
      scrollable: true,
      title: const Text('Add a tide file'),
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (widget.pickerMissing) ...[
            Text(
              "The file picker isn't available here. Type the file path "
              'instead.',
              style: theme.textTheme.bodyLarge,
            ),
            SizedBox(height: sizes.gap),
          ],
          TextField(
            key: const Key('tidePathField'),
            controller: _controller,
            autofocus: true,
            style: theme.textTheme.titleLarge,
            decoration: const InputDecoration(
              labelText: 'File path',
              border: OutlineInputBorder(),
            ),
            onSubmitted: (_) => _done(),
          ),
        ],
      ),
      actions: [
        TextButton(
          key: const Key('tidePathCancel'),
          style: TextButton.styleFrom(minimumSize: button),
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(
          key: const Key('tidePathAdd'),
          style: TextButton.styleFrom(minimumSize: button),
          onPressed: _done,
          child: const Text('Add this file'),
        ),
      ],
    );
  }
}
