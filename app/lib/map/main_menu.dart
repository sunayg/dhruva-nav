// SPDX-License-Identifier: GPL-3.0-or-later

/// The chart's menu: one row for each place, and the colour choice (Auto |
/// Day | Dusk | Night) at the bottom.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/segments.dart';

/// A place the menu opens.
enum MenuPlace { charts, routes, tracks, marks, anchor, settings }

/// A row the menu shows among its own places: one per panel a plugin
/// offers. [id] keys the row (`menuExtra_<id>`); [icon] is the plugin's.
typedef MenuExtra = ({
  String id,
  String label,
  IconData icon,
  VoidCallback onTap,
});

class MainMenu extends StatelessWidget {
  const MainMenu({
    super.key,
    required this.mode,
    required this.onSetMode,
    required this.recording,
    required this.showAnchor,
    required this.anchorArmed,
    required this.showCharts,
    required this.onPlace,
    this.extras = const [],
    this.auto = false,
    this.hand,
    this.onFollowSun,
    this.colourLine,
    this.columns = false,
  });

  /// Two columns of rows, the left filled first: a phone on its side.
  final bool columns;

  /// As [MenuColours].
  final bool auto;
  final ColourModeDto? hand;
  final VoidCallback? onFollowSun;
  final String? colourLine;

  final ColourModeDto mode;
  final ValueChanged<ColourModeDto> onSetMode;
  final bool recording;

  /// Whether an Anchor row shows: only where the watch may run. It is never
  /// off; the page itself asks for what it needs.
  final bool showAnchor;
  final bool anchorArmed;

  /// Whether a Charts row shows (wide windows).
  final bool showCharts;
  final ValueChanged<MenuPlace> onPlace;

  /// Rows before Settings (plugin panels), in this order.
  final List<MenuExtra> extras;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    // The theme's red (night red in Night), not the scheme's error colour.
    final red = theme.extension<DhruvaColors>()?.mob ?? theme.colorScheme.error;

