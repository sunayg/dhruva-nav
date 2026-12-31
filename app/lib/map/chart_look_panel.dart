// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../mob/mob_scope.dart';
import '../settings/depth_boxes.dart';
import '../settings/s52_settings_store.dart';
import '../settings/settings_widgets.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show errorText;
import '../widgets/dhruva_sheet.dart';
import '../widgets/segments.dart';

const _title = 'Chart settings';

/// Opens Chart settings over the map: a panel in the sidebar (wide), or a
/// sheet on the chart page [chart], with the pages over the map closed
/// first. [from] is the page that asked, or the chart. Answers whether Back
/// closed the sheet; in the sidebar Back goes to [from] by itself.
Future<bool> showChartLook({
  required BuildContext from,
  required BuildContext chart,
  required EngineApi api,
  required ValueListenable<MapCamera> camera,
}) async {
  if (opensInSidebar(from)) {
    await showDhruvaSheet<void>(
      context: from,
      title: _title,
      bodyScrolls: true,
      builder: (panel) => ChartLookPanel(
        api: api,
        camera: camera,
        onBack: () => Navigator.of(panel).maybePop(),
      ),
    );
    return false;
  }
  // Pages only: a dialog may hold a decision.
  Navigator.of(chart).popUntil((r) => r.isFirst || r is! PlaceRoute);
  var mapTapped = false;
  final back = await showBesideStrips<bool>(
    context: chart,
    isScrollControlled: true,
    // The chart is not dimmed: every change shows on it.
    takeTap: (_) async {
      mapTapped = true;
      return false;
    },
    builder: (sheet) {
      final media = MediaQuery.of(sheet);
      final keyboard = media.viewInsets.bottom;
      final sizes = DhruvaSizes.of(sheet);
      return PopScope<bool>(
        canPop: false,
        // Back and a tap on the map both come here.
        onPopInvokedWithResult: (done, _) {
          if (!done) Navigator.of(sheet).pop(!mapTapped);
        },
        child: Padding(
          padding: EdgeInsets.only(bottom: keyboard),
          child: ConstrainedBox(
            // Half the screen; with the keyboard up, leave the strips room,
            // and never less than the header and a row.
            constraints: BoxConstraints(
              maxHeight: math.max(
                sizes.button * 2 + sizes.gap,
                math.min(
                  media.size.height * 0.5,
                  media.size.height * 0.8 - keyboard,
                ),
              ),
            ),
            child: ChartLookPanel(
              api: api,
              camera: camera,
              onBack: () => Navigator.of(sheet).pop(true),
              onClose: () => Navigator.of(sheet).pop(false),
            ),
          ),
        ),
      );
    },
  );
  return back ?? false;
}

/// How vector charts look, over the map, so a change shows at once: all nine
/// settings on one page. In a sheet it has its own header, with Back, Close
/// and MOB; in the sidebar the sidebar's.
class ChartLookPanel extends StatefulWidget {
  const ChartLookPanel({
    super.key,
    required this.api,
    required this.camera,
    required this.onBack,
    this.onClose,
  });

  final EngineApi api;

  /// The chart's view, to say when nothing here would change.
  final ValueListenable<MapCamera> camera;

  /// Back to where the panel was opened from.
  final VoidCallback onBack;

  /// Back to the map. No Close button without it.
  final VoidCallback? onClose;

  /// How long the camera must be still before the charts here are read.
  static const settle = Duration(milliseconds: 300);

  @override
  State<ChartLookPanel> createState() => _ChartLookPanelState();
}

class _ChartLookPanelState extends State<ChartLookPanel> {
  EngineApi get _api => widget.api;
  late final S52SettingsStore _store;
  late final StreamSubscription<EngineEventDto> _sub;
  Timer? _settle;

  /// OpenCPN's chart zoom modifier, -5 to 5.
  int _detail = 0;
  String? _detailError;

  /// The slider is held: its value is not the engine's just now.
  bool _sliding = false;

  /// Why a change here changes nothing on the chart; null when it does.
  String? _unchanged;
  int _hereRead = 0;

  @override
  void initState() {
    super.initState();
    _store = S52SettingsStore(_api);
    _sub = _api.events().listen((e) {
      if (e.kind != EngineEventKind.chartsChanged) return;
      unawaited(_readHere());
      if (!_sliding) setState(_readDetail);
    });
    widget.camera.addListener(_cameraMoved);
    _readDetail();
    unawaited(_readHere());
  }

  @override
  void dispose() {
    _settle?.cancel();
    widget.camera.removeListener(_cameraMoved);
    _sub.cancel();
    _store.dispose();
    super.dispose();
  }

  void _cameraMoved() {
    _settle?.cancel();
    _settle = Timer(ChartLookPanel.settle, () => unawaited(_readHere()));
  }

