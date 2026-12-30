// SPDX-License-Identifier: GPL-3.0-or-later

/// Get charts: the packs under the cross (beside the chart, at its middle),
/// smallest area first, or found by name. A row opens its Download page.
/// Narrow, a map sits over the list; wide (in the sidebar) the chart is the
/// map and the page draws the pack outlines on it. Nothing here uses the
/// network except "Refresh", and only when tapped.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart' show LatLngBounds;
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'download_screen.dart';
import 'download_widgets.dart';
import 'downloads_controller.dart';
import 'downloads_list.dart';
import 'network_state.dart';
import 'pack_map.dart';

const offlineLine =
    'No internet. This is the saved list. Your charts and alarms work as '
    'usual.';

/// A pack's box on the chart while Get charts is open beside it: dashed
/// when nothing of it is downloaded, solid when it is.
@immutable
class PackOutline {
  const PackOutline(this.box, {required this.downloaded});

  final PackBoxDto box;
  final bool downloaded;

  @override
  bool operator ==(Object other) =>
      other is PackOutline &&
      other.downloaded == downloaded &&
      other.box.westDeg == box.westDeg &&
      other.box.southDeg == box.southDeg &&
      other.box.eastDeg == box.eastDeg &&
      other.box.northDeg == box.northDeg;

  @override
  int get hashCode => Object.hash(
    downloaded,
    box.westDeg,
    box.southDeg,
    box.eastDeg,
    box.northDeg,
  );
}

/// What Get charts and the chart tell each other when the page is beside
/// the chart: the chart's view (once it has been still), the outlines to
/// draw, and "fit the chart to this box".
class ChartLink {
  const ChartLink({
    required this.view,
    required this.onOutlines,
    required this.onFit,
  });

  final ValueListenable<LatLngBounds> view;
  final ValueChanged<List<PackOutline>> onOutlines;
  final ValueChanged<PackBoxDto> onFit;
}

/// Open Get charts over the current page.
Future<void> openGetCharts(
  BuildContext context, {
  required EngineApi api,
  required DownloadsController downloads,
  required NetworkState network,
  ValueListenable<ColourModeDto>? mode,
  LatLng? centre,
  void Function(PackBoxDto area)? onShowOnChart,
  ChartLink? chart,
}) => openPlace<void>(
  context,
  (_) => GetChartsScreen(
    api: api,
    controller: downloads,
    network: network,
    mode: mode,
    centre: centre,
    onShowOnChart: onShowOnChart,
    view: chart?.view,
    onOutlines: chart?.onOutlines,
    onFit: chart?.onFit,
  ),
);

class GetChartsScreen extends StatefulWidget {
  const GetChartsScreen({
    super.key,
    required this.api,
    required this.controller,
    required this.network,
    this.mode,
    this.centre,
    this.onShowOnChart,
    this.view,
    this.onOutlines,
    this.onFit,
  });

  final EngineApi api;
  final DownloadsController controller;
  final NetworkState network;

  /// The colour mode, for the base map; Day when null.
  final ValueListenable<ColourModeDto>? mode;

  /// Where the map opens (the chart's centre); the Atlantic when null.
  final LatLng? centre;

  /// Move the chart to a pack's area ("Show on chart" of a finished
  /// download). The chart screen closes the pages above it.
  final void Function(PackBoxDto area)? onShowOnChart;

  /// In the sidebar: what the chart shows now (after it has been still),
  /// the outlines to draw on the chart (empty when the page goes) and
  /// "fit the chart to this box" (the page stays open).
  final ValueListenable<LatLngBounds>? view;
  final ValueChanged<List<PackOutline>>? onOutlines;
  final ValueChanged<PackBoxDto>? onFit;

  @override
  State<GetChartsScreen> createState() => _GetChartsScreenState();
}

class _GetChartsScreenState extends State<GetChartsScreen> {
  /// Pages that draw outlines on the chart, alive now. When the window
  /// crosses the width cut-off the page is built anew: the old one's
  /// "gone" must not undo the new one's outlines.
  static int _live = 0;

  /// The page is in the sidebar (beside the chart), not a full page.
  bool _side = false;
  bool _counted = false;
  List<PackOutline> _sent = const [];

