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
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'download_screen.dart';
import 'download_widgets.dart';
import 'downloads_controller.dart';
import 'network_state.dart';
import 'pack_map.dart';

enum GetChartsTab { map, list, downloads }

const offlineLine =
    'No internet. Showing the saved list. Your charts, alarms and routes '
    'work as usual.';

/// Open Get charts over the current page.
Future<void> openGetCharts(
  BuildContext context, {
  required EngineApi api,
  required DownloadsController downloads,
  required NetworkState network,
  ValueListenable<ColourModeDto>? mode,
  LatLng? centre,
}) => Navigator.of(context).push(
  MaterialPageRoute<void>(
    builder: (_) => GetChartsScreen(
      api: api,
      controller: downloads,
      network: network,
      mode: mode,
      centre: centre,
    ),
  ),
);

/// Why a job is paused, in a few words.
String pauseWords(PauseWhyDto? why) => switch (why) {
  PauseWhyDto.user || null => 'paused',
  PauseWhyDto.noInternet => 'connection lost',
  PauseWhyDto.metered => 'on mobile data',
  PauseWhyDto.changed => 'the file changed on the server',
  PauseWhyDto.restarted => 'Dhruva was restarted',
  PauseWhyDto.timedOut => 'timed out',
  PauseWhyDto.noRoom => 'not enough space',
};

class GetChartsScreen extends StatefulWidget {
  const GetChartsScreen({
    super.key,
    required this.api,
    required this.controller,
    required this.network,
    this.mode,
    this.centre,
    this.initialTab = GetChartsTab.map,
  });

  final EngineApi api;
  final DownloadsController controller;
  final NetworkState network;

  /// The colour mode, for the base map; Day when null.
  final ValueListenable<ColourModeDto>? mode;

  /// Where the map opens (the chart's centre); the Atlantic when null.
  final LatLng? centre;
  final GetChartsTab initialTab;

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
  List<ChartRegion> _regions = const [];
  List<SourceDto> _unavailable = const [];
  final _installed = <String>{};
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

  void _changed() {
    if (mounted) setState(() {});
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
    return DhruvaPage(
      api: widget.api,
      title: 'Get charts',
      actions: [
        TextButton(
          key: const Key('refreshListButton'),
          style: TextButton.styleFrom(
            minimumSize: Size(sizes.buttonMinWidth, sizes.button),
          ),
          onPressed: _refreshing ? null : _refresh,
          child: const Text('Refresh list'),
        ),
      ],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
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
              child: const Notice(
                key: Key('offlineNotice'),
                child: Text(offlineLine),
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
                            downloaded: r.forms.any(
                              (f) => _installed.contains(f.key),
                            ),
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

  // ---- List ----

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
            downloaded: r.forms.any((f) => _installed.contains(f.key)),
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

  Future<void> _run(Future<void> Function() call) async {
    setState(() => _actionError = null);
    try {
      await call();
    } on BridgeError catch (e) {
      if (mounted) setState(() => _actionError = errorText(e));
    }
  }

  /// Resume. On mobile data, ask first: nothing uses it unasked.
  Future<void> _resume(DownloadJobDto j) async {
    var useMobile = false;
    if (_metered) {
      final left = j.totalBytes - j.doneBytes;
      final ok = await showDialog<bool>(
        context: context,
        builder: (dialog) => AlertDialog(
          title: const Text('You are on mobile data.'),
          content: Text('This uses ${formatBytes(left.toInt())} of data.'),
          actions: [
            TextButton(
              key: const Key('waitForWifiButton'),
              style: TextButton.styleFrom(
                minimumSize: DhruvaSizes.of(dialog).dialogButton,
              ),
              onPressed: () => Navigator.of(dialog).pop(false),
              child: const Text('Wait for Wi-Fi'),
            ),
            TextButton(
              key: const Key('useMobileDataButton'),
              style: TextButton.styleFrom(
                minimumSize: DhruvaSizes.of(dialog).dialogButton,
              ),
              onPressed: () => Navigator.of(dialog).pop(true),
              child: const Text('Use mobile data'),
            ),
          ],
        ),
      );
      if (ok != true) return;
      useMobile = true;
    }
    await _run(() => widget.controller.resume(j.id, metered: useMobile));
  }

  /// Cancel or Discard of a job with data on disk: ask first.
  Future<void> _discard(DownloadJobDto j) async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        title: const Text('Discard the download?'),
        content: Text(
          '${formatBytes(j.doneBytes.toInt())} downloaded so far is deleted.',
        ),
        actions: [
          TextButton(
            key: const Key('keepButton'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(false),
            child: const Text('Keep'),
          ),
          TextButton(
            key: const Key('discardConfirmButton'),
            style: TextButton.styleFrom(
              minimumSize: DhruvaSizes.of(dialog).dialogButton,
            ),
            onPressed: () => Navigator.of(dialog).pop(true),
            child: const Text('Discard'),
          ),
        ],
      ),
    );
    if (ok != true || !mounted) return;
    await _run(() => widget.controller.cancel(j.id));
  }

  Widget _downloadsTab(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final jobs = widget.controller.jobs;
    if (jobs.isEmpty) {
      return Padding(
        padding: EdgeInsets.all(sizes.pagePad),
        child: Text(
          'No downloads.',
          key: const Key('noDownloads'),
          style: theme.textTheme.bodyLarge,
        ),
      );
    }
    return ListView(
      children: [
        for (final j in jobs) _jobRow(context, j),
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: Text(
            'You can leave this screen or the app. Paused downloads stay '
            'until you resume or discard them.',
            style: theme.textTheme.bodyMedium,
          ),
        ),
      ],
    );
  }

