// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import 'chart_card.dart' show allHiddenText;
import 'chart_folder_list.dart';

/// The chart sheet's "Get charts" button popped it: open Get charts.
const getChartsChoice = 'get-charts';

/// "Charts on screen" as a sheet. Pops with [getChartsChoice] (offered only
/// with [getCharts]) or null. [centre], [bounds] and [zoom] are the map view
/// when it opened; the list is read for that view only.
Future<String?> showChartSheet(
  BuildContext context, {
  required EngineApi api,
  required LatLng centre,
  required LatLngBounds bounds,
  required int zoom,
  bool getCharts = false,
  ValueChanged<bool>? onUp,
}) {
  // The sheet's view does not move while it is up: a camera that stays put.
  final camera = ValueNotifier<MapCamera>(
    MapCamera(
      crs: const Epsg3857(),
      center: centre,
      zoom: zoom.toDouble(),
      rotation: 0,
      nonRotatedSize: const Size(1, 1),
      bounds: bounds,
    ),
  );
  return showDhruvaSheet<String>(
    title: 'Charts on screen',
    bodyScrolls: true,
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(
      maxHeight: MediaQuery.sizeOf(context).height * 0.5,
    ),
    builder: (sheet) => ChartsPanel(
      api: api,
      camera: camera,
      onUp: onUp,
      onGetCharts: getCharts
          ? () => Navigator.of(sheet).pop(getChartsChoice)
          : null,
    ),
  );
}

/// "Charts on screen": one row for each chart folder that touches the view,
/// with a switch, and the folder's single charts one tap down. It holds
/// nothing else: what is set once lives in Settings. It sits in a sheet (narrow) or in the sidebar (wide). The list is read for
/// the [camera]'s view, and again once the camera has been still for 300 ms.
/// With no chart in view it says so, with a "Get charts" button when there
/// is [onGetCharts].
class ChartsPanel extends StatefulWidget {
  const ChartsPanel({
    super.key,
    required this.api,
    required this.camera,
    this.onGetCharts,
    this.onUp,
  });

  final EngineApi api;

  /// The chart's view.
  final ValueListenable<MapCamera> camera;

  /// Told when the panel comes up and when it goes.
  final ValueChanged<bool>? onUp;

  /// Offers "Get charts" when no chart covers the view; null: no offer.
  final VoidCallback? onGetCharts;

  /// How long the camera must be still before the list is read again.
  static const settle = Duration(milliseconds: 300);

  @override
  State<ChartsPanel> createState() => _ChartsPanelState();
}

class _ChartsPanelState extends State<ChartsPanel> {
  Timer? _settle;
  final _scroll = ScrollController();

  /// The folders on screen and their charts, topmost first.
  Map<String, List<ChartHereDto>> _folders = const {};

  /// How many charts each folder holds, on screen or not; null: not read.
  Map<String, int>? _totals;

  /// What lies over each covered chart, as [EngineApi.chartsUnder] says it.
  Map<String, String> _under = const {};

  /// Bumped by every read; an older answer that comes late is dropped.
  int _underGen = 0;

  /// The folder whose charts are shown, or null for the folder list.
  String? _folder;

  late final StreamSubscription<EngineEventDto> _sub;