  /// Used only when no mode was given.
  late final ValueNotifier<ColourModeDto>? _ownMode = widget.mode == null
      ? ValueNotifier(ColourModeDto.day)
      : null;
  ValueListenable<ColourModeDto> get _mode => widget.mode ?? _ownMode!;
  List<SourceDto> _sources = const [];
  List<ChartRegion> _regions = const [];
  List<SourceDto> _unavailable = const [];

  /// Installed packs (source/pack).
  final _installed = <String>{};
  final _search = TextEditingController();
  late LatLng _centre = widget.centre ?? const LatLng(30, -30);
  bool _offline = false;
  bool _refreshing = false;
  String? _refreshNote;
  String? _actionError;
  bool _metered = false;
  StreamSubscription<bool>? _netSub;

  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_changed);
    widget.view?.addListener(_viewMoved);
    unawaited(widget.controller.load());
    unawaited(_loadLocal());
    unawaited(_readNetwork());
    // A pack removed on its page leaves "On device" here too.
    _events = widget.api.events().listen((e) {
      if (e.kind == EngineEventKind.chartsChanged && mounted) {
        unawaited(_loadLocal());
      }
    }, onError: (Object _) {});
    _netSub = widget.network.meteredChanges.listen((m) {
      if (mounted) setState(() => _metered = m);
    });
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _side = SidebarScope.maybeOf(context) != null;
    if (_side && widget.onOutlines != null && !_counted) {
      _counted = true;
      _live++;
    }
  }

  @override
  void didUpdateWidget(GetChartsScreen old) {
    super.didUpdateWidget(old);
    if (old.view != widget.view) {
      old.view?.removeListener(_viewMoved);
      widget.view?.addListener(_viewMoved);
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_changed);
    widget.view?.removeListener(_viewMoved);
    unawaited(_netSub?.cancel());
    unawaited(_events?.cancel());
    _ownMode?.dispose();
    _search.dispose();
    if (_counted) {
      _live--;
      final report = widget.onOutlines;
      if (report != null && _sent.isNotEmpty) {
        // After this frame, and only if no newer page took over.
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (_live == 0) report(const []);
        });
      }
    }
    super.dispose();
  }

  void _viewMoved() {
    if (mounted) setState(() {});
  }

  /// Jobs seen done, so a finished download reads the packs again once.
  final _doneSeen = <String>{};
  StreamSubscription<EngineEventDto>? _events;

  void _changed() {
    if (!mounted) return;
    setState(() {});
    // A download finished: the list's "Downloaded" marks and the updates
    // entry follow. A local read only.
    final done = [
      for (final j in widget.controller.jobs)
        if (j.phase == JobPhaseDto.done && _doneSeen.add(j.id)) j,
    ];
    if (done.isNotEmpty) unawaited(_loadLocal());
  }

  Future<void> _readNetwork() async {
    final m = await widget.network.metered();
    if (mounted) setState(() => _metered = m);
  }

  /// The saved list and the installed packs: engine only, no network.
  Future<void> _loadLocal() async {
    try {
      final sources = await widget.api.chartSources();
      final installed = await widget.api.installedPacks();
      if (!mounted) return;
      final r = regionsOf(sources);
      setState(() {
        _sources = sources;
        _regions = r.regions;
        _unavailable = r.unavailable;
        _installed
          ..clear()
          ..addAll([for (final p in installed) '${p.sourceId}/${p.packId}']);
      });
    } on BridgeError catch (e) {
      if (mounted) setState(() => _actionError = errorText(e));
    }
  }

  Future<void> _refresh() async {
    setState(() {
      _refreshing = true;
      _refreshNote = null;
      _actionError = null;
    });
    try {
      final newer = await widget.api.refreshChartSources();
      if (!mounted) return;
      _offline = false;
      _refreshNote = newer ? 'The list is up to date now.' : 'No newer list.';
      await _loadLocal();
    } on BridgeError catch (e) {
      if (!mounted) return;
      setState(() {
        if (e.kind == BridgeErrorKind.noInternet) {
          _offline = true;
        } else {
          _actionError = errorText(e);
        }
      });
    } finally {
      if (mounted) setState(() => _refreshing = false);
    }
  }

  /// The region's page: what it is, Download, and then the job.
  Future<void> _openRegion(ChartRegion region) async {
    await openDownloadPage(
      context,
      api: widget.api,
      downloads: widget.controller,
      network: widget.network,
      region: region,
      mode: _mode,
      onShowOnChart: widget.onShowOnChart,
    );
    // The page may have removed the pack.
    if (mounted) await _loadLocal();
  }

  /// A row: beside the chart it also fits the chart to the pack.
  void _tapRow(ChartRegion region) {
    final box = region.bbox;
    if (_side && box != null) widget.onFit?.call(box);
    unawaited(_openRegion(region));
  }

  // ---- What is listed ----

  /// Where "here" is: under the cross, or at the middle of the chart.
  LatLng get _here {
    final view = _side ? widget.view?.value : null;
    if (view == null) return _centre;
    // The bounds' own middle: west and east are cut at 180°.
    return LatLng((view.north + view.south) / 2, view.longitudeCenter);
  }

  /// The job of [r] that has something left to do, if any.
  DownloadJobDto? _activeOf(ChartRegion r) => widget.controller.jobs
      .where((j) => j.phase != JobPhaseDto.done && regionOfJob([r], j) != null)
      .firstOrNull;

  bool _onDevice(ChartRegion r) =>
      r.forms.any((f) => _installed.contains(f.key));

  /// Tells the chart what to draw, after the frame: the packs over its view,
  /// or those the search found.
  void _reportOutlines(List<ChartRegion>? found) {
    final report = widget.onOutlines;
    if (!_side || report == null) return;
    final view = widget.view?.value;
    final want = [
      for (final r in found ?? _regions)
        if (r.bbox != null &&
            (found != null || view == null || boxIntersects(r.bbox!, view)))
          PackOutline(r.bbox!, downloaded: _onDevice(r)),
    ];
    if (listEquals(want, _sent)) return;
    _sent = want;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && listEquals(_sent, want)) report(want);
    });
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final query = _search.text.trim();
    final found = query.isEmpty ? null : searchRegions(_regions, query);
    _reportOutlines(found);

    final here = regionsAt(_regions, _here);
    final near = [
      for (final r in here)
        if (r.areaSqDeg < biggerAreaSqDeg) r,
    ];
    final bigger = [
      for (final r in here)
        if (r.areaSqDeg >= biggerAreaSqDeg) r,
    ];
    final world = [
      for (final r in _regions)
        if (r.bbox == null) r,
    ];
    final rows = found ?? [...near, ...bigger, ...world];
    // Downloads with no row on this page stay reachable, first: a pack the
    // list no longer has, or one that is away from here.
    final loose = [
      for (final j in widget.controller.jobs)
        if (regionOfJob(rows, j) == null &&
            (j.phase != JobPhaseDto.done || regionOfJob(_regions, j) == null))
          j,
    ];

    Widget pad(Widget w) => Padding(
      padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
      child: w,
    );
    Widget words(Key key, String text) => Padding(
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gap,
      ),
      child: Text(text, key: key, style: theme.textTheme.bodyLarge),
    );
    Widget heading(String text) => Padding(
      padding: EdgeInsets.fromLTRB(sizes.pagePad, sizes.gap, sizes.pagePad, 0),
      child: Text(
        text,
        style: theme.textTheme.titleSmall?.copyWith(
          fontWeight: FontWeight.w800,
        ),
      ),
    );
    Widget row(ChartRegion r) {
      final job = _activeOf(r);
      return _RegionTile(
        key: Key('region_${r.key}'),
        region: r,
        onDevice: _onDevice(r),
        job: job,
        metered: _metered,
        onTap: () => _tapRow(r),
      );
    }

    List<Widget> section(String title, List<ChartRegion> list) => [
      if (list.isNotEmpty) ...[heading(title), for (final r in list) row(r)],
    ];

    final items = <Widget>[
      for (final j in loose)
        JobCard(
          key: ValueKey('card_${j.id}'),
          job: j,
          controller: widget.controller,
          metered: _metered,
          onTap: () => unawaited(
            openJobPage(
              context,
              api: widget.api,
              downloads: widget.controller,
              network: widget.network,
              job: j,
              mode: _mode,
              onShowOnChart: widget.onShowOnChart,
            ),
          ),
        ),
      if (_offline)
        pad(const Notice(key: Key('offlineNotice'), child: Text(offlineLine))),
      if (_actionError != null)
        pad(Notice(key: const Key('actionError'), child: Text(_actionError!))),
      if (found != null) ...[
        if (found.isEmpty)
          words(
            const Key('nothingFound'),
            'Nothing named “$query”. Try a sea, a coast or a state.',
          )
        else
          ...section(
            '${found.length} ${found.length == 1 ? 'area' : 'areas'}',
            found,
          ),
      ] else ...[
        if (here.isEmpty)
          words(
            const Key('noPacksHere'),
            'No downloads for this spot. Drag the ${_side ? 'chart' : 'map'}, '
            'or use Add files for charts you have.',
          ),
        ...section(_side ? 'At the middle of the chart' : 'At the cross', near),
        ...section('Bigger areas', bigger),
        ...section('Whole world', world),
      ],
      _foot(context),
      if (_refreshNote != null)
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: Text(
            _refreshNote!,
            key: const Key('refreshNote'),
            style: theme.textTheme.bodyMedium,
          ),
        ),
      ..._unavailableRows(context),
    ];

    final mapHeight = [
      sizes.mapPreviewHeight,
      MediaQuery.sizeOf(context).height * 0.3,
    ].reduce((a, b) => a < b ? a : b);
    final top = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: EdgeInsets.fromLTRB(
            sizes.pagePad,
            sizes.gapSmall,
            sizes.pagePad,
            sizes.gapSmall,
          ),
          child: TextField(
            key: const Key('searchPlace'),
            controller: _search,
            onChanged: (_) => setState(() {}),
            textInputAction: TextInputAction.search,
            decoration: InputDecoration(
              hintText: 'Search a place',
              prefixIcon: const Icon(Icons.search),
              border: OutlineInputBorder(
                borderRadius: BorderRadius.circular(sizes.noticeRadius),
              ),
              constraints: BoxConstraints(minHeight: sizes.button),
            ),
          ),
        ),
        // A search is over all places, so the map would only be in the way.
        if (!_side && found == null)
          SizedBox(
            key: const Key('packMapBox'),
            height: mapHeight,
            child: PackMap(
              api: widget.api,
              mode: _mode,
              regions: _regions,
              selectedKey: here.firstOrNull?.key,
              initialCentre: _centre,
              onCentre: (c) {
                // The map moves while it builds: tell the list after.
                WidgetsBinding.instance.addPostFrameCallback((_) {
                  if (mounted && c != _centre) setState(() => _centre = c);
                });
              },
              onTapRegions: (under) {
                if (under.isNotEmpty) unawaited(_openRegion(under.first));
              },
            ),
          ),
      ],
    );

    return DhruvaPage(
      api: widget.api,
      title: 'Get charts',
      child: TopThenList(
        key: const Key('regionList'),
        top: top,
        itemCount: items.length,
        itemBuilder: (_, i) => items[i],
        separatorBuilder: (_, _) => const SizedBox.shrink(),
      ),
    );
  }

  /// The list's date and "Refresh".
  Widget _foot(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final date = _sources.map((s) => s.listDate).nonNulls.firstOrNull;
    return Padding(
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gap,
      ),
      child: Row(
        children: [
          Expanded(
            child: date == null
                ? const SizedBox.shrink()
                : Text(
                    'List from ${formatEdition(date)}',
                    key: const Key('listDate'),
                    style: theme.textTheme.bodyMedium,
                  ),
          ),
          TextButton(
            key: const Key('refreshListButton'),
            style: TextButton.styleFrom(
              minimumSize: Size(sizes.button, sizes.button),
            ),
            onPressed: _refreshing ? null : _refresh,
            child: const Text('Refresh'),
          ),
        ],
      ),
    );
  }

  /// Sources that need a newer Dhruva, last.
  List<Widget> _unavailableRows(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    return [
      for (final s in _unavailable)
        Padding(
          key: Key('unavailable_${s.id}'),
          padding: EdgeInsets.symmetric(
            horizontal: sizes.pagePad,
            vertical: sizes.gapSmall,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                s.name,
                style: theme.textTheme.titleSmall?.copyWith(
                  color: theme.disabledColor,
                ),
              ),
              Text(
                'Needs a newer Dhruva',
                style: theme.textTheme.titleMedium?.copyWith(
                  color: theme.disabledColor,
                ),
              ),
              Text(
                '${_formatName(s.format)} · ${s.licence}',
                style: theme.textTheme.bodyMedium?.copyWith(
                  color: theme.disabledColor,
                ),
              ),
            ],
          ),
        ),
    ];
  }
}

