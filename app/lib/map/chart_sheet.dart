// SPDX-License-Identifier: GPL-3.0-or-later

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/sidebar.dart';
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
    // Not dimmed, as Chart settings: a switch shows on the chart.
    barrierColor: const Color(0x00000000),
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

  /// Switches tapped and not yet saved: path to (on, which tap).
  final _pending = <String, (bool, int)>{};
  int _tap = 0;

  /// The last state each chart had while on, to show it again at once.
  final _onState = <String, ChartHereStateDto>{};

  /// The saves, one after the other, so that the last tap wins.
  Future<void> _saves = Future.value();
  bool _saveFailed = false;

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
      for (final c in _folders.values.expand((f) => f)) {
        if (c.state != ChartHereStateDto.off) _onState[c.info.path] = c.state;
      }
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

  /// The switches and their rows move at once; the save follows (not on the
  /// UI isolate). A failed save puts them back and says so.
  Future<void> _switch(
    Iterable<String> paths,
    bool on,
    Future<void> Function() save,
  ) async {
    final tap = ++_tap;
    setState(() {
      _saveFailed = false;
      for (final p in paths) {
        _pending[p] = (on, tap);
      }
    });
    var failed = false;
    await (_saves = _saves.then((_) async {
      try {
        await save();
      } on BridgeError catch (e) {
        debugPrint('Could not save a chart switch: $e');
        failed = true;
      }
    }));
    if (!mounted) return;
    setState(() {
      _pending.removeWhere((_, v) => v.$2 == tap);
      if (failed) _saveFailed = true;
      _read();
    });
  }

  /// [_folders] as the switches were last tapped.
  Map<String, List<ChartHereDto>> _asTapped() {
    if (_pending.isEmpty) return _folders;
    ChartHereDto tapped(ChartHereDto c) {
      final on = _pending[c.info.path]?.$1;
      if (on == null || on == (c.state != ChartHereStateDto.off)) return c;
      return ChartHereDto(
        info: c.info,
        state: on
            ? _onState[c.info.path] ?? ChartHereStateDto.on_
            : ChartHereStateDto.off,
        folder: c.folder,
        folderName: c.folderName,
        onTop: c.onTop,
        place: c.place,
      );
    }

    return {
      for (final e in _folders.entries) e.key: e.value.map(tapped).toList(),
    };
  }

  void _open(String? folder) {
    setState(() => _folder = folder);
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  String _nameOf(String folder) =>
      _folders[folder]?.first.folderName ?? widget.api.chartFolderName(folder);

  /// The rows' left edge: in the sidebar, the header's.
  double _inset(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return SidebarScope.maybeOf(context) == null
        ? sizes.gap
        : sizes.pagePad + 8;
  }

  Widget _folderRow(
    BuildContext context,
    String folder,
    List<ChartHereDto> charts,
  ) {
    final total = math.max(_totals?[folder] ?? 0, charts.length);
    final on = charts.any((c) => c.state != ChartHereStateDto.off);
    return ChartSwitchRow(
      key: Key('folderRow_$folder'),
      name: charts.first.folderName,
      line: folderLine(charts, total, _under, _nameOf),
      value: on,
      switchKey: Key('folderSwitch_$folder'),
      // On with some hidden: a tap hides them all.
      onChanged: (v) => _switch(
        charts.map((c) => c.info.path),
        v,
        () => widget.api.setFolderOn(folder, v),
      ),
      inset: _inset(context),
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
      // In the sidebar its ‹ goes back here: one arrow only.
      (context) => SidebarScope.maybeOf(context) == null
          ? ListTile(
              key: const Key('folderBack'),
              leading: const Icon(Icons.arrow_back, semanticLabel: 'Back'),
              title: Text(charts.first.folderName),
              onTap: () => _open(null),
            )
          : ListTile(
              key: const Key('folderName'),
              contentPadding: EdgeInsets.symmetric(horizontal: _inset(context)),
              title: Text(charts.first.folderName),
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
          onChanged: (on) => _switch(
            [c.info.path],
            on,
            () => widget.api.setChartOn(c.info.path, on),
          ),
          inset: _inset(context),
        ),
    ];
  }

  /// No chart in view: say so, and offer to get some.
  Widget _noCharts(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return Padding(
      key: const Key('noChartsHere'),
      padding: EdgeInsets.all(sizes.gapLarge).copyWith(
        left: SidebarScope.maybeOf(context) == null ? null : _inset(context),
      ),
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

  Widget _warning(BuildContext context, Key key, String words) {
    final sizes = DhruvaSizes.of(context);
    final colour = Theme.of(context).extension<DhruvaColors>()!.warning;
    return Padding(
      key: key,
      padding: EdgeInsets.all(sizes.gap).copyWith(left: _inset(context)),
      child: Row(
        children: [
          Icon(Icons.warning_amber, color: colour),
          SizedBox(width: sizes.gapSmall),
          Expanded(
            child: Text(
              words,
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
    final folders = _asTapped();
    final open = _folder == null ? null : folders[_folder];
    final List<Widget Function(BuildContext)> rows;
    if (open != null) {
      rows = _folderRows(open);
    } else {
      final list = folders.entries.toList();
      final allHidden =
          list.isNotEmpty &&
          list.every(
            (e) => e.value.every((c) => c.state == ChartHereStateDto.off),
          );
      rows = [
        if (list.isEmpty) _noCharts,
        if (allHidden)
          (c) => _warning(c, const Key('allHidden'), allHiddenText),
        for (final e in list) (c) => _folderRow(c, e.key, e.value),
      ];
    }
    return PopScope(
      // In the sidebar, ‹ and Esc leave an opened folder first.
      canPop: open == null || SidebarScope.maybeOf(context) == null,
      onPopInvokedWithResult: (done, _) {
        if (!done) _open(null);
      },
      child: SafeArea(
        child: ListTileTheme(
          // The theme's row text and colours, at the sheet's row height.
          data: ListTileTheme.of(context)
              .copyWith(minTileHeight: sizes.sheetRow),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Above the list, so it is seen however far it is scrolled.
              if (_saveFailed)
                _warning(
                  context,
                  const Key('saveFailed'),
                  'Could not save. Nothing changed.',
                ),
              Flexible(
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
            ],
          ),
        ),
      ),
    );
  }
}
