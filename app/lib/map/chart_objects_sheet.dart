// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../plugins/field_format.dart';
import '../plugins/place_pick.dart' show PickedPlaceResult;
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import '../widgets/position_text.dart';

/// The sheet of what a tap on a vector chart found: the cell, a warning if
/// the cell may be out of date, and one expandable row per object. It is
/// never taller than [DhruvaSizes.sheetMaxScreenFraction] of the screen,
/// so the strips and the SIMULATOR banner stay in view; a long list
/// scrolls inside it.
///
/// [onAdjust] opens the position-offset screen for a CM93 area; with none,
/// the area headers have no Adjust button.
///
/// [fields] is what the fields plugins show say at the tapped point, one
/// block under each plugin's name. They sit above the chart objects; with no
/// vector chart under the tap either, and no block, there is no sheet.
///
/// [offers] is what plugins offer for a tap outside all they show, with its
/// own room across.
///
/// [places] are the buttons plugins have on a tapped place; they are first,
/// under what [place] says they are for: the mark's name and its position,
/// or the position alone. A press closes the sheet and then calls [onPlace].
Future<void> showChartObjectsSheet(
  BuildContext context,
  ObjectsAtDto found, {
  void Function(Cm93AreaDto)? onAdjust,
  List<(String, FieldBlock)> fields = const [],
  Widget Function(BuildContext sheet, double width)? offers,
  List<PlaceButtonDto> places = const [],
  PickedPlaceResult? place,
  void Function(PlaceButtonDto button)? onPlace,
  void Function(Rect sheet)? onCovers,
}) {
  final cell = found.cell;
  if (!hasChartObjectsSheet(
    found,
    fields: fields,
    offers: offers != null,
    places: places.isNotEmpty,
  )) {
    return Future.value();
  }
  final maxHeight =
      MediaQuery.sizeOf(context).height *
      DhruvaSizes.of(context).sheetMaxScreenFraction;
  return showDhruvaSheet<void>(
    bodyScrolls: true,
    // The chart stays as it is behind: the tapped spot is marked on it.
    barrierColor: const Color(0x00000000),
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(maxHeight: maxHeight),
    builder: (sheet) => _Covers(
      onCovers: onCovers,
      child: ChartObjectsSheet(
        cell: cell,
        objects: found.objects,
        areas: found.areas,
        onAdjust: onAdjust,
        fields: fields,
        offers: offers,
        places: places,
        place: place,
        onPlace: onPlace,
      ),
    ),
  );
}

/// Whether a tap that found this has anything to show.
bool hasChartObjectsSheet(
  ObjectsAtDto found, {
  required List<(String, FieldBlock)> fields,
  required bool offers,
  bool places = false,
}) => found.cell != null || fields.isNotEmpty || offers || places;

/// Says, once laid out, what part of the screen the bottom sheet around
/// [child] will cover when it has slid in. Says nothing outside one.
class _Covers extends StatefulWidget {
  const _Covers({required this.onCovers, required this.child});

  final void Function(Rect sheet)? onCovers;
  final Widget child;

  @override
  State<_Covers> createState() => _CoversState();
}

class _CoversState extends State<_Covers> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      final sheet = context.findAncestorStateOfType<State<BottomSheet>>();
      final box = sheet?.context.findRenderObject();
      if (box is! RenderBox || !box.hasSize) return;
      final screen = MediaQuery.sizeOf(context).height;
      // It slides up from below, so only its height and sides are final.
      widget.onCovers?.call(
        Rect.fromLTWH(
          box.localToGlobal(Offset.zero).dx,
          screen - box.size.height,
          box.size.width,
          box.size.height,
        ),
      );
    });
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

class ChartObjectsSheet extends StatelessWidget {
  const ChartObjectsSheet({
    super.key,
    required this.cell,
    required this.objects,
    this.areas = const [],
    this.onAdjust,
    this.fields = const [],
    this.offers,
    this.places = const [],
    this.place,
    this.onPlace,
  });

  final Widget Function(BuildContext sheet, double width)? offers;
  final List<PlaceButtonDto> places;
  final PickedPlaceResult? place;
  final void Function(PlaceButtonDto button)? onPlace;

  /// The chart cell under the tap; null when only the fields have
  /// something to say.
  final CellSummaryDto? cell;

  /// The plugin's name and what its fields say, above the objects.
  final List<(String, FieldBlock)> fields;
  final List<ChartObjectDto> objects;
  final List<Cm93AreaDto> areas;
  final void Function(Cm93AreaDto)? onAdjust;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final cell = this.cell;
    final warning = cell?.warning;
    final scale = cell?.scale;
    final sourceLabel = cell?.sourceLabel;
    // Objects with no area first (as today), then one group per area.
    bool inArea(ChartObjectDto o) {
      final i = o.areaIndex;
      return i != null && i >= 0 && i < areas.length;
    }

