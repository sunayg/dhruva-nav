// SPDX-License-Identifier: GPL-3.0-or-later

/// The offline place search, shared by Get charts and "Find a place": the
/// field, the asking, a place's row and the layout over a keyboard.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../mob/mob_scope.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart' show PageBackButton;

const nothingFoundLine = 'Nothing found. Try a town, a sea or a country.';

/// Asks the engine for the places of a search text. The newest text wins;
/// an engine error means no places.
class PlaceSearch {
  PlaceSearch(this.api);

  final EngineApi api;

  /// The text the places were last asked for.
  String _asked = '';

  /// The places of [answered]: kept until the answer for a newer text.
  List<PlaceDto> places = const [];
  String? answered;

  /// True when [places] changed.
  Future<bool> ask(String text) async {
    final query = text.trim();
    if (query == _asked) return false;
    _asked = query;
    if (query.isEmpty) {
      places = const [];
      answered = null;
      return true;
    }
    var found = const <PlaceDto>[];
    try {
      found = await api.searchPlaces(query);
    } catch (e) {
      // The packs by name still show.
      debugPrint('Could not search the places: $e');
    }
    if (query != _asked) return false;
    places = found;
    answered = query;
    return true;
  }
}

/// The search field.
class PlaceField extends StatelessWidget {
  const PlaceField({
    super.key,
    required this.controller,
    required this.focusNode,
    required this.hint,
    required this.onChanged,
    this.dense = false,
    this.autofocus = false,
  });

  final TextEditingController controller;
  final FocusNode focusNode;
  final String hint;
  final ValueChanged<String> onChanged;

  /// Every bit of height counts over a keyboard.
  final bool dense;
  final bool autofocus;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return TextField(
      focusNode: focusNode,
      controller: controller,
      autofocus: autofocus,
      onChanged: onChanged,
      textInputAction: TextInputAction.search,
      decoration: InputDecoration(
        hintText: hint,
        prefixIcon: const Icon(Icons.search),
        isDense: dense,
        contentPadding: dense ? EdgeInsets.all(sizes.gapSmall) : null,
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(sizes.noticeRadius),
        ),
        constraints: BoxConstraints(minHeight: sizes.button),
      ),
    );
  }
}

/// Back, the search [field] and MOB in one row, the [results] under it; or
/// beside the field where not one row of them fits below, in [room].
class LowSearchBody extends StatelessWidget {
  const LowSearchBody({
    super.key,
    required this.room,
    required this.field,
    required this.results,
  });

  final double room;
  final Widget field;
  final List<Widget> results;

  @override
  Widget build(BuildContext context) {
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
}

/// One other place a search found: a tap shows it.
class PlaceRow extends StatelessWidget {
  const PlaceRow({super.key, required this.place, required this.onTap});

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
