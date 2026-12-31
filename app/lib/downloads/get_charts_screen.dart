// SPDX-License-Identifier: GPL-3.0-or-later

/// Get charts: the packs that cover the area in view (beside the chart, the
/// chart's view; on a full page, its map's), smallest area first; "All
/// areas" by source; or searched: packs by name, then those of a place the
/// engine knows. A row opens its Download page.
/// Narrow, a map sits over the list; wide (in the sidebar) the chart is the
/// map and the page draws the pack outlines on it. Nothing here uses the
/// network except "Refresh", and only when tapped.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter_map/flutter_map.dart' show LatLngBounds;
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../layout/wide.dart';
import '../mob/mob_scope.dart';
import '../settings/chart_import_controller.dart' show formatBytes;
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'download_screen.dart';
import 'download_widgets.dart';
import 'downloads_controller.dart';
import 'downloads_list.dart';
import 'network_state.dart';
import 'pack_map.dart';

/// More small areas in view than this are listed nearest first.
const _manyAreas = 12;

/// A town is a point, which the chart would zoom right in on: fit half a
/// degree round it.
const _pointHalfDeg = 0.25;

PackBoxDto _fitBox(PackBoxDto b) {
  if (b.westDeg != b.eastDeg || b.southDeg != b.northDeg) return b;
  double turned(double lon) => (lon + 180) % 360 - 180;
  return PackBoxDto(
    westDeg: turned(b.westDeg - _pointHalfDeg),
    southDeg: math.max(b.southDeg - _pointHalfDeg, -85),
    eastDeg: turned(b.eastDeg + _pointHalfDeg),
    northDeg: math.min(b.northDeg + _pointHalfDeg, 85),
  );
}

/// The "All areas" sections: each heading and the sources under it. An
/// official source is "NOAA, official"; sources that share a publisher go
/// under its name; any other keeps its own.
Map<String, Set<String>> _sourceSections(List<SourceDto> sources) {
  final sections = <String, Set<String>>{};
  for (final s in sources) {
    final shared = sources.where((o) => o.publisher == s.publisher).length > 1;
    final title = s.official
        ? '${shortPublisher(s.publisher)}, official'
        : shared
        ? s.publisher
        : s.name;
    (sections[title] ??= {}).add(s.id);
  }
  return sections;
}

/// What a search lists: the packs with that name, then the chosen place and
/// its packs not already listed. [covered]: some pack covers the place.
typedef _Found = ({
  List<ChartRegion> byName,
  PlaceDto? place,
  List<ChartRegion> there,
  bool covered,
});

const offlineLine = 'No internet. Your charts and alarms still work.';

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

/// What Get charts and the chart tell each other: that the page is there,
/// and, when it is beside the chart, the chart's view (once it has been
/// still), the outlines to draw, and "fit the chart to this box".
class ChartLink {
  const ChartLink({
    required this.view,
    required this.onOutlines,
    required this.onFit,
    required this.onOpen,
  });

