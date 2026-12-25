// SPDX-License-Identifier: GPL-3.0-or-later

/// Get charts: pick a region on the map or in the list, then open its
/// Download screen. The third tab shows the downloads. Nothing here uses
/// the network except "Refresh list", and only when tapped.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../mob/mob_scope.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'download_screen.dart';
import 'download_widgets.dart';
import '../widgets/segments.dart';
import 'downloads_list.dart';
import 'downloads_controller.dart';
import 'network_state.dart';
import 'pack_map.dart';
import 'updates_list.dart';

enum GetChartsTab { map, list, downloads }

const offlineLine =
    'No internet. Showing the saved list. Your charts, alarms and routes '
    'work as usual.';

/// The offline line, with the saved list's date when the list has one.
String offlineText(String? listDate) => listDate == null
    ? offlineLine
    : 'No internet. Showing the saved list (from '
          '${formatEdition(listDate)}). Your charts, alarms and routes work '
          'as usual.';

/// Open Get charts over the current page.
Future<void> openGetCharts(
  BuildContext context, {
  required EngineApi api,
  required DownloadsController downloads,
  required NetworkState network,
  ValueListenable<ColourModeDto>? mode,
  LatLng? centre,
  void Function(PackBoxDto area)? onShowOnChart,
}) => Navigator.of(context).push(
  MaterialPageRoute<void>(
    builder: (_) => GetChartsScreen(
      api: api,
      controller: downloads,
      network: network,
      mode: mode,
      centre: centre,
      onShowOnChart: onShowOnChart,
    ),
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
    this.initialTab = GetChartsTab.map,
    this.onShowOnChart,
  });

  final EngineApi api;
  final DownloadsController controller;
  final NetworkState network;

  /// The colour mode, for the base map; Day when null.
  final ValueListenable<ColourModeDto>? mode;

  /// Where the map opens (the chart's centre); the Atlantic when null.
  final LatLng? centre;
  final GetChartsTab initialTab;

  /// Move the chart to a pack's area ("Show on chart" of a finished
  /// download). The chart screen closes the pages above it.
  final void Function(PackBoxDto area)? onShowOnChart;

  @override
  State<GetChartsScreen> createState() => _GetChartsScreenState();
}

