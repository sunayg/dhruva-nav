// SPDX-License-Identifier: GPL-3.0-or-later

/// Get charts: one list of the packs over the chart's view, smallest first.
/// Each row says what it is and offers Download, or shows the download.
/// Narrow, a map sits over the list; wide (in the sidebar) the chart is the
/// map and the page draws the pack outlines on it. Nothing here uses the
/// network except "Refresh list", and only when tapped.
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
import 'updates_list.dart';

const offlineLine =
    'No internet. Showing the saved list. Your charts, alarms and routes '
    'work as usual.';

/// The offline line, with the saved list's date when the list has one.
String offlineText(String? listDate) => listDate == null
    ? offlineLine
    : 'No internet. Showing the saved list (from '
          '${formatEdition(listDate)}). Your charts, alarms and routes work '
          'as usual.';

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

enum _More { updates, refresh }

class _GetChartsScreenState extends State<GetChartsScreen> {
  /// Pages that draw outlines on the chart, alive now. When the window
  /// crosses the width cut-off the page is built anew: the old one's
  /// "gone" must not undo the new one's outlines.
  static int _live = 0;

  /// The page is in the sidebar (beside the chart), not a full page.
  bool _side = false;
  bool _counted = false;
  List<PackOutline> _sent = const [];

  /// Regions whose choices are open in place.
  final _open = <String>{};

  /// Used only when no mode was given.
  late final ValueNotifier<ColourModeDto>? _ownMode = widget.mode == null
      ? ValueNotifier(ColourModeDto.day)
      : null;
  ValueListenable<ColourModeDto> get _mode => widget.mode ?? _ownMode!;
  List<SourceDto> _sources = const [];
  List<ChartRegion> _regions = const [];
  List<SourceDto> _unavailable = const [];

  /// Installed packs (source/pack) and their editions.
  final _installed = <String, String?>{};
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
    _ownMode?.dispose();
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
          ..addAll({
            for (final p in installed) '${p.sourceId}/${p.packId}': p.edition,
          });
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

  /// The Download screen of one form of [region]: it checks the size and
  /// room, and asks about mobile data and replacing, as ever.
  Future<void> _openForm(ChartRegion region, ChartForm form) async {
    await openPlace<String>(
      context,
      (_) => DownloadScreen(
        api: widget.api,
        controller: widget.controller,
        network: widget.network,
        region: ChartRegion(
          key: region.key,
          title: region.title,
          forms: [form],
        ),
      ),
    );
    if (mounted) setState(() => _open.remove(region.key));
  }

  /// Download on a row: one source goes to its Download screen; several
  /// open in place to choose one.
  void _download(ChartRegion region) {
    if (region.forms.length == 1) {
      unawaited(_openForm(region, region.forms.first));
    } else {
      setState(() {
        if (!_open.add(region.key)) _open.remove(region.key);
      });
    }
  }

  void _tapMap(List<ChartRegion> here) {
    if (here.isEmpty) return;
    final r = here.first;
    if (_phaseOf(r) == null && _downloadedLine(r) == null) _download(r);
  }

  // ---- The jobs of a region ----

  List<DownloadJobDto> _jobsOf(ChartRegion r) => [
    for (final j in widget.controller.jobs)
      if (r.forms.any(
        (f) => f.source.id == j.sourceId && f.pack.id == j.packId,
      ))
        j,
  ];

  /// The job that is not finished (the row's state), if any.
  DownloadJobDto? _activeOf(ChartRegion r) =>
      _jobsOf(r).where((j) => j.phase != JobPhaseDto.done).firstOrNull;

  JobPhaseDto? _phaseOf(ChartRegion r) => _activeOf(r)?.phase;

  // ---- What is listed ----

  bool _inView(ChartRegion r) {
    final b = r.bbox;
    if (b == null) return false;
    if (_side) {
      final v = widget.view?.value;
      return v == null || boxIntersects(b, v);
    }
    return boxContains(b, _centre);
  }

  /// The regions over the view (or under the cross), smallest first, then
  /// those with no box; a region being downloaded stays whatever the view.
  List<ChartRegion> _listed() {
    final located = <ChartRegion>[];
    final unlocated = <ChartRegion>[];
    for (final r in _regions) {
      if (r.bbox == null) {
        unlocated.add(r);
      } else if (_inView(r) || _activeOf(r) != null) {
        located.add(r);
      }
    }
    int bySize(ChartRegion a, ChartRegion b) => a.bytes.compareTo(b.bytes);
    return [...located..sort(bySize), ...unlocated..sort(bySize)];
  }