  @override
  void initState() {
    super.initState();
    widget.camera.addListener(_cameraMoved);
    _read();
    final up = widget.onUp;
    if (up != null) up(true);
    _sub = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && mounted) {
        _totals = null;
        setState(_read);
      }
    });
  }

  @override
  void didUpdateWidget(ChartsPanel old) {
    super.didUpdateWidget(old);
    if (old.camera != widget.camera) {
      old.camera.removeListener(_cameraMoved);
      widget.camera.addListener(_cameraMoved);
    }
  }

  @override
  void dispose() {
    _settle?.cancel();
    widget.camera.removeListener(_cameraMoved);
    _sub.cancel();
    _scroll.dispose();
    widget.onUp?.call(false);
    super.dispose();
  }

  /// The chart moved: read again once it has been still.
  void _cameraMoved() {
    _settle?.cancel();
    _settle = Timer(ChartsPanel.settle, () {
      if (mounted) setState(_read);
    });
  }

  /// The charts on screen as the engine has them now, for the view now.
  /// What covers what comes later.
  void _read() {
    final api = widget.api;
    final cam = widget.camera.value;
    final b = cam.visibleBounds;
    final (lat, lon) = (cam.center.latitude, cam.center.longitude);
    final z = cam.zoom.round();
    try {
      _folders = foldersOnScreen(
        api.chartsHere(lat, lon, b.south, b.west, b.north, b.east, z),
      );
      _totals ??= _countCharts();
    } on BridgeError {
      return; // Keep what is shown.
    }
    // The opened folder has left the view: back to the list.
    if (_folder != null && !_folders.containsKey(_folder)) _folder = null;
    final gen = ++_underGen;
    api
        .chartsUnder(lat, lon, b.south, b.west, b.north, b.east, z)
        .then(
          (under) {
            if (mounted && gen == _underGen) setState(() => _under = under);
          },
          onError: (Object e) {
            debugPrint('Could not read what covers what: $e');
          },
        );
  }

  /// A chart belongs to the deepest chart folder that holds it, or else to
  /// the folder it lies in (as the engine has it).
  Map<String, int> _countCharts() {
    final dirs = widget.api.chartDirs()
      ..sort((a, b) => b.length.compareTo(a.length));
    final n = <String, int>{};
    for (final c in widget.api.charts()) {
      if (c.kind == ChartKindDto.basemap) continue;
      var folder = c.path.substring(0, c.path.lastIndexOf('/'));
      for (final d in dirs) {
        if (c.path.startsWith('$d/')) {
          folder = d;
          break;
        }
      }
      n[folder] = (n[folder] ?? 0) + 1;
    }
    return n;
  }

  /// Not on the UI isolate: an overlay pack's switch is saved.
  Future<void> _toggle(String path, bool on) async {
    try {
      await widget.api.setChartOn(path, on);
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  Future<void> _toggleFolder(String folder, bool on) async {
    try {
      await widget.api.setFolderOn(folder, on);
    } on BridgeError {
      // Show what the engine has.
    }
    if (mounted) setState(_read);
  }

  void _open(String? folder) {
    setState(() => _folder = folder);
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  String _nameOf(String folder) =>
      _folders[folder]?.first.folderName ?? widget.api.chartFolderName(folder);

  Widget _folderRow(String folder, List<ChartHereDto> charts) {
    final total = math.max(_totals?[folder] ?? 0, charts.length);
    final on = charts.any((c) => c.state != ChartHereStateDto.off);
    return ChartSwitchRow(
      key: Key('folderRow_$folder'),
      name: charts.first.folderName,
      line: folderLine(charts, total, _under, _nameOf),
      value: on,
      switchKey: Key('folderSwitch_$folder'),
      // On with some hidden: a tap hides them all.
      onChanged: (v) => _toggleFolder(folder, v),
      onOpen: total > 1 ? () => _open(folder) : null,
    );
  }

  /// One folder opened: back with its name, then its charts.
  List<Widget Function(BuildContext)> _folderRows(List<ChartHereDto> charts) {
    final names = <String, int>{};
    for (final c in charts) {
      names[c.info.name] = (names[c.info.name] ?? 0) + 1;
    }
    return [
      (context) => ListTile(
        key: const Key('folderBack'),
        leading: const Icon(Icons.arrow_back, semanticLabel: 'Back'),
        title: Text(charts.first.folderName),
        onTap: () => _open(null),
      ),
      for (final c in charts)
        (context) => ChartSwitchRow(
          key: Key('chartRow_${c.info.path}'),
          name: c.info.name,
          line: chartLine(
            c,
            sharedName: names[c.info.name]! > 1,
            under: _under,
            underName: _nameOf,
          ),
          value: c.state != ChartHereStateDto.off,
          switchKey: Key('chartSwitch_${c.info.path}'),
          onChanged: (on) => _toggle(c.info.path, on),
        ),
    ];
  }

  /// No chart in view: say so, and offer to get some.
  Widget _noCharts(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return Padding(
      key: const Key('noChartsHere'),
      padding: EdgeInsets.all(sizes.gapLarge),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('No charts here', style: theme.textTheme.titleMedium),
          const Text('You see only the world map.'),
          if (widget.onGetCharts != null) ...[
            SizedBox(height: sizes.gap),
            FilledButton(
              key: const Key('getCharts_all'),
              style: FilledButton.styleFrom(
                minimumSize: Size.fromHeight(sizes.button),
                visualDensity: VisualDensity.standard,
                tapTargetSize: MaterialTapTargetSize.padded,
              ),
              onPressed: widget.onGetCharts,
              child: const Text('Get charts'),
            ),
          ],
        ],
      ),
    );
  }

  Widget _allHidden(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final colour = Theme.of(context).extension<DhruvaColors>()!.warning;
    return Padding(
      key: const Key('allHidden'),
      padding: EdgeInsets.all(sizes.gap),
      child: Row(
        children: [
          Icon(Icons.warning_amber, color: colour),
          SizedBox(width: sizes.gapSmall),
          Expanded(
            child: Text(
              allHiddenText,
              style: TextStyle(color: colour, fontWeight: FontWeight.w600),
            ),
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final open = _folder == null ? null : _folders[_folder];
    final List<Widget Function(BuildContext)> rows;
    if (open != null) {
      rows = _folderRows(open);
    } else {
      final list = _folders.entries.toList();
      final allHidden =
          list.isNotEmpty &&
          list.every(
            (e) => e.value.every((c) => c.state == ChartHereStateDto.off),
          );
      rows = [
        if (list.isEmpty) _noCharts,
        if (allHidden) _allHidden,
        for (final e in list) (_) => _folderRow(e.key, e.value),
      ];
    }
    return SafeArea(
      child: ListTileTheme(
        // The theme's row text and colours, at the sheet's row height.
        data: ListTileTheme.of(context).copyWith(minTileHeight: sizes.sheetRow),
        child: CustomScrollView(
          key: const Key('groupSheet'),
          controller: _scroll,
          shrinkWrap: true,
          slivers: [
            SliverList.builder(
              itemCount: rows.length,
              itemBuilder: (context, i) => rows[i](context),
            ),
          ],
        ),
      ),
    );
  }
}
