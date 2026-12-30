// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/segments.dart';
import 'depths_page.dart' show WarningNote;
import 's52_settings_store.dart';
import 'settings_deps.dart';
import 'settings_widgets.dart';

/// Settings › Charts › Detail: what vector charts show, and how soon closer
/// charts appear. Every change saves at once.
class DetailPage extends StatefulWidget {
  const DetailPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  State<DetailPage> createState() => _DetailPageState();
}

class _DetailPageState extends State<DetailPage> {
  EngineApi get _api => widget.deps.api;
  late final S52SettingsStore _store;
  StreamSubscription<EngineEventDto>? _sub;

  /// OpenCPN's chart zoom modifier, -5 to 5.
  int _detail = 0;
  String? _detailError;

  /// The slider is held: its value is not the engine's just now.
  bool _sliding = false;

  @override
  void initState() {
    super.initState();
    _store = S52SettingsStore(_api);
    _sub = _api.events().listen((e) {
      if (e.kind != EngineEventKind.chartsChanged || _sliding) return;
      setState(_readDetail);
    });
    _readDetail();
  }

  void _readDetail() {
    try {
      _detail = _api.chartDetail().clamp(-5, 5);
    } catch (e) {
      _detailError = errorText(e);
    }
  }

  Future<void> _setDetail(double v) async {
    _sliding = false;
    String? error;
    try {
      await _api.setChartDetail(v.round());
    } catch (e) {
      error = errorText(e);
    }
    if (!mounted) return;
    setState(() {
      _detailError = error;
      // A refused value goes back to what is in force.
      _readDetail();
    });
  }

  @override
  void dispose() {
    _sub?.cancel();
    _store.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => DhruvaPage(
    key: const Key('detailPage'),
    api: _api,
    title: 'Detail',
    child: ListenableBuilder(listenable: _store, builder: _body),
  );

  Widget _body(BuildContext context, Widget? _) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final saved = _store.saved;
    final category = saved?.category ?? DisplayCategoryDto.standard;
    final textOn = saved?.text ?? true;
    final heading = theme.textTheme.titleMedium?.copyWith(
      fontWeight: FontWeight.w800,
    );
    Widget row(
      String key,
      String title,
      String? words,
      bool value,
      void Function(bool)? onChanged,
    ) => settingsSwitchRow(
      context,
      theme,
      switchKey: Key(key),
      title: title,
      subtitle: words,
      value: value,
      onChanged: saved == null ? null : onChanged,
    );
    return SingleChildScrollView(
      padding: EdgeInsets.all(sizes.pagePad),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (_store.error case final e?)
            WarningNote(e, key: const Key('vectorError')),
          Text('Show', style: heading),
          SizedBox(height: sizes.gapSmall),
          Segments<DisplayCategoryDto>(
            value: category,
            choices: [
              for (final (c, label) in const [
                (DisplayCategoryDto.base, 'Least'),
                (DisplayCategoryDto.standard, 'Standard'),
                (DisplayCategoryDto.other, 'All'),
              ])
                (c, 'vectorCategory_${c.name}', label),
            ],
            onChanged: _store.setCategory,
          ),
          SizedBox(height: sizes.gapSmall),
          switch (category) {
            DisplayCategoryDto.base => const WarningNote(
              'Buoys, beacons and lights are hidden.',
            ),
            DisplayCategoryDto.standard => Text(
              'Buoys, lights and the usual chart marks.',
              style: theme.textTheme.bodyLarge,
            ),
            DisplayCategoryDto.other => Text(
              'Everything on the chart. It can look crowded.',
              style: theme.textTheme.bodyLarge,
            ),
          },
          // At All the numbers always show.
          row(
            'vectorDepthsSwitch',
            'Depth numbers',
            null,
            category == DisplayCategoryDto.other ||
                (saved?.showSoundings ?? false),
            category == DisplayCategoryDto.other
                ? null
                : _store.setShowSoundings,
          ),
          row(
            'vectorTextSwitch',
            'Text',
            'Names and notes on the chart',
            textOn,
            _store.setText,
          ),
          row(
            'vectorNamesSwitch',
            'Buoy names',
            null,
            textOn && (saved?.showNames ?? false),
            textOn ? _store.setShowNames : null,
          ),
          row(
            'vectorLightsSwitch',
            'Light details',
            'Colour and rhythm, like Fl R 4s',
            textOn && (saved?.showLightDescriptions ?? false),
            textOn ? _store.setShowLights : null,
          ),
          SizedBox(height: sizes.sectionGap),
          Text('Closer charts appear', style: heading),
          SizedBox(
            height: sizes.button,
            child: Slider(
              key: const Key('chartDetailSlider'),
              min: -5,
              max: 5,
              divisions: 10,
              value: _detail.toDouble(),
              label: _detail > 0 ? '+$_detail' : '$_detail',
              onChangeStart: (_) => _sliding = true,
              onChanged: (v) => setState(() => _detail = v.round()),
              onChangeEnd: _setDetail,
            ),
          ),
          // Under the slider, not beside it: beside it they leave a narrow
          // phone no room for the slider.
          Row(
            children: [
              Expanded(child: Text('Later', style: theme.textTheme.bodyLarge)),
              SizedBox(width: sizes.gapLarge),
              Expanded(
                child: Text(
                  'Sooner',
                  textAlign: TextAlign.end,
                  style: theme.textTheme.bodyLarge,
                ),
              ),
            ],
          ),
          Text('As you zoom in.', style: theme.textTheme.bodyLarge),
          if (_detailError != null)
            WarningNote(_detailError!, key: const Key('detailError')),
        ],
      ),
    );
  }
}