  Widget _jobRow(BuildContext context, DownloadJobDto j) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final total = j.totalBytes.toInt();
    final done = j.doneBytes.toInt();
    final word = switch (j.phase) {
      JobPhaseDto.queued => 'waiting',
      JobPhaseDto.downloading => 'downloading',
      JobPhaseDto.unpacking => 'unpacking',
      JobPhaseDto.committing => 'checking',
      JobPhaseDto.paused => 'paused',
      JobPhaseDto.done => 'done',
      JobPhaseDto.failed => 'failed',
    };
    final showBar = switch (j.phase) {
      JobPhaseDto.downloading ||
      JobPhaseDto.unpacking ||
      JobPhaseDto.paused => total > 0,
      _ => false,
    };
    final detail = switch (j.phase) {
      JobPhaseDto.paused =>
        '${formatBytes(done)} of ${formatBytes(total)} · '
            '${pauseWords(j.pauseWhy)}',
      JobPhaseDto.downloading =>
        '${formatBytes(done)} of ${formatBytes(total)}',
      JobPhaseDto.failed => j.failedWhy ?? 'The download failed.',
      _ => null,
    };
    Widget button(String key, String label, VoidCallback fn, bool filled) =>
        downloadButton(
          context,
          key: Key('$key${j.id}'),
          label: label,
          onPressed: fn,
          filled: filled,
        );
    final buttons = switch (j.phase) {
      JobPhaseDto.queued => [
        button(
          'cancel',
          'Remove',
          () => _run(() => widget.controller.cancel(j.id)),
          false,
        ),
      ],
      JobPhaseDto.downloading => [
        button(
          'pause',
          'Pause',
          () => _run(() => widget.controller.pause(j.id)),
          false,
        ),
        button('cancel', 'Cancel', () => _discard(j), false),
      ],
      JobPhaseDto.unpacking => [
        button(
          'cancel',
          'Cancel',
          () => _run(() => widget.controller.cancel(j.id)),
          false,
        ),
      ],
      JobPhaseDto.paused => [
        button('resume', 'Resume', () => _resume(j), true),
        button('cancel', 'Discard', () => _discard(j), false),
      ],
      _ => <Widget>[],
    };
    return Container(
      key: Key('job_${j.id}'),
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gap,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text('${j.name} · $word', style: theme.textTheme.titleMedium),
          if (showBar)
            Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.gapSmall),
              child: LinearProgressIndicator(
                value: (done / total).clamp(0.0, 1.0),
                minHeight: sizes.gapSmall,
              ),
            ),
          if (detail != null) Text(detail, style: theme.textTheme.bodyMedium),
          if (buttons.isNotEmpty)
            Padding(
              padding: EdgeInsets.only(top: sizes.gapSmall),
              child: Wrap(
                spacing: sizes.gapSmall,
                runSpacing: sizes.gapSmall,
                children: buttons,
              ),
            ),
        ],
      ),
    );
  }
}

/// One region: its name, labels, edition or "Downloaded", and the size.
class _RegionRow extends StatelessWidget {
  const _RegionRow({
    super.key,
    required this.region,
    required this.downloaded,
    required this.onTap,
    this.chips = false,
  });

  final ChartRegion region;
  final bool downloaded;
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
    final status = [
      ?kind,
      if (downloaded) 'Downloaded' else ?edition,
    ].join(' · ');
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
                            Text(status, style: theme.textTheme.bodyMedium),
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