class _GetChartsScreenState extends State<GetChartsScreen> {
  late GetChartsTab _tab = widget.initialTab;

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
    unawaited(widget.controller.load());
    unawaited(_loadLocal());
    unawaited(_readNetwork());
    _netSub = widget.network.meteredChanges.listen((m) {
      if (mounted) setState(() => _metered = m);
    });
  }

  @override
  void dispose() {
    widget.controller.removeListener(_changed);
    unawaited(_netSub?.cancel());
    _ownMode?.dispose();
    super.dispose();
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

  Future<void> _open(ChartRegion region) async {
    final started = await Navigator.of(context).push<String>(
      MaterialPageRoute<String>(
        builder: (_) => DownloadScreen(
          api: widget.api,
          controller: widget.controller,
          network: widget.network,
          region: region,
        ),
      ),
    );
    if (started != null && mounted) {
      setState(() => _tab = GetChartsTab.downloads);
    }
  }

  void _openFirst(List<ChartRegion> here) {
    if (here.isNotEmpty) unawaited(_open(here.first));
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final n = widget.controller.activeCount;
    // Refresh list always; on the List tab with packs installed, Check for
    // updates too (design §1). In the header when both fit beside the
    // title, else on a line of their own under it, wrapping if need be.
    final updates = _tab == GetChartsTab.list && _installed.isNotEmpty;
    Widget textButton(Key key, String label, VoidCallback? onPressed) =>
        TextButton(
          key: key,
          style: TextButton.styleFrom(
            minimumSize: Size(sizes.buttonMinWidth, sizes.button),
            padding: EdgeInsets.symmetric(horizontal: sizes.textButtonPadH),
          ),
          onPressed: onPressed,
          child: Text(label),
        );
    final buttons = [
      if (updates)
        textButton(
          const Key('openUpdatesButton'),
          'Check for updates',
          () => openUpdates(
            context,
            api: widget.api,
            downloads: widget.controller,
            network: widget.network,
          ),
        ),
      textButton(
        const Key('refreshListButton'),
        'Refresh list',
        _refreshing ? null : _refresh,
      ),
    ];
    final fits =
        !updates ||
        _headerFits(context, sizes, const [
          'Check for updates',
          'Refresh list',
        ]);
    return DhruvaPage(
      api: widget.api,
      title: 'Get charts',
      actions: fits ? buttons : const [],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (!fits)
            Padding(
              padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
              child: Wrap(
                key: const Key('headerButtons'),
                alignment: WrapAlignment.end,
                spacing: sizes.gapSmall,
                runSpacing: sizes.shortGap,
                children: buttons,
              ),
            ),
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: sizes.pagePad,
              vertical: sizes.gapSmall,
            ),
            child: Segments<GetChartsTab>(
              value: _tab,
              onChanged: (t) => setState(() => _tab = t),
              choices: [
                (GetChartsTab.map, 'tabMap', 'Map'),
                (GetChartsTab.list, 'tabList', 'List'),
                (
                  GetChartsTab.downloads,
                  'tabDownloads',
                  n > 0 ? 'Downloads ($n)' : 'Downloads',
                ),
              ],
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
          Expanded(
            child: switch (_tab) {
              GetChartsTab.map => _mapTab(context),
              GetChartsTab.list => _listTab(context),
              GetChartsTab.downloads => _downloadsTab(context),
            },
          ),
        ],
      ),
    );
  }

  // ---- Map ----

  Widget _mapTab(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final here = regionsAt(_regions, _centre);
    return LayoutBuilder(
      builder: (context, box) {
        final height = box.maxHeight * 0.5 < sizes.mapPreviewHeight
            ? box.maxHeight * 0.5
            : sizes.mapPreviewHeight;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              key: const Key('packMapBox'),
              height: height,
              child: PackMap(
                api: widget.api,
                mode: _mode,
                regions: _regions,
                selectedKey: here.isEmpty ? null : here.first.key,
                initialCentre: _centre,
                onCentre: (c) {
                  // The map moves while it builds: tell the list after.
                  WidgetsBinding.instance.addPostFrameCallback((_) {
                    if (mounted && c != _centre) setState(() => _centre = c);
                  });
                },
                onTapRegions: _openFirst,
              ),
            ),
            Padding(
              padding: EdgeInsets.fromLTRB(
                sizes.pagePad,
                sizes.gap,
                sizes.pagePad,
                sizes.gapSmall,
              ),
              child: Text(
                'Packs here · smallest first',
                style: theme.textTheme.titleSmall,
              ),
            ),
            Expanded(
              child: here.isEmpty
                  ? Padding(
                      padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
                      child: Text(
                        'No packs here. Pan the map to your waters.',
                        key: const Key('noPacksHere'),
                        style: theme.textTheme.bodyLarge,
                      ),
                    )
                  : ListView(
                      children: [
                        for (final r in here)
                          _RegionRow(
                            key: Key('here_${r.key}'),
                            region: r,
                            downloaded: _downloadedLine(r),
                            newer: _newer(r),
                            chips: true,
                            onTap: () => _open(r),
                          ),
                      ],
                    ),
            ),
          ],
        );
      },
    );
  }

  /// Whether text buttons with [labels] fit in the page header beside
  /// the back button, the title and the MOB button, at this text size.
  /// Measured from the real text; generous, so a near miss goes to the
  /// line below rather than squeezing the title.
  static bool _headerFits(
    BuildContext context,
    DhruvaSizes sizes,
    List<String> labels,
  ) {
    final theme = Theme.of(context);
    final scaler = MediaQuery.textScalerOf(context);
    double textWidth(String text, TextStyle? style) {
      final p = TextPainter(
        text: TextSpan(text: text, style: style),
        textDirection: TextDirection.ltr,
        textScaler: scaler,
        maxLines: 1,
      )..layout();
      final w = p.width;
      p.dispose();
      return w;
    }

    final media = MediaQuery.of(context);
    final room = media.size.width - media.padding.left - media.padding.right;
    // As [DhruvaPage] lays out its header: side padding, Back and its
    // gap, then the MOB button (when there is one), plus a margin.
    final mob = MobScope.maybeOf(context) == null ? 0.0 : sizes.mobButton;
    final fixed =
        2 * sizes.pageHeaderPad +
        sizes.button +
        sizes.pageHeaderPad +
        mob +
        sizes.gap;
    final title = textWidth('Get charts', sizes.pageTitle(theme.textTheme));
    var buttons = 0.0;
    for (final l in labels) {
      final w =
          textWidth(l, theme.textTheme.labelLarge) + 2 * sizes.textButtonPadH;
      buttons += w < sizes.buttonMinWidth ? sizes.buttonMinWidth : w;
    }
    return fixed + title + buttons <= room;
  }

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

  Widget _listTab(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final sections = <Widget>[];
    // One section per source; a region found in two sources is in the
    // first one only.
    final bySource = <String, List<ChartRegion>>{};
    for (final r in _regions) {
      (bySource[r.source.id] ??= []).add(r);
    }
    final sources = <SourceDto>[];
    for (final r in _regions) {
      if (!sources.any((s) => s.id == r.source.id)) sources.add(r.source);
    }
    for (final s in sources) {
      final rows = [
        ...bySource[s.id]!,
      ]..sort((a, b) => a.title.toLowerCase().compareTo(b.title.toLowerCase()));
      final host = Uri.tryParse(s.home)?.host ?? '';
      sections.add(
        Padding(
          key: Key('section_${s.id}'),
          padding: EdgeInsets.fromLTRB(
            sizes.pagePad,
            sizes.gap,
            sizes.pagePad,
            0,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                '${s.name} · '
                '${s.official ? 'official (${s.publisher})' : 'not official'}'
                '${s.planningOnly ? ' · planning only' : ''}',
                style: theme.textTheme.titleSmall,
              ),
              Text(
                host.isEmpty ? s.licence : '${s.licence} · from $host',
                style: theme.textTheme.bodyMedium,
              ),
            ],
          ),
        ),
      );
      for (final r in rows) {
        sections.add(
          _RegionRow(
            key: Key('region_${r.key}'),
            region: r,
            downloaded: _downloadedLine(r),
            newer: _newer(r),
            onTap: () => _open(r),
          ),
        );
      }
    }
    for (final s in _unavailable) {
      sections.add(
        Padding(
          padding: EdgeInsets.fromLTRB(
            sizes.pagePad,
            sizes.gap,
            sizes.pagePad,
            0,
          ),
          child: Text(
            s.name,
            style: theme.textTheme.titleSmall?.copyWith(
              color: theme.disabledColor,
            ),
          ),
        ),
      );
      sections.add(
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
      );
    }
    if (_refreshNote != null) {
      sections.add(
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: Text(
            _refreshNote!,
            key: const Key('refreshNote'),
            style: theme.textTheme.bodyMedium,
          ),
        ),
      );
    }
    return ListView(key: const Key('regionList'), children: sections);
  }

  static String _formatName(SourceFormatDto f) => switch (f) {
    SourceFormatDto.kap => 'KAP',
    SourceFormatDto.mbtiles => 'MBTiles',
    SourceFormatDto.s57 => 'S-57',
    SourceFormatDto.shapefile => 'shapefile',
    SourceFormatDto.pmtiles => 'vector PMTiles',
  };

  // ---- Downloads ----

  Widget _downloadsTab(BuildContext context) => DownloadsList(
    api: widget.api,
    controller: widget.controller,
    sources: _sources,
    metered: _metered,
    onError: (e) => setState(() => _actionError = e),
    onShowOnChart: widget.onShowOnChart,
  );
}