  /// A Get charts page came (true) or went (false): once each, per page. It
  /// is called while the tree is built or taken down, so not the place for a
  /// setState.
  final ValueChanged<bool> onOpen;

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
  void Function(PackBoxDto area, String? folder)? onShowOnChart,
  ChartLink? chart,
}) => openPlace<void>(
  context,
  (_) => _Announced(
    onOpen: chart?.onOpen,
    child: GetChartsScreen(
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
  ),
);

/// Says when the page it wraps is there and when it is gone. Not the future
/// of the route: that never completes when the sidebar goes away, and the
/// page opens again on the other side.
class _Announced extends StatefulWidget {
  const _Announced({required this.onOpen, required this.child});

  final ValueChanged<bool>? onOpen;
  final Widget child;

  @override
  State<_Announced> createState() => _AnnouncedState();
}

class _AnnouncedState extends State<_Announced> {
  /// The one told that the page came, to be told that it went.
  late final ValueChanged<bool>? _onOpen = widget.onOpen;

  @override
  void initState() {
    super.initState();
    _onOpen?.call(true);
  }

  @override
  void dispose() {
    _onOpen?.call(false);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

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

  /// The chart's centre, where the map opens when there is no usable
  /// [view]; the Atlantic when null.
  final LatLng? centre;

  /// Move the chart to a pack's area ("Show on chart" of a finished
  /// download). The chart screen closes the pages above it.
  final void Function(PackBoxDto area, String? folder)? onShowOnChart;

  /// What the chart shows now (after it has been still): the area listed in
  /// the sidebar, and where a full page's map opens. In the sidebar also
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

  /// Installed packs (source/pack).
  final _installed = <String>{};
  final _search = TextEditingController();
  final _scroll = ScrollController();
  final _searchFocus = FocusNode();

  /// The search field moves between the page and its low-screen layout: the
  /// same element, so its text, cursor and keyboard stay.
  final _searchKey = GlobalKey();

  /// The text the places were last asked for.
  String _asked = '';

  /// The places of [_answered]: kept until the answer for a newer text.
  List<PlaceDto> _places = const [];
  String? _answered;

  /// The place shown, by its index in [_places].
  int _chosen = 0;

  /// The chart's view when the page opened.
  late final LatLngBounds? _openedOn = widget.view?.value;

  /// What the page's own map shows.
  LatLngBounds? _mapView;

  /// "All areas" instead of the area in view.
  bool _all = false;
  bool _offline = false;
  bool _refreshing = false;
  String? _refreshNote;
  String? _actionError;
  bool _metered = false;
  StreamSubscription<bool>? _netSub;

  @override
  void initState() {
    super.initState();
    _openedOn; // Read now, before the chart moves on.
    widget.controller.addListener(_changed);
    _searchFocus.addListener(_focusMoved);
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
    _scroll.dispose();
    _searchFocus.dispose();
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

  void _focusMoved() {
    if (mounted) setState(() {});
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
        _regions = r;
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
      _refreshNote = newer ? 'List updated.' : 'Already up to date.';
      await _loadLocal();
    } on BridgeError catch (e) {
      if (!mounted) return;
      setState(() {
        if (e.kind == BridgeErrorKind.noInternet) {
          _offline = true;
        } else {
          _actionError = serverErrorText(
            e,
            'the chart list',
            answered: "Can't refresh the list. Try again later.",
          );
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

  /// Ask the engine for the places of the search text. The newest text
  /// wins; an engine error means no places.
  Future<void> _askPlaces() async {
    final query = _search.text.trim();
    if (query == _asked) return;
    _asked = query;
    if (query.isEmpty) {
      _places = const [];
      _answered = null;
      _chosen = 0;
      return;
    }
    var places = const <PlaceDto>[];
    try {
      places = await widget.api.searchPlaces(query);
    } catch (e) {
      // The packs by name still show.
      debugPrint('Could not search the places: $e');
    }
    if (!mounted || query != _asked) return;
    setState(() {
      _places = places;
      _answered = query;
      _chosen = 0;
    });
  }

  /// Another place is the one shown: the list goes back to its top, where
  /// it is, and the chart beside it moves there.
  void _choose(int i) {
    setState(() => _chosen = i);
    if (_scroll.hasClients) _scroll.jumpTo(0);
    if (_side) widget.onFit?.call(_fitBox(_places[i].area));
  }

  _Found _find(String query) {
    final byName = searchRegions(_regions, query);
    final place = _places.elementAtOrNull(_chosen);
    final covering = place == null
        ? const <ChartRegion>[]
        : regionsFor(_regions, place.area);
    return (
      byName: byName,
      place: place,
      there: [
        for (final r in covering)
          if (!byName.contains(r)) r,
      ],
      covered: covering.isNotEmpty,
    );
  }

  /// A row: beside the chart, one found by a search or in "All areas" also fits
  /// the chart to its pack. One of this area is in view already: the chart,
  /// and so the list to come back to, stays where it is.
  void _tapRow(ChartRegion region) {
    final box = region.bbox;
    final fromAfar = _all || _search.text.trim().isNotEmpty;
    if (_side && fromAfar && box != null && !region.isWorld) {
      widget.onFit?.call(box);
    }
    unawaited(_openRegion(region));
  }

  // ---- What is listed ----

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
            !r.isWorld &&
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
    final query = _search.text.trim();
    final found = query.isEmpty ? null : _find(query);
    _reportOutlines(found == null ? null : [...found.byName, ...found.there]);

    final mapHeight = [
      DhruvaSizes.of(context).mapPreviewHeight,
      MediaQuery.sizeOf(context).height * 0.3,
    ].reduce((a, b) => a < b ? a : b);

    // Typing with little room above the keyboard: the field, Back and MOB
    // share a row and the results start right under it.
    final low = !_side && _searchFocus.hasFocus && isLowFree(context);

    return DhruvaPage(
      api: widget.api,
      title: 'Get charts',
      bare: low,
      // The width of the map, so the first frame lists what it will show.
      child: LayoutBuilder(
        builder: (context, constraints) {
          final centre = widget.centre ?? const LatLng(30, -30);
          final LatLngBounds view;
          if (_side) {
            view =
                widget.view?.value ??
                PackMap.openingView(null, centre, constraints.biggest);
          } else {
            view = _mapView ??= PackMap.openingView(
              _openedOn,
              centre,
              Size(constraints.maxWidth, mapHeight),
            );
          }
          return _body(
            context,
            view,
            found,
            mapHeight,
            low ? constraints.maxHeight : null,
          );
        },
      ),
    );
  }

  Widget _body(
    BuildContext context,
    LatLngBounds view,
    _Found? found,
    double mapHeight,
    double? lowRoom,
  ) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final query = _search.text.trim();

    Widget pad(Widget w) => Padding(
      padding: EdgeInsets.symmetric(horizontal: sizes.pagePad),
      child: w,
    );
    Widget words(Key key, String text) => Padding(
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gap,
      ),
      child: Text(text, key: key, style: sizes.rowDetail(theme.textTheme)),
    );
    final bold = sizes.sectionTitle(theme.textTheme);
    Widget heading(String text) => Padding(
      padding: EdgeInsets.fromLTRB(sizes.pagePad, sizes.gap, sizes.pagePad, 0),
      child: Text(text, style: bold),
    );
    Widget row(ChartRegion r, {bool tight = false}) {
      final job = _activeOf(r);
      return _RegionTile(
        tight: tight,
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

    /// The title of the mode, a quiet line under it and the other mode.
    Widget header(String title, Key? lineKey, String? line, Widget other) =>
        Padding(
          padding: EdgeInsets.fromLTRB(
            sizes.pagePad,
            sizes.gap,
            sizes.pagePad,
            0,
          ),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title, style: bold),
                    if (line != null)
                      Text(
                        line,
                        key: lineKey,
                        style: sizes.rowDetail(theme.textTheme),
                      ),
                  ],
                ),
              ),
              SizedBox(width: sizes.gapSmall),
              other,
            ],
          ),
        );
    Widget modeButton(Key key, String text, {required bool all}) => TextButton(
      key: key,
      style: TextButton.styleFrom(
        minimumSize: Size(sizes.button, sizes.button),
      ),
      onPressed: () => setState(() => _all = all),
      child: Text(text),
    );

    // What the list shows, and the rows' widgets.
    var rows = <ChartRegion>[];
    final listed = <Widget>[];
    if (found != null) {
      final (:byName, :place, :there, :covered) = found;
      rows = [...byName, ...there];
      listed.addAll(
        section(
          '${byName.length} ${byName.length == 1 ? 'area' : 'areas'}',
          byName,
        ),
      );
      if (place != null) {
        final name = place.within.isEmpty
            ? place.name
            : '${place.name}, ${place.within}';
        listed.addAll(section(name, there));
        if (!covered && byName.isEmpty) {
          listed.addAll([
            heading(name),
            words(
              const Key('noPacksForPlace'),
              'No charts to download for ${place.name}.',
            ),
          ]);
        }
        if (_places.length > 1) {
          listed.addAll([
            heading('Other places'),
            for (var i = 0; i < _places.length; i++)
              if (i != _chosen)
                _PlaceRow(
                  key: Key('place_$i'),
                  place: _places[i],
                  onTap: () => _choose(i),
                ),
          ]);
        }
      } else if (byName.isEmpty && _answered == query) {
        // Never before the answer for this text is in.
        listed.add(
          words(
            const Key('nothingFound'),
            'Nothing found. Try a town, a sea or a country.',
          ),
        );
      }
    } else if (_all) {
      rows = _regions;
      listed.add(
        header(
          'All areas',
          const Key('areaCount'),
          '${_regions.length} ${_regions.length == 1 ? 'area' : 'areas'}',
          modeButton(const Key('thisAreaButton'), 'This area', all: false),
        ),
      );
      for (final MapEntry(key: title, value: ids) in _sourceSections(
        _sources,
      ).entries) {
        final theirs = [
          for (final r in _regions)
            if (ids.contains(r.source.id)) r,
        ]..sort((a, b) => a.title.compareTo(b.title));
        listed.addAll(section(title, theirs));
      }
    } else {
      final inView = regionsIn(_regions, view);
      var local = [
        for (final r in inView)
          if (!r.isWorld && r.areaSqDeg < biggerAreaSqDeg) r,
      ];
      final bigger = [
        for (final r in inView)
          if (!r.isWorld && r.areaSqDeg >= biggerAreaSqDeg) r,
      ];
      final world = [
        for (final r in inView)
          if (r.isWorld) r,
      ];
      final unknown = [
        for (final r in _regions)
          if (r.bbox == null) r,
      ];
      final many = local.length > _manyAreas;
      if (many) local = nearestFirst(local, view);
      final covering = [...local, ...bigger];
      rows = [...covering, ...world, ...unknown];
      listed.addAll([
        header(
          'This area',
          null,
          null,
          modeButton(const Key('allAreasButton'), 'All areas', all: true),
        ),
        // Nothing is said about an area before the list has been read.
        if (_regions.isNotEmpty && covering.isEmpty)
          words(
            const Key('noPacksHere'),
            'No charts to download here. Move the '
            '${_side ? 'chart' : 'map'} or add your own files.',
          )
        else if (covering.isNotEmpty &&
            !covering.any((r) => r.forms.any((f) => f.source.official)))
          words(const Key('noOfficialHere'), 'No official charts to download.'),
        if (many)
          words(
            const Key('manyHere'),
            '${local.length} areas. Zoom in to see fewer.',
          ),
        for (final r in local) row(r),
        ...section('Bigger areas', [...bigger, ...world]),
        ...section('Area not known', unknown),
      ]);
    }
    // Downloads with no row on this page stay reachable, first: a pack the
    // list no longer has, or one that is away from here.
    final loose = [
      for (final j in widget.controller.jobs)
        if (regionOfJob(rows, j) == null &&
            (j.phase != JobPhaseDto.done || regionOfJob(_regions, j) == null))
          j,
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
      ...listed,
      _foot(context),
      if (_refreshNote != null)
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: Text(
            _refreshNote!,
            key: const Key('refreshNote'),
            style: sizes.rowDetail(theme.textTheme),
          ),
        ),
    ];

    final field = KeyedSubtree(
      key: _searchKey,
      child: TextField(
        key: const Key('searchPlace'),
        focusNode: _searchFocus,
        controller: _search,
        onChanged: (_) {
          unawaited(_askPlaces());
          setState(() {});
        },
        textInputAction: TextInputAction.search,
        decoration: InputDecoration(
          hintText: 'Search a place',
          prefixIcon: const Icon(Icons.search),
          // Every bit of height counts over a keyboard.
          isDense: lowRoom != null,
          contentPadding: lowRoom == null
              ? null
              : EdgeInsets.all(sizes.gapSmall),
          border: OutlineInputBorder(
            borderRadius: BorderRadius.circular(sizes.noticeRadius),
          ),
          constraints: BoxConstraints(minHeight: sizes.button),
        ),
      ),
    );
    if (lowRoom != null) {
      return _lowBody(context, lowRoom, field, [
        for (final r in rows) row(r, tight: true),
        if (rows.isEmpty) ...listed,
      ]);
    }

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
          child: field,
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
              view: view,
              onView: (v) => setState(() => _mapView = v),
              onTapRegions: (under) {
                if (under.isNotEmpty) unawaited(_openRegion(under.first));
              },
            ),
          ),
      ],
    );

    return TopThenList(
      key: const Key('regionList'),
      controller: _scroll,
      top: top,
      itemCount: items.length,
      itemBuilder: (_, i) => items[i],
      separatorBuilder: (_, _) => const SizedBox.shrink(),
    );
  }

  /// Back, the search field and MOB in one row, the [results] under it; or
  /// beside the field where not one row of them fits below.
  Widget _lowBody(
    BuildContext context,
    double room,
    Widget field,
    List<Widget> results,
  ) {
    final sizes = DhruvaSizes.of(context);
    final text = MediaQuery.textScalerOf(context);
    // A tight row and the dense field, at this text size.
    final line = math.max(sizes.tapFloor, text.scale(16) * 1.5);
    final header = [
      sizes.mobButton,
      sizes.button,
      text.scale(16) * 1.5 + 2 * sizes.gapSmall,
    ].reduce(math.max);
    final beside = room - header < line;
    final list = ListView(
      key: const Key('lowResults'),
      padding: EdgeInsets.zero,
      children: results,
    );
    final top = Row(
      crossAxisAlignment: beside
          ? CrossAxisAlignment.stretch
          : CrossAxisAlignment.center,
      children: [
        const Center(widthFactor: 1, heightFactor: 1, child: PageBackButton()),
        Expanded(child: Center(heightFactor: 1, child: field)),
        if (beside) Expanded(child: list) else SizedBox(width: sizes.gapSmall),
        const Align(
          alignment: Alignment.topCenter,
          widthFactor: 1,
          heightFactor: 1,
          child: MobHeaderButton(),
        ),
        SizedBox(width: sizes.pageHeaderPad),
      ],
    );
    if (beside) return top;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        top,
        Expanded(child: list),
      ],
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
                    'Updated ${formatEdition(date)}',
                    key: const Key('listDate'),
                    style: sizes.rowDetail(theme.textTheme),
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
}

