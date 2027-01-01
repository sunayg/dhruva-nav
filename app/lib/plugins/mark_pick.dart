// SPDX-License-Identifier: GPL-3.0-or-later

/// The saved marks, to pick one for a plugin's position field instead of
/// tapping it on the chart.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../map/mark_symbols.dart';
import '../routes/leg_text.dart';
import '../settings/ui_prefs.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import '../widgets/instrument_strip.dart';
import '../widgets/quiet_row.dart';
import 'place_pick.dart';

/// Marks loaded per page.
const _pageSize = 100;

/// A search field over the marks, a page at a time: the nearest to [boat]
/// first, by name without one. It has no header of its own.
class MarkPickList extends StatefulWidget {
  const MarkPickList({
    super.key,
    required this.api,
    required this.boat,
    required this.bearings,
    required this.onPick,
    this.onSearchFocus,
  });

  final EngineApi api;

  /// Where the boat was when the list opened: the list keeps its order while
  /// the boat moves. Null with no position.
  final LatLonDto? boat;
  final BearingMode bearings;
  final ValueChanged<PickedPlaceResult> onPick;

  /// The search field was given the keyboard.
  final VoidCallback? onSearchFocus;

  @override
  State<MarkPickList> createState() => _MarkPickListState();
}

class _MarkPickListState extends State<MarkPickList> {
  List<WaypointDto> _marks = [];
  int _total = 0;
  String? _error;
  bool _down = false;
  String _query = '';
  bool _loading = false;

  /// A first page has come, so an empty list is one with nothing in it.
  bool _read = false;

  /// Bumped on every new search or reload; an older reply is dropped.
  int _generation = 0;
  Timer? _typing;
  StreamSubscription<EngineEventDto>? _sub;
  final _scroll = ScrollController();
  final _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_onScroll);
    _focus.addListener(() {
      if (_focus.hasFocus) widget.onSearchFocus?.call();
    });
    // Subscribe first, then read: a change in between arrives as an event.
    _sub = widget.api.events().listen((e) {
      if (!mounted) return;
      if (e.kind == EngineEventKind.dataStore) {
        setState(() => _down = e.dataStore != null);
        _reload();
      }
      if (e.kind == EngineEventKind.dataChanged) _reload();
    });
    _down = isDataFileDown(widget.api);
    _reload();
  }

  @override
  void dispose() {
    _typing?.cancel();
    _sub?.cancel();
    _scroll.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _onScroll() {
    if (_scroll.position.extentAfter < 400) _loadMore();
  }

  Future<void> _reload() async {
    final generation = ++_generation;
    _loading = false;
    await _load(generation, 0);
  }

  Future<void> _loadMore() async {
    if (_loading || _marks.length >= _total) return;
    await _load(_generation, _marks.length);
  }

  Future<void> _load(int generation, int offset) async {
    _loading = true;
    try {
      final r = await widget.api.listMarksPage(
        offset,
        _pageSize,
        query: _query.isEmpty ? null : _query,
        near: widget.boat,
        byName: true,
      );
      if (!mounted || generation != _generation) return;
      setState(() {
        _marks = offset == 0 ? [...r.marks] : [..._marks, ...r.marks];
        _total = r.total;
        _error = null;
        _read = true;
      });
    } catch (e) {
      if (!mounted || generation != _generation) return;
      setState(() => _error = failedText('Could not read the marks', e));
    } finally {
      if (generation == _generation) _loading = false;
    }
    // A short first page may leave room for more.
    if (mounted &&
        generation == _generation &&
        _error == null &&
        _scroll.hasClients &&
        _scroll.position.extentAfter < 400) {
      unawaited(_loadMore());
    }
  }

  void _onSearch(String text) {
    _typing?.cancel();
    _typing = Timer(const Duration(milliseconds: 300), () {
      if (!mounted || text.trim() == _query) return;
      _query = text.trim();
      _reload();
    });
  }

  /// "2.20 nm, 005°T from the boat"; nothing with no position.
  String _away(WaypointDto m) {
    final boat = widget.boat;
    if (boat == null) return '';
    final leg = legInfo(widget.api, boat, m.pos, widget.bearings);
    return '${InstrumentStrip.distance(leg.distanceNm)} nm, '
        '${leg.label} from the boat';
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final text = theme.textTheme;
    final words = _down
        ? notAvailable
        : _error ?? (_read && _marks.isEmpty ? 'No marks found' : null);
    // All of it scrolls, so a low panel or large text never overflows.
    return CustomScrollView(
      controller: _scroll,
      slivers: [
        if (!_down)
          SliverToBoxAdapter(
            child: Padding(
              padding: EdgeInsets.all(sizes.gap),
              child: TextField(
                key: const Key('markPickSearch'),
                focusNode: _focus,
                onChanged: _onSearch,
                decoration: const InputDecoration(
                  hintText: 'Search by name',
                  prefixIcon: Icon(Icons.search),
                ),
              ),
            ),
          ),
        if (words != null)
          SliverToBoxAdapter(
            child: Padding(
              padding: EdgeInsets.all(sizes.gap),
              child: Text(words, style: sizes.rowTitle(text)),
            ),
          ),
        if (!_down)
          SliverList.separated(
            itemCount: _marks.length,
            separatorBuilder: (_, _) => QuietRow.separator(sizes),
            itemBuilder: (context, i) {
              final m = _marks[i];
              return QuietRow(
                key: Key('markPick_${m.id}'),
                leading: MarkSymbolIcon(
                  sym: m.sym,
                  size: sizes.icon,
                  color: theme.colorScheme.primary,
                ),
                title: m.name,
                detail: _away(m),
                opens: false,
                open: false,
                onTap: () =>
                    widget.onPick((at: m.pos, name: placeName(m.name))),
              );
            },
          ),
      ],
    );
  }
}

/// The list beside the chart, in the place of the plugin's panel, with a
/// header of its own.
class MarkPickSide extends StatelessWidget {
  const MarkPickSide({
    super.key,
    required this.title,
    required this.onBack,
    required this.onClose,
    required this.child,
  });

  final String title;

  /// Back to picking on the chart.
  final VoidCallback onBack;

  /// As the panel's own Close.
  final VoidCallback onClose;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    final button = BoxConstraints(
      minWidth: sizes.tapFloor,
      minHeight: sizes.tapFloor,
    );
    return Material(
      key: const Key('markPickSide'),
      color: theme.extension<DhruvaColors>()!.panel,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: EdgeInsets.fromLTRB(
              sizes.gapSmall,
              sizes.gapSmall,
              sizes.gapSmall,
              0,
            ),
            child: Row(
              children: [
                IconButton(
                  key: const Key('markPickBack'),
                  tooltip: 'Back',
                  constraints: button,
                  onPressed: onBack,
                  icon: const Icon(Icons.arrow_back),
                ),
                SizedBox(width: sizes.pageHeaderPad),
                Expanded(
                  child: Text(title, style: sizes.pageTitle(theme.textTheme)),
                ),
                IconButton(
                  key: const Key('markPickClose'),
                  tooltip: 'Close',
                  constraints: button,
                  onPressed: onClose,
                  icon: const Icon(Icons.close),
                ),
              ],
            ),
          ),
          Expanded(child: child),
        ],
      ),
    );
  }
}