String _formatName(SourceFormatDto f) => switch (f) {
  SourceFormatDto.kap => 'KAP',
  SourceFormatDto.mbtiles => 'MBTiles',
  SourceFormatDto.s57 => 'S-57',
  SourceFormatDto.shapefile => 'Shapefile',
  SourceFormatDto.pmtiles => 'PMTiles',
};

/// One pack of the list: its name and who makes it, then its size, that it
/// is on the device, or what its download is doing. A tap opens its page.
class _RegionTile extends StatelessWidget {
  const _RegionTile({
    super.key,
    required this.region,
    required this.onDevice,
    required this.job,
    required this.metered,
    required this.onTap,
  });

  final ChartRegion region;
  final bool onDevice;

  /// The download with something left to do, if any.
  final DownloadJobDto? job;
  final bool metered;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final source = region.source;
    final j = job;
    final status = j != null
        ? _short(j)
        : onDevice
        ? 'On device'
        : null;
    return InkWell(
      key: Key('rowName_${region.key}'),
      onTap: onTap,
      child: ConstrainedBox(
        constraints: BoxConstraints(minHeight: sizes.tile),
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: sizes.pagePad,
            vertical: sizes.rowPadV,
          ),
          child: Row(
            children: [
              Expanded(
                flex: 3,
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(region.title, style: theme.textTheme.titleMedium),
                    Text(
                      source.planningOnly
                          ? '${sourceLine(source)} · for planning only'
                          : sourceLine(source),
                      style: theme.textTheme.bodyMedium,
                    ),
                  ],
                ),
              ),
              SizedBox(width: sizes.gap),
              Flexible(
                flex: 2,
                child: status == null
                    ? Text(
                        formatBytes(region.bytes.toInt()),
                        textAlign: TextAlign.end,
                        style: theme.textTheme.bodyMedium,
                      )
                    : Text(
                        status,
                        key: Key('rowStatus_${region.key}'),
                        textAlign: TextAlign.end,
                        style: theme.textTheme.bodyMedium?.copyWith(
                          color: j != null && jobInTrouble(j) ? warning : null,
                        ),
                      ),
              ),
              if (j == null && onDevice)
                Icon(Icons.check, size: sizes.icon)
              else
                Icon(Icons.chevron_right, size: sizes.icon),
            ],
          ),
        ),
      ),
    );
  }

  /// The job in a few words.
  String _short(DownloadJobDto j) {
    final percent = j.totalBytes == BigInt.zero
        ? 0
        : (j.doneBytes * BigInt.from(100) ~/ j.totalBytes).toInt();
    return switch (j.phase) {
      JobPhaseDto.queued => 'Waiting',
      JobPhaseDto.downloading => bytesOf(
        j.doneBytes.toInt(),
        j.totalBytes.toInt(),
      ),
      JobPhaseDto.unpacking => 'Unpacking',
      JobPhaseDto.committing => 'Checking',
      JobPhaseDto.paused =>
        j.pauseWhy == PauseWhyDto.noRoom
            ? 'Not enough space'
            : j.pauseWhy == PauseWhyDto.metered ||
                  waitsForWifi(j, metered: metered)
            ? 'Waiting for Wi-Fi'
            : 'Paused at $percent%',
      JobPhaseDto.failed => 'Failed',
      JobPhaseDto.done => 'On device',
    };
  }
}