/// One other place a search found: a tap shows it.
class _PlaceRow extends StatelessWidget {
  const _PlaceRow({super.key, required this.place, required this.onTap});

  final PlaceDto place;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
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
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(place.name, style: sizes.rowTitle(theme.textTheme)),
                    if (place.within.isNotEmpty)
                      Text(
                        place.within,
                        style: sizes.rowDetail(theme.textTheme),
                      ),
                  ],
                ),
              ),
              SizedBox(width: sizes.gap),
              Icon(Icons.chevron_right, size: sizes.icon),
            ],
          ),
        ),
      ),
    );
  }
}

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
    this.tight = false,
  });

  /// One line, for the little room above a keyboard.
  final bool tight;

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
        constraints: BoxConstraints(
          minHeight: tight ? sizes.tapFloor : sizes.tile,
        ),
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: sizes.pagePad,
            vertical: tight ? 0 : sizes.rowPadV,
          ),
          child: LayoutBuilder(
            builder: (context, room) {
              // A tight narrow column has room for the name only.
              final nameOnly = tight && room.maxWidth < sizes.chartCardRowWidth;
              return Row(
                children: [
                  Expanded(child: _names(context, nameOnly: nameOnly)),
                  SizedBox(width: sizes.gap),
                  if (!nameOnly)
                    ConstrainedBox(
                      constraints: BoxConstraints(
                        maxWidth: room.maxWidth * 0.4,
                      ),
                      child: status == null
                          ? Text(
                              formatBytes(region.bytes.toInt()),
                              textAlign: TextAlign.end,
                              style: sizes.rowDetail(theme.textTheme),
                            )
                          : Text(
                              status,
                              key: Key('rowStatus_${region.key}'),
                              textAlign: TextAlign.end,
                              style: sizes
                                  .rowDetail(theme.textTheme)
                                  ?.copyWith(
                                    color: j != null && jobInTrouble(j)
                                        ? warning
                                        : null,
                                  ),
                            ),
                    ),
                  if (j == null && onDevice)
                    Icon(Icons.check, size: sizes.icon)
                  else
                    Icon(Icons.chevron_right, size: sizes.icon),
                ],
              );
            },
          ),
        ),
      ),
    );
  }

  /// The pack's name and who makes it: two lines, or one when [tight].
  Widget _names(BuildContext context, {required bool nameOnly}) {
    final sizes = DhruvaSizes.of(context);
    final text = Theme.of(context).textTheme;
    final maxLines = tight ? 1 : null;
    final overflow = tight ? TextOverflow.ellipsis : null;
    final title = Text(
      region.title,
      maxLines: maxLines,
      overflow: overflow,
      style: tight ? text.titleMedium : sizes.rowTitle(text),
    );
    if (nameOnly) return title;
    final by = Text(
      region.source.planningOnly ? 'Planning only' : sourceLine(region.source),
      maxLines: maxLines,
      overflow: overflow,
      style: sizes.rowDetail(text),
    );
    return tight
        ? Row(
            children: [
              Flexible(child: title),
              SizedBox(width: sizes.gap),
              Flexible(child: by),
            ],
          )
        : Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [title, by],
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