    final ungrouped = [
      for (final o in objects)
        if (!inArea(o)) o,
    ];
    final heading = <Widget>[
      if (cell != null) ...[
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 24),
          child: Text('Chart objects', style: theme.textTheme.headlineSmall),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(24, 4, 24, 8),
          child: Text(
            sourceLabel ??
                '${cell.name} · edition ${cell.edition}'
                    ' · update ${cell.update}'
                    ' · ${scale == null ? 'scale unknown' : '1:$scale'}',
            style: theme.textTheme.bodyMedium,
          ),
        ),
      ],
      if (warning != null)
        Padding(
          padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
          child: Text(
            warning,
            style: theme.textTheme.bodyMedium?.copyWith(
              color: theme.colorScheme.error,
            ),
          ),
        ),
    ];
    final rows = <Widget>[
      for (final o in ungrouped)
        _ObjectRow(object: o, rowHeight: sizes.sheetRow),
      for (var i = 0; i < areas.length; i++) ...[
        if (objects.any((o) => o.areaIndex == i)) ...[
          _AreaHeader(area: areas[i], onAdjust: onAdjust),
          for (final o in objects)
            if (o.areaIndex == i)
              _ObjectRow(object: o, rowHeight: sizes.sheetRow),
        ],
      ],
    ];
    return SafeArea(
      child: fields.isEmpty && offers == null && places.isEmpty
          ? Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                ...heading,
                Flexible(child: ListView(shrinkWrap: true, children: rows)),
              ],
            )
          // With field values or buttons the whole sheet is one list: it
          // scrolls together, so a short sheet never squeezes the objects
          // out.
          : ListView(
              shrinkWrap: true,
              children: [
                if (place case final place? when places.isNotEmpty)
                  _PlaceHead(place: place),
                if (places.isNotEmpty)
                  PlaceButtons(
                    buttons: places,
                    onPress: (b) => onPlace?.call(b),
                  ),
                if (offers case final offers?)
                  Padding(
                    padding: EdgeInsets.fromLTRB(24, 0, 24, sizes.gap),
                    child: LayoutBuilder(
                      builder: (context, box) => Align(
                        alignment: Alignment.centerLeft,
                        child: offers(context, box.maxWidth),
                      ),
                    ),
                  ),
                for (final (name, block) in fields)
                  _FieldsHere(name: name, block: block),
                ...heading,
                ...rows,
              ],
            ),
    );
  }
}

/// A position as the sheet of a place writes it.
String placePositionText(LatLonDto p) =>
    '${formatLat(p.lat)} ${formatLon(p.lon)}';

/// Where the place buttons are for: the mark's name with its position under
/// it, or the position alone.
class _PlaceHead extends StatelessWidget {
  const _PlaceHead({required this.place});

  final PickedPlaceResult place;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final name = place.name;
    final position = placePositionText(place.at);
    return Padding(
      padding: EdgeInsets.fromLTRB(24, 0, 24, sizes.gap),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            name ?? position,
            key: const Key('placeHead'),
            // A very long name must not push the buttons far away.
            maxLines: 3,
            overflow: TextOverflow.ellipsis,
            style: theme.textTheme.headlineSmall,
          ),
          if (name != null)
            Text(
              position,
              key: const Key('placePosition'),
              style: theme.textTheme.titleMedium,
            ),
        ],
      ),
    );
  }
}

/// The buttons plugins have on a tapped place, one under the other, at the
/// top of a tap's sheet. A press closes the sheet first.
class PlaceButtons extends StatelessWidget {
  const PlaceButtons({super.key, required this.buttons, required this.onPress});

  final List<PlaceButtonDto> buttons;
  final void Function(PlaceButtonDto button) onPress;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    return Padding(
      padding: EdgeInsets.fromLTRB(24, 0, 24, sizes.gap),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: sizes.gapSmall,
        children: [
          for (final b in buttons)
            FilledButton(
              key: Key('placeButton_${b.plugin}_${b.command}'),
              style: FilledButton.styleFrom(
                // Desktop density must not shrink the tap target.
                visualDensity: VisualDensity.standard,
                minimumSize: Size(sizes.buttonMinWidth, sizes.button),
              ),
              onPressed: () {
                // Not twice: a second pop would take the page below.
                if (ModalRoute.of(context)?.isCurrent != true) return;
                Navigator.of(context).pop();
                onPress(b);
              },
              child: Text(b.title, textAlign: TextAlign.center),
            ),
        ],
      ),
    );
  }
}

