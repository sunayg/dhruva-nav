// SPDX-License-Identifier: GPL-3.0-or-later

/// The chart's menu: big action buttons, the Day | Dusk | Night choice, and
/// one row for each place.
library;

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/segments.dart';

/// A place the menu opens.
enum MenuPlace { charts, marks, routes, tracks, settings }

/// A row the menu shows after its own places: one per panel a plugin
/// offers. [id] keys the row (`menuExtra_<id>`); [icon] is the plugin's.
typedef MenuExtra = ({
  String id,
  String label,
  IconData icon,
  VoidCallback onTap,
});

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

const needsBoatGpsText = 'Needs a fixed boat GPS. Set in Settings, GPS.';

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

    final actions = <_Action>[
      if (onMarkHere != null)
        _Action(
          const Key('menuMarkHere'),
          Icons.add_location_alt,
          'Mark here',
          noPosition ? null : onMarkHere,
        ),
      _Action(
        const Key('menuTrack'),
        recording ? Icons.stop_circle : Icons.timeline,
        recording ? 'Stop track' : 'Start track',
        noPosition && !recording ? null : onToggleTrack,
        dot: recording ? _dot(const Key('trackDot'), red, sizes) : null,
      ),
      _Action(const Key('menuNewRoute'), Icons.route, 'New route', onNewRoute),
      if (anchor != AnchorButton.hidden)
        _Action(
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
          leading: Icon(x.icon),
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
            _ActionButtons(actions),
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

/// One of the menu's action buttons.
class _Action {
  const _Action(
    this.key,
    this.icon,
    this.label,
    this.onTap, {
    this.note,
    this.dot,
  });

  final Key key;
  final IconData icon;
  final String label;
  final VoidCallback? onTap;

  /// Why the button is off, under it.
  final String? note;
  final Widget? dot;
}

/// The action buttons. In one row, the icon over the label, where every
/// label fits so in two lines at most with no word broken. Else (large
/// text, a very narrow window) they wrap, the icon beside the label, with
/// as few buttons across as the labels need. A label is never cut.
class _ActionButtons extends StatelessWidget {
  const _ActionButtons(this.actions);

  final List<_Action> actions;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final theme = Theme.of(context);
      final sizes = DhruvaSizes.of(context);
      final gap = sizes.gapSmall;
      final style =
          theme.outlinedButtonTheme.style?.textStyle?.resolve({}) ??
          theme.textTheme.labelLarge;
      final scaler = MediaQuery.textScalerOf(context);

      double widthOf(int cols) => (box.maxWidth - gap * (cols - 1)) / cols;

      /// The height of the tallest label [room] wide, or null if one needs
      /// more than two lines there, or a broken word.
      double? labels(double Function(_Action) room) {
        var height = 0.0;
        var fits = true;
        for (final a in actions) {
          final painter = TextPainter(
            text: TextSpan(text: a.label, style: style),
            textDirection: Directionality.of(context),
            textScaler: scaler,
          )..layout();
          final wide = room(a);
          if (painter.minIntrinsicWidth > wide) fits = false;
          painter.layout(maxWidth: wide > 0 ? wide : 0);
          if (painter.computeLineMetrics().length > 2) fits = false;
          if (painter.height > height) height = painter.height;
          painter.dispose();
        }
        return fits ? height : null;
      }

      // Inside a button: its padding and its border.
      final inside = 2 * gap + 2;
      final n = actions.length;
      final one = widthOf(n) >= sizes.menuSquareMinWidth
          ? labels((_) => widthOf(n) - inside)
          : null;
      final stacked = one != null;

      var cols = n;
      var height = sizes.bigButton;
      if (one != null) {
        height = math.max(height, one + sizes.icon + gap + inside);
      } else {
        // As many across as fit at the least width; a single 3-and-1
        // split is made 2-and-2.
        cols = ((box.maxWidth + gap) / (sizes.menuButtonMinWidth + gap))
            .floor()
            .clamp(1, n);
        if (cols == 3 && n == 4) cols = 2;
        // What the icon (and the recording dot) take beside the label.
        double room(_Action a) =>
            widthOf(cols) -
            inside -
            sizes.icon -
            gap -
            (a.dot == null ? 0 : sizes.gapSmall * 2.5);
        var text = labels(room);
        while (text == null && cols > 1) {
          cols--;
          text = labels(room);
        }
        if (text != null) height = math.max(height, text + inside);
      }

      return Wrap(
        spacing: gap,
        runSpacing: gap,
        children: [
          for (final a in actions)
            SizedBox(
              width: widthOf(cols),
              child: _button(context, a, stacked: stacked, height: height),
            ),
        ],
      );
    },
  );

  Widget _button(
    BuildContext context,
    _Action a, {
    required bool stacked,
    required double height,
  }) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final note = a.note;
    final dot = a.dot;
    final icon = Icon(a.icon, size: sizes.icon);
    final label = Text(a.label, textAlign: TextAlign.center);
    final mark = dot == null
        ? icon
        : Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              dot,
              SizedBox(width: sizes.gapSmall),
              icon,
            ],
          );
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        OutlinedButton(
          key: a.key,
          onPressed: a.onTap,
          style: OutlinedButton.styleFrom(
            minimumSize: Size(sizes.tapFloor, height),
            padding: EdgeInsets.symmetric(
              horizontal: sizes.gapSmall,
              vertical: sizes.shortGap,
            ),
            visualDensity: VisualDensity.standard,
            shape: stacked
                ? RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(sizes.gapLarge),
                  )
                : null,
          ),
          child: stacked
              ? Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    mark,
                    SizedBox(height: sizes.gapSmall),
                    label,
                  ],
                )
              : Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    mark,
                    SizedBox(width: sizes.gapSmall),
                    Flexible(child: label),
                  ],
                ),
        ),
        if (note != null)
          Padding(
            padding: EdgeInsets.only(top: sizes.gapSmall),
            child: Text(
              note,
              textAlign: TextAlign.center,
              style: theme.textTheme.bodyMedium?.copyWith(
                color: theme.colorScheme.onSurface.withValues(alpha: 0.7),
              ),
            ),
          ),
      ],
    );
  }
}