    return SafeArea(
      // With a row's own padding, the icons stand on the page's margin.
      child: Padding(
        padding: EdgeInsets.symmetric(
          horizontal: sizes.pagePad - sizes.gapSmall,
          // On its side every bit of height counts.
          vertical: columns ? 0 : sizes.gapSmall,
        ),
        child: LayoutBuilder(
          builder: (context, box) {
            // Where a word would break, the arrows go first, then the icons.
            final word = _longestWord(context);
            // A picture and the gap beside it.
            final picture = sizes.icon + sizes.gapSmall;
            final room = box.maxWidth / (columns ? 2 : 1) - 2 * sizes.gapSmall;
            final arrow = word <= room - 2 * picture;
            final pictures = arrow || word <= room - picture;

            Widget row(
              Key key,
              IconData icon,
              String label,
              VoidCallback onTap, {
              String? subtitle,
              Widget? dot,
            }) => ListTile(
              key: key,
              // Close-set, so a narrow sheet still has room for the word.
              contentPadding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
              horizontalTitleGap: sizes.gapSmall,
              minLeadingWidth: 0,
              leading: pictures ? Icon(icon) : null,
              title: Text(label),
              subtitle: subtitle == null ? null : Text(subtitle),
              trailing: dot == null && !arrow
                  ? null
                  : Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        ?dot,
                        if (dot != null && arrow)
                          SizedBox(width: sizes.gapSmall),
                        if (arrow) const Icon(Icons.chevron_right),
                      ],
                    ),
              onTap: onTap,
            );

            Widget place(
              MenuPlace p,
              IconData icon, {
              String? subtitle,
              Widget? dot,
            }) => row(
              Key('menuPlace_${p.name}'),
              icon,
              _labels[p]!,
              () => onPlace(p),
              subtitle: subtitle,
              dot: dot,
            );

            final rows = [
              if (showCharts) place(MenuPlace.charts, Icons.map),
              place(MenuPlace.routes, Icons.route),
              place(
                MenuPlace.tracks,
                Icons.timeline,
                dot: recording
                    ? _dot(const Key('tracksDot'), red, sizes)
                    : null,
              ),
              place(MenuPlace.marks, Icons.place),
              if (showAnchor)
                place(
                  MenuPlace.anchor,
                  Icons.anchor,
                  subtitle: anchorArmed ? 'Watch on' : null,
                ),
              for (final x in extras)
                row(Key('menuExtra_${x.id}'), x.icon, x.label, x.onTap),
              place(MenuPlace.settings, Icons.settings),
            ];
            final half = (rows.length + 1) ~/ 2;

            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (columns)
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      for (final column in [
                        rows.sublist(0, half),
                        rows.sublist(half),
                      ])
                        Expanded(child: Column(children: column)),
                    ],
                  )
                else
                  ...rows,
                SizedBox(height: sizes.gapSmall),
                // In Compact on the margin too; Comfortable keeps the
                // width, for a phone with large text.
                Padding(
                  key: const Key('menuColourChoices'),
                  padding: EdgeInsets.symmetric(
                    horizontal: sizes.isCompact ? sizes.gapSmall : 0,
                  ),
                  child: MenuColours(
                    mode: mode,
                    onSetMode: onSetMode,
                    auto: auto,
                    hand: hand,
                    onFollowSun: onFollowSun,
                    line: colourLine,
                  ),
                ),
              ],
            );
          },
        ),
      ),
    );
  }

  static const _labels = {
    MenuPlace.charts: 'Charts',
    MenuPlace.routes: 'Routes',
    MenuPlace.tracks: 'Tracks',
    MenuPlace.marks: 'Marks',
    MenuPlace.anchor: 'Anchor',
    MenuPlace.settings: 'Settings',
  };

  /// The width of the longest word the rows show.
  double _longestWord(BuildContext context) {
    final style =
        ListTileTheme.of(context).titleTextStyle ??
        Theme.of(context).textTheme.bodyLarge;
    var width = 0.0;
    for (final label in [
      for (final MapEntry(:key, :value) in _labels.entries)
        if ((key != MenuPlace.charts || showCharts) &&
            (key != MenuPlace.anchor || showAnchor))
          value,
      for (final x in extras) x.label,
    ]) {
      final painter = TextPainter(
        text: TextSpan(text: label, style: style),
        textDirection: Directionality.of(context),
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      width = math.max(width, painter.minIntrinsicWidth);
      painter.dispose();
    }
    return width;
  }

  Widget _dot(Key key, Color colour, DhruvaSizes sizes) => Container(
    key: key,
    width: sizes.gapSmall * 1.5,
    height: sizes.gapSmall * 1.5,
    decoration: BoxDecoration(color: colour, shape: BoxShape.circle),
  );
}

/// The colour choice at the bottom of the menu, and with Auto on the line
/// that says what shows and until when.
class MenuColours extends StatelessWidget {
  const MenuColours({
    super.key,
    required this.mode,
    required this.onSetMode,
    this.auto = false,
    this.hand,
    this.onFollowSun,
    this.line,
  });

  final ColourModeDto mode;
  final ValueChanged<ColourModeDto> onSetMode;

  /// Auto colours is on: an Auto choice comes first.
  final bool auto;

  /// With [auto], the colour picked by hand; null for Auto.
  final ColourModeDto? hand;
  final VoidCallback? onFollowSun;
  final String? line;

  static const _modes = [
    (ColourModeDto.day, 'colourChoice_day', 'Day'),
    (ColourModeDto.dusk, 'colourChoice_dusk', 'Dusk'),
    (ColourModeDto.night, 'colourChoice_night', 'Night'),
  ];

  @override
  Widget build(BuildContext context) {
    if (!auto) {
      return Segments<ColourModeDto>(
        value: mode,
        choices: _modes,
        onChanged: onSetMode,
      );
    }
    final text = line;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Segments<ColourModeDto?>(
          value: hand,
          choices: const [(null, 'colourChoice_auto', 'Auto'), ..._modes],
          onChanged: (m) => m == null ? onFollowSun?.call() : onSetMode(m),
        ),
        if (text != null) ...[
          SizedBox(height: DhruvaSizes.of(context).gapSmall),
          Text(
            text,
            key: const Key('menuColourLine'),
            textAlign: TextAlign.center,
            style: Theme.of(context).textTheme.bodyMedium,
          ),
        ],
      ],
    );
  }
}
