// SPDX-License-Identifier: GPL-3.0-or-later

/// The chart's menu: big action buttons, the Day | Dusk | Night choice, and
/// one row for each place.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/segments.dart';

/// A place the menu opens.
enum MenuPlace { charts, marks, routes, tracks, settings }

/// A row the menu shows after its own places: one per panel a plugin
/// offers. [id] keys the row (`menuExtra_<id>`).
typedef MenuExtra = ({String id, String label, VoidCallback onTap});

/// How the Drop anchor button shows.
enum AnchorButton { hidden, needsBoatGps, ready, armed }

/// The state of the anchor button. Not allowed on this device: hidden. A
/// watch already armed: armed. Without a boat GPS (or when that is not
/// known): needs one. Otherwise ready.
AnchorButton anchorButtonFor({
  required bool allowedHere,
  required bool? boatGps,
  required bool armed,
}) {
  if (!allowedHere) return AnchorButton.hidden;
  if (armed) return AnchorButton.armed;
  if (boatGps != true) return AnchorButton.needsBoatGps;
  return AnchorButton.ready;
}

const needsBoatGpsText = 'Needs a boat GPS (Settings › GPS)';

class MainMenu extends StatelessWidget {
  const MainMenu({
    super.key,
    required this.mode,
    required this.onSetMode,
    required this.recording,
    required this.onMarkHere,
    this.noPosition = false,
    required this.onToggleTrack,
    required this.onNewRoute,
    required this.anchor,
    required this.onAnchor,
    required this.showCharts,
    required this.onPlace,
    this.extras = const [],
  });

  final ColourModeDto mode;
  final ValueChanged<ColourModeDto> onSetMode;
  final bool recording;

  /// Null: no Mark here button.
  final VoidCallback? onMarkHere;

  /// No current position: Mark here and Start track are off, with one line
  /// under the buttons that says why. A recording can still be stopped.
  final bool noPosition;
  final VoidCallback onToggleTrack;
  final VoidCallback onNewRoute;
  final AnchorButton anchor;
  final VoidCallback onAnchor;

  /// Whether a Charts row shows (wide windows).
  final bool showCharts;
  final ValueChanged<MenuPlace> onPlace;

  /// Rows after Settings (plugin panels), in this order.
  final List<MenuExtra> extras;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final scheme = theme.colorScheme;
    // The theme's red (night red in Night), not the scheme's error colour.
    final red = theme.extension<DhruvaColors>()?.mob ?? scheme.error;
    final grey = scheme.onSurface.withValues(alpha: 0.7);