  /// Tells the chart what to draw, after the frame.
  void _reportOutlines(List<ChartRegion> listed) {
    final report = widget.onOutlines;
    if (!_side || report == null) return;
    final want = [
      for (final r in listed)
        if (r.bbox != null && _inView(r))
          PackOutline(r.bbox!, downloaded: _downloadedLine(r) != null),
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
    final listed = _listed();
    _reportOutlines(listed);

    // The jobs no listed pack knows (the list is not loaded, or changed):
    // they stay on the page, first.
    final known = {
      for (final r in _regions)
        for (final f in r.forms) f.key,
    };
    final orphans = [
      for (final j in widget.controller.jobs)
        if (!known.contains('${j.sourceId}/${j.packId}')) j,
    ];
    final running = widget.controller.jobs
        .where(
          (j) => switch (j.phase) {
            JobPhaseDto.downloading ||
            JobPhaseDto.unpacking ||
            JobPhaseDto.committing => true,
            _ => false,
          },
        )
        .firstOrNull;
    Widget card(DownloadJobDto j) => JobCard(
      key: ValueKey('card_${j.id}'),
      job: j,
      running: running,
      api: widget.api,
      controller: widget.controller,
      sources: _sources,
      metered: _metered,
      onError: (e) => setState(() => _actionError = e),
      onShowOnChart: widget.onShowOnChart,
    );

    final items = <Widget>[
      for (final j in orphans) card(j),
      if (listed.isEmpty)
        Padding(
          padding: EdgeInsets.symmetric(
            horizontal: sizes.pagePad,
            vertical: sizes.gap,
          ),
          child: Text(
            _side
                ? 'No packs in view. Pan the chart to your waters.'
                : 'No packs here. Pan the map to your waters.',
            key: const Key('noPacksHere'),
            style: theme.textTheme.bodyLarge,
          ),
        ),
      for (final r in listed)
        _RegionTile(
          key: Key('region_${r.key}'),
          region: r,
          downloaded: _downloadedLine(r),
          newer: _newer(r),
          phase: _phaseOf(r),
          hasJob: _jobsOf(r).isNotEmpty,
          open: _open.contains(r.key),
          onFit: () {
            final b = r.bbox;
            if (b != null) widget.onFit?.call(b);
          },
          onDownload: () => _download(r),
          onChoose: (f) => unawaited(_openForm(r, f)),
          jobs: [for (final j in _jobsOf(r)) card(j)],
        ),
      ..._unavailableRows(context),
      if (_refreshNote != null)
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: Text(
            _refreshNote!,
            key: const Key('refreshNote'),
            style: theme.textTheme.bodyMedium,
          ),
        ),
    ];

    final mapHeight = [
      sizes.mapPreviewHeight,
      MediaQuery.sizeOf(context).height * 0.3,
    ].reduce((a, b) => a < b ? a : b);
    final top = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!_side)
          SizedBox(
            key: const Key('packMapBox'),
            height: mapHeight,
            child: PackMap(
              api: widget.api,
              mode: _mode,
              regions: _regions,
              selectedKey: regionsAt(_regions, _centre).firstOrNull?.key,
              initialCentre: _centre,
              onCentre: (c) {
                // The map moves while it builds: tell the list after.
                WidgetsBinding.instance.addPostFrameCallback((_) {
                  if (mounted && c != _centre) setState(() => _centre = c);
                });
              },
              onTapRegions: _tapMap,
            ),
          ),
        if (_offline)
          Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
            child: Notice(
              key: const Key('offlineNotice'),
              child: Text(
                offlineText(
                  _sources.map((s) => s.listDate).nonNulls.firstOrNull,
                ),
              ),
            ),
          ),
        if (_actionError != null)
          Padding(
            padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
            child: Notice(
              key: const Key('actionError'),
              child: Text(_actionError!),
            ),
          ),
      ],
    );

    return DhruvaPage(
      api: widget.api,
      title: 'Get charts',
      actions: [_moreMenu(sizes)],
      child: TopThenList(
        key: const Key('regionList'),
        top: top,
        itemCount: items.length,
        itemBuilder: (_, i) => items[i],
        separatorBuilder: (_, _) => const SizedBox.shrink(),
      ),
    );
  }

  /// The page's ⋯: Check for updates (with packs downloaded) and Refresh
  /// list.
  Widget _moreMenu(DhruvaSizes sizes) => SizedBox(
    width: sizes.button,
    height: sizes.button,
    child: PopupMenuButton<_More>(
      key: const Key('moreButton'),
      tooltip: 'More',
      padding: EdgeInsets.zero,
      icon: const Icon(Icons.more_horiz),
      onSelected: (a) {
        switch (a) {
          case _More.updates:
            unawaited(
              openUpdates(
                context,
                api: widget.api,
                downloads: widget.controller,
                network: widget.network,
              ),
            );
          case _More.refresh:
            unawaited(_refresh());
        }
      },
      itemBuilder: (_) => [
        if (_installed.isNotEmpty)
          PopupMenuItem<_More>(
            key: const Key('openUpdatesButton'),
            value: _More.updates,
            height: sizes.button,
            child: const Text('Check for updates'),
          ),
        PopupMenuItem<_More>(
          key: const Key('refreshListButton'),
          value: _More.refresh,
          enabled: !_refreshing,
          height: sizes.button,
          child: const Text('Refresh list'),
        ),
      ],
    ),
  );

  // ---- List ----

  /// The last "Check for updates" found a newer file for this region.
  bool _newer(ChartRegion r) =>
      r.forms.any((f) => widget.controller.newerOnServer.contains(f.key));

  /// "Downloaded · edition", "Downloaded · newer on server", or null when
  /// no form of the region is installed.
  String? _downloadedLine(ChartRegion r) {
    final form = r.forms.where((f) => _installed.containsKey(f.key));
    if (form.isEmpty) return null;
    if (_newer(r)) return 'Downloaded · newer on server';
    final edition = _installed[form.first.key];
    return edition == null ? 'Downloaded' : 'Downloaded · $edition';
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

/// One pack of the list: its name (a tap fits the chart to it), labels,
/// size, and Download, or what the download is doing; its choices when
/// opened in place, and its jobs under it.
class _RegionTile extends StatelessWidget {
  const _RegionTile({
    super.key,
    required this.region,
    required this.downloaded,
    required this.phase,
    required this.hasJob,
    required this.open,
    required this.onFit,
    required this.onDownload,
    required this.onChoose,
    required this.jobs,
    this.newer = false,
  });

  final ChartRegion region;

  /// "Downloaded · …" when a form is installed; null otherwise.
  final String? downloaded;

  /// The server has a newer file: the line is drawn as a caution.
  final bool newer;

  /// The phase of the job that is not finished, if there is one.
  final JobPhaseDto? phase;

  /// A job (finished or not) is shown under the row.
  final bool hasJob;
  final bool open;
  final VoidCallback onFit;
  final VoidCallback onDownload;
  final ValueChanged<ChartForm> onChoose;
  final List<Widget> jobs;

  /// What the right side says in place of Download, or null.
  String? get _status {
    final p = phase;
    if (p != null) {
      return switch (p) {
        JobPhaseDto.queued => 'Waiting',
        JobPhaseDto.downloading ||
        JobPhaseDto.unpacking ||
        JobPhaseDto.committing => 'Downloading',
        JobPhaseDto.paused => 'Paused',
        JobPhaseDto.failed => 'Failed',
        JobPhaseDto.done => 'Downloaded',
      };
    }
    if (downloaded != null || hasJob) return 'Downloaded';
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final s = region.source;
    final edition = region.edition;
    // A pack with a kind ("state pack") says that in place of its edition.
    final packKind = region.forms.first.pack.kind;
    final status = downloaded ?? packKind ?? edition;
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    final word = _status;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ConstrainedBox(
          constraints: BoxConstraints(minHeight: sizes.tile),
          child: Padding(
            padding: EdgeInsets.symmetric(
              horizontal: sizes.pagePad,
              vertical: sizes.rowPadV,
            ),
            child: Row(
              children: [
                Expanded(
                  child: InkWell(
                    key: Key('rowName_${region.key}'),
                    onTap: onFit,
                    child: ConstrainedBox(
                      constraints: BoxConstraints(minHeight: sizes.tile),
                      child: Column(
                        mainAxisAlignment: MainAxisAlignment.center,
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            region.title,
                            style: theme.textTheme.titleMedium,
                          ),
                          Wrap(
                            spacing: sizes.gapSmall,
                            runSpacing: sizes.shortGap,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              ChartChip(
                                {
                                  for (final f in region.forms)
                                    _formatName(f.source.format),
                                }.join(' · '),
                              ),
                              if (s.planningOnly)
                                const ChartChip('Planning only', caution: true),
                              if (status != null)
                                Text(
                                  status,
                                  style: newer
                                      ? theme.textTheme.bodyMedium?.copyWith(
                                          color: warning,
                                          fontWeight: FontWeight.w600,
                                        )
                                      : theme.textTheme.bodyMedium,
                                ),
                              Text(
                                formatBytes(region.bytes.toInt()),
                                style: theme.textTheme.titleSmall,
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
                SizedBox(width: sizes.gap),
                if (word != null)
                  Text(
                    word,
                    key: Key('rowStatus_${region.key}'),
                    style: theme.textTheme.titleMedium?.copyWith(
                      color: phase == JobPhaseDto.failed ? warning : null,
                    ),
                  )
                else
                  downloadButton(
                    context,
                    key: Key('downloadRegion_${region.key}'),
                    label: 'Download',
                    filled: !open,
                    onPressed: onDownload,
                  ),
              ],
            ),
          ),
        ),
        if (open && word == null)
          for (final f in region.forms)
            Padding(
              key: Key('choice_${f.key}'),
              padding: EdgeInsets.fromLTRB(
                sizes.pagePad * 2,
                sizes.gapSmall,
                sizes.pagePad,
                sizes.gapSmall,
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(f.label, style: theme.textTheme.titleSmall),
                        Text(
                          formatBytes(f.pack.bytes.toInt()),
                          style: theme.textTheme.bodyMedium,
                        ),
                      ],
                    ),
                  ),
                  SizedBox(width: sizes.gap),
                  downloadButton(
                    context,
                    key: Key('downloadForm_${f.key}'),
                    label: 'Download',
                    onPressed: () => onChoose(f),
                  ),
                ],
              ),
            ),
        ...jobs,
      ],
    );
  }
}