/// Under the plugin's name, one line for each thing, "what · value", then
/// the model and run once at the foot. Directions are true; wind and waves
/// are where they come from, a current where it goes.
class _FieldsHere extends StatelessWidget {
  const _FieldsHere({required this.name, required this.block});

  final String name;
  final FieldBlock block;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    return Padding(
      key: Key('fieldsHere_${block.plugin}'),
      padding: EdgeInsets.fromLTRB(24, 0, 24, sizes.gapSmall),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(name, style: theme.textTheme.headlineSmall),
          SizedBox(height: sizes.gapSmall),
          for (final l in block.lines)
            Padding(
              padding: EdgeInsets.symmetric(vertical: sizes.shortGap),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.baseline,
                textBaseline: TextBaseline.alphabetic,
                children: [
                  SizedBox(
                    width: sizes.tile * 1.6,
                    child: Text(l.label, style: theme.textTheme.bodyMedium),
                  ),
                  Expanded(
                    child: Text(
                      l.value,
                      key: Key('fieldValue_${l.label}'),
                      style: theme.textTheme.titleMedium,
                    ),
                  ),
                ],
              ),
            ),
          SizedBox(height: sizes.shortGap),
          for (final f in block.footers)
            Text(
              f,
              key: const Key('fieldsFooter'),
              style: theme.textTheme.bodySmall,
            ),
        ],
      ),
    );
  }
}

class _ObjectRow extends StatelessWidget {
  const _ObjectRow({required this.object, required this.rowHeight});

  final ChartObjectDto object;
  final double rowHeight;

  @override
  Widget build(BuildContext context) {
    final name = object.name;
    final text = object.text;
    return ListTileTheme(
      data: ListTileTheme.of(context).copyWith(minTileHeight: rowHeight),
      child: ExpansionTile(
        // The class name goes in the title, not in `subtitle`: a ListTile
        // with a subtitle ignores its minimum height.
        title: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(name ?? object.className),
            if (name != null)
              Text(
                object.className,
                style: Theme.of(context).textTheme.bodySmall,
              ),
          ],
        ),
        shape: const Border(),
        collapsedShape: const Border(),
        childrenPadding: const EdgeInsets.symmetric(horizontal: 16),
        expandedAlignment: Alignment.centerLeft,
        children: [
          for (final a in object.attributes)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 2),
              child: Text('${a.name}: ${a.value}'),
            ),
          if (text != null)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 2),
              child: Text(text),
            ),
          const SizedBox(height: 8),
        ],
      ),
    );
  }
}

/// `30 m E, 20 m S` for an offset, rounded to whole metres with a zero
/// axis left out; null when both axes round to zero.
String? offsetText(double eastM, double northM) {
  final e = eastM.round();
  final n = northM.round();
  final parts = [
    if (e != 0) '${e.abs()} m ${e > 0 ? 'E' : 'W'}',
    if (n != 0) '${n.abs()} m ${n > 0 ? 'N' : 'S'}',
  ];
  return parts.isEmpty ? null : parts.join(', ');
}

/// The header of one CM93 area: its name and scale, the chart's own WGS 84
/// shift and the user's offset when there are any, and Adjust position.
class _AreaHeader extends StatelessWidget {
  const _AreaHeader({required this.area, required this.onAdjust});

  final Cm93AreaDto area;
  final void Function(Cm93AreaDto)? onAdjust;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final adjusted = offsetText(area.eastM, area.northM);
    final we = area.wgsEastM;
    final wn = area.wgsNorthM;
    final wgs = (we == null || wn == null) ? null : offsetText(we, wn);
    final onAdjust = this.onAdjust;
    return Padding(
      padding: EdgeInsets.symmetric(
        horizontal: sizes.pagePad,
        vertical: sizes.gapSmall,
      ),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'CM93 area ${area.label} · 1:${area.scale}',
                  style: theme.textTheme.titleMedium,
                ),
                if (adjusted != null)
                  Text(
                    'Position adjusted by you: $adjusted',
                    style: theme.textTheme.bodyMedium,
                  ),
                if (wgs != null)
                  Text(
                    "Chart's own WGS 84 shift: $wgs",
                    style: theme.textTheme.bodyMedium,
                  ),
              ],
            ),
          ),
          if (onAdjust != null) ...[
            SizedBox(width: sizes.gapSmall),
            OutlinedButton(
              style: OutlinedButton.styleFrom(
                // Desktop density must not shrink the tap target.
                visualDensity: VisualDensity.standard,
                minimumSize: Size(sizes.smallButton, sizes.smallButton),
              ),
              onPressed: () => onAdjust(area),
              child: const Text('Adjust position'),
            ),
          ],
        ],
      ),
    );
  }
}