/// One region: its name, labels, edition or "Downloaded", and the size.
class _RegionRow extends StatelessWidget {
  const _RegionRow({
    super.key,
    required this.region,
    required this.downloaded,
    required this.onTap,
    this.newer = false,
    this.chips = false,
  });

  final ChartRegion region;

  /// "Downloaded · …" when a form is installed; null otherwise.
  final String? downloaded;

  /// The server has a newer file: the line is drawn as a caution.
  final bool newer;
  final VoidCallback onTap;

  /// Show the source's labels (the map list; the list tab has them in
  /// its section header).
  final bool chips;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final s = region.source;
    final edition = region.edition;
    final kind = switch (s.format) {
      SourceFormatDto.s57 => 'S-57',
      SourceFormatDto.shapefile => 'Shapefile',
      SourceFormatDto.pmtiles => 'PMTiles',
      _ => null,
    };
    // A pack with a kind ("state pack") says that in place of its edition.
    final packKind = region.forms.first.pack.kind;
    final status = [
      ?kind,
      if (downloaded != null)
        downloaded!
      else if (packKind != null)
        packKind
      else
        ?edition,
    ].join(' · ');
    final warning =
        theme.extension<DhruvaColors>()?.warning ?? theme.colorScheme.error;
    return InkWell(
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
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(region.title, style: theme.textTheme.titleMedium),
                    if (chips || status.isNotEmpty)
                      Wrap(
                        spacing: sizes.gapSmall,
                        runSpacing: sizes.shortGap,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          if (chips) ChartChip(s.publisher),
                          if (chips && s.planningOnly)
                            const ChartChip('Planning only', caution: true),
                          if (status.isNotEmpty)
                            Text(
                              status,
                              style: newer
                                  ? theme.textTheme.bodyMedium?.copyWith(
                                      color: warning,
                                      fontWeight: FontWeight.w600,
                                    )
                                  : theme.textTheme.bodyMedium,
                            ),
                        ],
                      ),
                  ],
                ),
              ),
              SizedBox(width: sizes.gap),
              Text(
                formatBytes(region.bytes.toInt()),
                style: theme.textTheme.titleMedium,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