  Future<void> _readHere() async {
    final read = ++_hereRead;
    final cam = widget.camera.value;
    final at = cam.center;
    final b = cam.visibleBounds;
    final z = cam.zoom.round();
    String? line;
    try {
      final drawn = [
        for (final c in _api.chartsHere(
          at.latitude,
          at.longitude,
          b.south,
          b.west,
          b.north,
          b.east,
          z,
        ))
          if (c.state == ChartHereStateDto.on_ &&
              c.info.kind != ChartKindDto.basemap)
            c,
      ];
      if (drawn.isEmpty) {
        line = 'Only the world map shows here. It does not change.';
      } else {
        final under = await _api.chartsUnder(
          at.latitude,
          at.longitude,
          b.south,
          b.west,
          b.north,
          b.east,
          z,
        );
        final seen = [
          for (final c in drawn)
            if (!under.containsKey(c.info.path)) c,
        ];
        final vector = seen.any(
          (c) =>
              c.info.kind == ChartKindDto.enc ||
              c.info.kind == ChartKindDto.cm93,
        );
        if (seen.isNotEmpty && !vector) {
          line =
              '${seen.first.folderName} is a picture, so it does not change.';
        }
      }
    } on BridgeError catch (e) {
      debugPrint('Dhruva: no charts here: $e');
    }
    if (mounted && read == _hereRead) setState(() => _unchanged = line);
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
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Column(
      key: const Key('chartLookPanel'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (SidebarScope.maybeOf(context) == null) _header(context),
        Flexible(
          // Not a lazy list: a box scrolled out of one would be taken down.
          child: SingleChildScrollView(
            key: const Key('chartLookScroll'),
            padding: EdgeInsets.all(sizes.pagePad),
            child: ListenableBuilder(listenable: _store, builder: _body),
          ),
        ),
      ],
    );
  }

  Widget _header(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    Widget button(String key, String tip, IconData icon, VoidCallback onTap) =>
        IconButton(
          key: Key(key),
          tooltip: tip,
          constraints: BoxConstraints.tightFor(
            width: sizes.button,
            height: sizes.button,
          ),
          onPressed: onTap,
          icon: Icon(icon),
        );
    return Padding(
      padding: EdgeInsets.fromLTRB(sizes.gap, sizes.gap, sizes.gap, 0),
      child: Row(
        children: [
          button('backButton', 'Back', Icons.arrow_back, widget.onBack),
          SizedBox(width: sizes.gapSmall),
          const Expanded(child: SheetTitle(_title)),
          if (widget.onClose case final close?)
            button('closeButton', 'Close', Icons.close, close),
          if (MobScope.maybeOf(context) != null) ...[
            SizedBox(width: sizes.gapSmall),
            const MobHeaderButton(),
          ],
        ],
      ),
    );
  }

  Widget _body(BuildContext context, Widget? _) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final warning = theme.extension<DhruvaColors>()!.warning;
    final saved = _store.saved;
    final category = saved?.category ?? DisplayCategoryDto.standard;
    final all = category == DisplayCategoryDto.other;
    final textOn = saved?.text ?? true;

    Widget heading(String words) => Padding(
      padding: EdgeInsets.only(top: sizes.sectionGap, bottom: sizes.gapSmall),
      child: Text(
        words,
        style: theme.textTheme.titleMedium?.copyWith(
          fontWeight: FontWeight.w800,
        ),
      ),
    );
    Widget note(String words) => Text(words, style: theme.textTheme.bodyLarge);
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

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_unchanged case final words?)
          Text(
            words,
            key: const Key('chartLookUnchanged'),
            style: theme.textTheme.titleMedium?.copyWith(color: warning),
          ),
        if (_store.restoreError != null)
          const WarningNote(
            'Your saved depths could not be read. These are the defaults. '
            'Check all three.',
            key: Key('s52RestoreNotice'),
          ),
        if (_store.error case final e?)
          WarningNote(e, key: const Key('vectorError')),
        heading('Level of detail'),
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
          DisplayCategoryDto.standard => note(
            'Buoys, lights and the usual chart marks.',
          ),
          DisplayCategoryDto.other => note(
            'Everything on the chart. It can look crowded.',
          ),
        },
        heading('Depths'),
        DepthBoxes(store: _store),
        // At All the numbers always show.
        row(
          'vectorDepthsSwitch',
          'Depth numbers',
          all ? 'Always on at All' : null,
          all || (saved?.showSoundings ?? false),
          all ? null : _store.setShowSoundings,
        ),
        heading('Names and notes'),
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
        heading('Closer charts appear'),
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
        Row(
          children: [
            Expanded(child: note('Later')),
            Expanded(
              child: Text(
                'Sooner',
                textAlign: TextAlign.end,
                style: theme.textTheme.bodyLarge,
              ),
            ),
          ],
        ),
        note('As you zoom in.'),
        if (_detailError case final e?)
          WarningNote(e, key: const Key('detailError')),
      ],
    );
  }
}

/// A warning in a box, with its sign.
class WarningNote extends StatelessWidget {
  const WarningNote(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final colour = theme.extension<DhruvaColors>()!.warning;
    return Container(
      margin: EdgeInsets.symmetric(vertical: sizes.gapSmall),
      padding: EdgeInsets.all(sizes.noticePad),
      decoration: BoxDecoration(
        border: Border.all(color: colour, width: sizes.noticeBorder),
        borderRadius: BorderRadius.circular(sizes.noticeRadius),
      ),
      child: Row(
        children: [
          Icon(Icons.warning_amber, color: colour),
          SizedBox(width: sizes.gap),
          Expanded(child: Text(text, style: theme.textTheme.titleMedium)),
        ],
      ),
    );
  }
}