    Widget cell(
      Key key,
      IconData icon,
      String label,
      VoidCallback? onTap, {
      String? note,
      Widget? dot,
    }) => Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          height: sizes.bigButton,
          child: OutlinedButton(
            key: key,
            onPressed: onTap,
            style: OutlinedButton.styleFrom(
              minimumSize: Size(sizes.tapFloor, sizes.bigButton),
              padding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
            ),
            child: FittedBox(
              fit: BoxFit.scaleDown,
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (dot != null) ...[dot, SizedBox(width: sizes.gapSmall)],
                  Icon(icon),
                  SizedBox(width: sizes.gapSmall),
                  Text(label, maxLines: 1),
                ],
              ),
            ),
          ),
        ),
        if (note != null)
          Padding(
            padding: EdgeInsets.only(top: sizes.gapSmall),
            child: Text(
              note,
              textAlign: TextAlign.center,
              style: theme.textTheme.bodyMedium?.copyWith(color: grey),
            ),
          ),
      ],
    );

    final cells = <Widget>[
      if (onMarkHere != null)
        cell(
          const Key('menuMarkHere'),
          Icons.add_location_alt,
          'Mark here',
          noPosition ? null : onMarkHere,
        ),
      cell(
        const Key('menuTrack'),
        recording ? Icons.stop_circle : Icons.timeline,
        recording ? 'Stop track · recording' : 'Start track',
        noPosition && !recording ? null : onToggleTrack,
        dot: recording ? _dot(const Key('trackDot'), red, sizes) : null,
      ),
      cell(const Key('menuNewRoute'), Icons.route, 'New route', onNewRoute),
      if (anchor != AnchorButton.hidden)
        cell(
          const Key('menuAnchor'),
          Icons.anchor,
          anchor == AnchorButton.armed ? 'Anchor watch on' : 'Drop anchor',
          anchor == AnchorButton.needsBoatGps ? null : onAnchor,
          note: anchor == AnchorButton.needsBoatGps ? needsBoatGpsText : null,
        ),
    ];

    Widget place(MenuPlace p, IconData icon, String label, {Widget? dot}) =>
        ListTile(
          key: Key('menuPlace_${p.name}'),
          // Close-set, so a narrow sheet still has room for the word.
          contentPadding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
          horizontalTitleGap: sizes.gapSmall,
          minLeadingWidth: 0,
          leading: Icon(icon),
          title: Text(label),
          trailing: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (dot != null) ...[dot, SizedBox(width: sizes.gapSmall)],
              const Icon(Icons.chevron_right),
            ],
          ),
          onTap: () => onPlace(p),
        );

    final places = <Widget>[
      if (showCharts) place(MenuPlace.charts, Icons.map, 'Charts'),
      place(MenuPlace.marks, Icons.place, 'Marks'),
      place(MenuPlace.routes, Icons.route, 'Routes'),
      place(
        MenuPlace.tracks,
        Icons.timeline,
        'Tracks',
        dot: recording ? _dot(const Key('tracksDot'), red, sizes) : null,
      ),
      place(MenuPlace.settings, Icons.settings, 'Settings'),
      for (final x in extras)
        ListTile(
          key: Key('menuExtra_${x.id}'),
          contentPadding: EdgeInsets.symmetric(horizontal: sizes.gapSmall),
          horizontalTitleGap: sizes.gapSmall,
          minLeadingWidth: 0,
          leading: const Icon(Icons.extension),
          title: Text(x.label),
          trailing: const Icon(Icons.chevron_right),
          onTap: x.onTap,
        ),
    ];

    // On a short screen (a phone held sideways) the place rows come first:
    // the sheet scrolls, and they must be in view when it opens.
    final short = MediaQuery.sizeOf(context).height < sizes.shortScreen;

    return SafeArea(
      child: Padding(
        padding: EdgeInsets.all(sizes.gapSmall),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (short) ...places,
            if (short) SizedBox(height: sizes.gapSmall),
            LayoutBuilder(
              builder: (context, box) {
                // As many buttons across as fit at the least width; a
                // single 3-and-1 split is made 2-and-2.
                var cols =
                    ((box.maxWidth + sizes.gapSmall) /
                            (sizes.menuButtonMinWidth + sizes.gapSmall))
                        .floor()
                        .clamp(1, cells.length);
                if (cols == 3 && cells.length == 4) cols = 2;
                final w = (box.maxWidth - sizes.gapSmall * (cols - 1)) / cols;
                return Wrap(
                  spacing: sizes.gapSmall,
                  runSpacing: sizes.gapSmall,
                  children: [
                    for (final c in cells) SizedBox(width: w, child: c),
                  ],
                );
              },
            ),
            if (noPosition && (onMarkHere != null || !recording))
              Padding(
                padding: EdgeInsets.only(top: sizes.gapSmall),
                child: Text(
                  onMarkHere == null
                      ? 'Start track needs GPS.'
                      : recording
                      ? 'Mark here needs GPS.'
                      : 'Mark here and Start track need GPS.',
                  key: const Key('menuNeedsGps'),
                  textAlign: TextAlign.center,
                  style: theme.textTheme.bodyMedium?.copyWith(color: grey),
                ),
              ),
            SizedBox(height: sizes.gapSmall * 2),
            Segments<ColourModeDto>(
              value: mode,
              choices: const [
                (ColourModeDto.day, 'colourChoice_day', 'Day'),
                (ColourModeDto.dusk, 'colourChoice_dusk', 'Dusk'),
                (ColourModeDto.night, 'colourChoice_night', 'Night'),
              ],
              onChanged: onSetMode,
            ),
            if (!short) ...[SizedBox(height: sizes.gapSmall), ...places],
          ],
        ),
      ),
    );
  }

  Widget _dot(Key key, Color colour, DhruvaSizes sizes) => Container(
    key: key,
    width: sizes.gapSmall * 1.5,
    height: sizes.gapSmall * 1.5,
    decoration: BoxDecoration(color: colour, shape: BoxShape.circle),
  );
}
