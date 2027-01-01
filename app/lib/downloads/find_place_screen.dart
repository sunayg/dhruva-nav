// SPDX-License-Identifier: GPL-3.0-or-later

/// "Find a place": a town, sea or country, searched in the engine's own list
/// (no network). It gives back the place tapped.
library;

import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/places.dart';
import '../layout/sidebar.dart';
import '../layout/wide.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'place_search.dart';

/// Open "Find a place" over the current page; null when left without one.
Future<PlaceDto?> findPlace(BuildContext context, EngineApi api) {
  final found = Completer<PlaceDto?>();
  // Not the route's future: when the window crosses the width cut-off the
  // page is opened anew beside or over the chart, and that one ends first.
  var pages = 0;
  void choose(PlaceDto? p) {
    if (!found.isCompleted) found.complete(p);
  }

  unawaited(
    openPlace<void>(
      context,
      (_) => FindPlaceScreen(
        api: api,
        onChosen: choose,
        onOpen: (open) {
          pages += open ? 1 : -1;
          if (pages == 0) {
            WidgetsBinding.instance.addPostFrameCallback((_) {
              if (pages == 0) choose(null);
            });
          }
        },
      ),
    ),
  );
  return found.future;
}

class FindPlaceScreen extends StatefulWidget {
  const FindPlaceScreen({
    super.key,
    required this.api,
    required this.onChosen,
    this.onOpen,
  });

  final EngineApi api;

  /// The place tapped; the page then closes.
  final ValueChanged<PlaceDto> onChosen;

  /// The page came (true) or went (false).
  final ValueChanged<bool>? onOpen;

  @override
  State<FindPlaceScreen> createState() => _FindPlaceScreenState();
}

class _FindPlaceScreenState extends State<FindPlaceScreen> {
  late final _places = PlaceSearch(widget.api);
  final _search = TextEditingController();
  final _focus = FocusNode();

  /// The field moves between the page and its low-screen layout: the same
  /// element, so its text, cursor and keyboard stay.
  final _fieldKey = GlobalKey();
  late final ValueChanged<bool>? _onOpen = widget.onOpen;

  @override
  void initState() {
    super.initState();
    _onOpen?.call(true);
  }

  @override
  void dispose() {
    _search.dispose();
    _focus.dispose();
    _onOpen?.call(false);
    super.dispose();
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  Future<void> _ask() async {
    _changed();
    if (await _places.ask(_search.text)) _changed();
  }

  void _choose(PlaceDto p) {
    // A second tap while the page closes must not pop the one under it.
    if (ModalRoute.of(context)?.isCurrent == false) return;
    widget.onChosen(p);
    Navigator.of(context).pop();
  }

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    // Little room (above the keyboard, which comes with the page): the
    // field, Back and MOB share a row and the results start right under it.
    final low = SidebarScope.maybeOf(context) == null && isLowFree(context);
    final query = _search.text.trim();
    final field = KeyedSubtree(
      key: _fieldKey,
      child: PlaceField(
        key: const Key('findPlaceField'),
        controller: _search,
        focusNode: _focus,
        hint: 'Town, sea or country',
        autofocus: true,
        dense: low,
        onChanged: (_) => unawaited(_ask()),
      ),
    );
    final results = <Widget>[
      for (final (i, place) in _places.places.indexed)
        PlaceRow(
          key: Key('findPlace_$i'),
          place: place,
          onTap: () => _choose(place),
        ),
      // Never before the answer for this text is in.
      if (query.isNotEmpty &&
          _places.answered == query &&
          _places.places.isEmpty)
        Padding(
          padding: EdgeInsets.all(sizes.pagePad),
          child: Text(
            nothingFoundLine,
            key: const Key('nothingFound'),
            style: sizes.rowDetail(Theme.of(context).textTheme),
          ),
        ),
    ];
    return DhruvaPage(
      api: widget.api,
      title: 'Find a place',
      bare: low,
      child: low
          ? LayoutBuilder(
              builder: (context, box) => LowSearchBody(
                room: box.maxHeight,
                field: field,
                results: results,
              ),
            )
          : Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: EdgeInsets.symmetric(
                    horizontal: sizes.pagePad,
                    vertical: sizes.gapSmall,
                  ),
                  child: field,
                ),
                Expanded(
                  child: ListView(padding: EdgeInsets.zero, children: results),
                ),
              ],
            ),
    );
  }
}
