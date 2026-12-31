// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../plugins/field_format.dart';
import '../plugins/place_fields.dart';
import '../plugins/place_pick.dart' show PickedPlaceResult;
import '../layout/sidebar.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';
import '../widgets/position_text.dart';

/// The sheet of what a tap on a vector chart found: warnings about the chart
/// itself, the object the tap was for (its name, its light and the depth
/// there; in open water the depth is the title) and everything else under a
/// folded Details. It is never taller than [DhruvaSizes.sheetMaxScreenFraction] of the screen,
/// so the strips and the SIMULATOR banner stay in view; a long list
/// scrolls inside it.
///
/// [onAdjust] opens the position-offset screen for a CM93 area; with none,
/// the area headers have no Adjust button.
///
/// [fields] is what the fields plugins show say at the tapped point, one
/// block under each plugin's name. They sit above the chart objects; with no
/// vector chart under the tap either, and no block, there is no sheet. The
/// blocks may change while it is open (the chart time moved).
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
  ValueListenable<NamedFieldBlocks> fields = const NoFields(),
  Widget Function(BuildContext sheet, double width)? offers,
  List<PlaceButtonDto> places = const [],
  PickedPlaceResult? place,
  void Function(PlaceButtonDto button)? onPlace,
  void Function(Rect sheet)? onCovers,
}) {
  final cell = found.cell;
  if (!hasChartObjectsSheet(
    found,
    fields: fields.value,
    offers: offers != null,
    places: places.isNotEmpty,
  )) {
    return Future.value();
  }
  final maxHeight =
      MediaQuery.sizeOf(context).height *
      DhruvaSizes.of(context).sheetMaxScreenFraction;
  return showDhruvaSheet<void>(
    title: chartObjectsTitle(found),
    bodyScrolls: true,
    // The chart stays as it is behind: the tapped spot is marked on it.
    barrierColor: const Color(0x00000000),
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(maxHeight: maxHeight),
    builder: (sheet) => SheetCovers(
      onCovers: onCovers,
      child: ChartObjectsSheet(
        cell: cell,
        objects: found.objects,
        main: found.main,
        depthMinM: found.depthMinM,
        depthMaxM: found.depthMaxM,
        areas: found.areas,
        onAdjust: onAdjust,
        fields: fields,
        offers: offers,
        places: places,
        place: place,
        onPlace: onPlace,
        title: chartObjectsTitle(found),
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

/// The object the tap was for; null in open water.
ChartObjectDto? mainObjectOf(List<ChartObjectDto> objects, int? i) =>
    i != null && i >= 0 && i < objects.length ? objects[i] : null;

/// A wreck, a rock or an obstruction.
bool _isDanger(ChartObjectDto o) =>
    const {'WRECKS', 'UWTROC', 'OBSTRN'}.contains(o.classAcronym);

/// What an "Also here" notice adds after the object's name.
String _noticeDepth(ChartObjectDto o) {
  final sounding = o.soundingM;
  final level = o.waterLevel;
  final danger = _isDanger(o);
  return [
    if (sounding != null)
      ', ${depthText(sounding, sounding)}'
    else if (danger && o.depthUnknown)
      ', depth not known',
    if (danger && level != null) ', ${level.toLowerCase()}',
  ].join();
}

/// What a boat must not miss among [objects] besides [main]; null with
/// nothing.
String? alsoHereText(List<ChartObjectDto> objects, ChartObjectDto? main) {
  final notices = {
    for (final o in objects)
      if (o.notice && !identical(o, main))
        (o.name ?? o.kind ?? o.className) + _noticeDepth(o),
  };
  return notices.isEmpty ? null : 'Also here: ${notices.join('; ')}';
}

/// The object that heads the sheet: the one the tap was for, but never
/// plain land where there is water depth at the point.
ChartObjectDto? headObjectOf(
  List<ChartObjectDto> objects,
  int? i,
  double? depthMinM,
  double? depthMaxM,
) {
  final main = mainObjectOf(objects, i);
  final water = depthMinM != null && (depthMaxM ?? depthMinM) > 0;
  return water && main?.name == null && main?.classAcronym == 'LNDARE'
      ? null
      : main;
}

/// The sheet's title: the name (or what it is) of the object the tap was
/// for; in open water the depth.
String? chartObjectsTitle(ObjectsAtDto found) {
  if (found.cell == null) return null;
  final main = headObjectOf(
    found.objects,
    found.main,
    found.depthMinM,
    found.depthMaxM,
  );
  if (main != null) return main.name ?? main.kind ?? main.className;
  final minM = found.depthMinM;
  return minM == null ? null : depthText(minM, found.depthMaxM);
}

class ChartObjectsSheet extends StatefulWidget {
  const ChartObjectsSheet({
    super.key,
    required this.cell,
    required this.objects,
    this.main,
    this.depthMinM,
    this.depthMaxM,
    this.areas = const [],
    this.onAdjust,
    this.fields = const NoFields(),
    this.offers,
    this.places = const [],
    this.place,
    this.onPlace,
    this.title,
  });

  /// The sheet's title, so the place under it does not say it again.
  final String? title;

  final Widget Function(BuildContext sheet, double width)? offers;
  final List<PlaceButtonDto> places;
  final PickedPlaceResult? place;
  final void Function(PlaceButtonDto button)? onPlace;

  /// The chart cell under the tap; null when only the fields have
  /// something to say.
  final CellSummaryDto? cell;

  /// The plugin's name and what its fields say.
  final ValueListenable<NamedFieldBlocks> fields;
  final List<ChartObjectDto> objects;

  /// The index in [objects] of the one the tap was for; null in open water.
  final int? main;

  /// The depth at the point, as the engine gives it.
  final double? depthMinM;
  final double? depthMaxM;
  final List<Cm93AreaDto> areas;
  final void Function(Cm93AreaDto)? onAdjust;

  @override
  State<ChartObjectsSheet> createState() => _ChartObjectsSheetState();
}

class _ChartObjectsSheetState extends State<ChartObjectsSheet> {
  bool _details = false;

  /// Blocks were shown: with none left, the sheet says so.
  bool _hadFields = false;

  void _noteFields() {
    if (widget.fields.value.isNotEmpty) _hadFields = true;
  }

  @override
  void initState() {
    super.initState();
    _noteFields();
    widget.fields.addListener(_noteFields);
  }

  @override
  void didUpdateWidget(ChartObjectsSheet old) {
    super.didUpdateWidget(old);
    if (old.fields == widget.fields) return;
    old.fields.removeListener(_noteFields);
    widget.fields.addListener(_noteFields);
    _noteFields();
  }

  @override
  void dispose() {
    widget.fields.removeListener(_noteFields);
    super.dispose();
  }

  ChartObjectDto? get _main => headObjectOf(
    widget.objects,
    widget.main,
    widget.depthMinM,
    widget.depthMaxM,
  );

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final cell = widget.cell;
    return SafeArea(
      // One list: it scrolls together on a short screen or with large text.
      child: ValueListenableBuilder(
        valueListenable: widget.fields,
        builder: (context, fields, _) => _list(context, sizes, cell, fields),
      ),
    );
  }

  /// The sheet's list; its rows are built as they come into view.
  Widget _list(
    BuildContext context,
    DhruvaSizes sizes,
    CellSummaryDto? cell,
    NamedFieldBlocks fields,
  ) {
    final footers = [for (final (_, b) in fields) ...b.footers];
    return ListView(
      shrinkWrap: true,
      children: [
        if (cell != null) ...[
          // Under the title, which is in the sheet's header.
          ..._warnings(context, cell),
          ..._summary(context),
        ],
        for (final (name, block) in fields)
          _FieldsHere(name: name, block: block),
        if (fields.isEmpty && _hadFields)
          Padding(
            key: const Key('fieldsNone'),
            padding: EdgeInsets.fromLTRB(
              _side(context),
              0,
              _side(context),
              sizes.gapSmall,
            ),
            child: Text(
              'No data here at this time',
              style: Theme.of(context).textTheme.titleMedium,
            ),
          ),
        if (widget.places.isNotEmpty) ...[
          if (widget.place case final place?)
            _PlaceHead(place: place, title: widget.title),
          PlaceButtons(
            buttons: widget.places,
            onPress: (b) => widget.onPlace?.call(b),
          ),
        ],
        if (widget.offers case final offers?)
          Padding(
            padding: EdgeInsets.fromLTRB(
              _side(context),
              0,
              _side(context),
              sizes.gap,
            ),
            child: LayoutBuilder(
              builder: (context, box) => Align(
                alignment: Alignment.centerLeft,
                child: offers(context, box.maxWidth),
              ),
            ),
          ),
        if (cell != null || footers.isNotEmpty) ...[
          ListTile(
            key: const Key('chartDetails'),
            minTileHeight: sizes.sheetRow,
            contentPadding: EdgeInsets.symmetric(horizontal: _side(context)),
            title: const Text('Details'),
            trailing: Icon(_details ? Icons.expand_less : Icons.expand_more),
            onTap: () => setState(() => _details = !_details),
          ),
          if (_details) ...[
            for (final f in footers)
              Padding(
                padding: EdgeInsets.fromLTRB(
                  _side(context),
                  0,
                  _side(context),
                  sizes.gapSmall,
                ),
                child: Text(
                  f,
                  key: const Key('fieldsFooter'),
                  style: sizes.rowDetail(Theme.of(context).textTheme),
                ),
              ),
            if (cell != null) ..._detailRows(context, cell),
          ],
        ],
      ],
    );
  }

  /// What is wrong or particular about the chart itself.
  List<Widget> _warnings(BuildContext context, CellSummaryDto cell) {
    final theme = Theme.of(context);
    final warning = cell.warning;
    final areas = [
      for (var i = 0; i < widget.areas.length; i++)
        if (widget.objects.any((o) => o.areaIndex == i)) widget.areas[i],
    ];
    Widget line(String text, {Color? colour}) => Padding(
      padding: EdgeInsets.fromLTRB(_side(context), 0, _side(context), 8),
      child: Text(
        text,
        style: theme.textTheme.bodyMedium?.copyWith(color: colour),
      ),
    );
    return [
      if (warning != null) line(warning, colour: theme.colorScheme.error),
      if (cell.sourceLabel != null) line('CM93 chart, not official.'),
      for (final a in areas) ...[
        if (offsetText(a.eastM, a.northM) case final adjusted?)
          line(
            'Position adjusted by you: $adjusted'
            '${areas.length > 1 ? ' (area ${a.label})' : ''}',
          ),
        if ((a.wgsEastM, a.wgsNorthM) case (final e?, final n?))
          if (offsetText(e, n) case final shift?)
            line(
              "Chart's own WGS 84 shift: $shift"
              '${areas.length > 1 ? ' (area ${a.label})' : ''}',
            ),
      ],
    ];
  }

  /// The light, the depth and any hazard: what the tap was for.
  List<Widget> _summary(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final main = _main;
    final minM = widget.depthMinM;
    final depth = minM == null ? null : depthText(minM, widget.depthMaxM);
    Widget padded(Widget child) => Padding(
      padding: EdgeInsets.symmetric(horizontal: _side(context)),
      child: child,
    );
    Widget small(String text) =>
        padded(Text(text, style: sizes.rowDetail(theme.textTheme)));
    List<Widget> value(List<String> lines, [String? caption]) => [
      SizedBox(height: sizes.gap),
      for (final l in lines)
        padded(Text(l, style: sizes.figure(theme.textTheme))),
      if (caption != null) small(caption),
    ];
    // What a boat must not miss is never only under Details.
    final notices = alsoHereText(widget.objects, main);
    final alsoHere = notices == null
        ? null
        : Padding(
            key: const Key('alsoHere'),
            padding: EdgeInsets.fromLTRB(
              _side(context),
              sizes.gap,
              _side(context),
              0,
            ),
            child: Text(notices, style: sizes.rowTitle(theme.textTheme)),
          );
    if (main == null) {
      return [
        if (depth != null) small('Depth here'),
        ?alsoHere,
        SizedBox(height: sizes.gapSmall),
      ];
    }
    final name = main.name;
    final kind = main.kind ?? main.className;
    final over = main.soundingM;
    // A danger says its own depth first: the depth of the water around it
    // must not be read as the depth over it.
    final danger = _isDanger(main);
    final level = main.waterLevel;
    return [
      if (name != null) small(kind),
      if (main.lightLines.isNotEmpty) ...value(main.lightLines, 'Light'),
      if (over != null)
        ...value([depthText(over, over)], 'Depth over it')
      else if (danger && main.depthUnknown)
        ...value(['Not known'], 'Depth over it'),
      if (danger && level != null) ...value([level]),
      if (depth != null)
        ...value([depth], danger ? 'Depth around it' : 'Depth here'),
      ?alsoHere,
      SizedBox(height: sizes.gapSmall),
    ];
  }

  /// The rest: all about the main object, the other objects, and the chart.
  List<Widget> _detailRows(BuildContext context, CellSummaryDto cell) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final main = _main;
    final areas = widget.areas;
    final others = [
      for (final o in widget.objects)
        if (!identical(o, main)) o,
    ];
    // Objects with no area first, then one group per area.
    bool inArea(ChartObjectDto o) {
      final i = o.areaIndex;
      return i != null && i >= 0 && i < areas.length;
    }

    final scale = cell.scale;
    return [
      if (main != null)
        Padding(
          padding: EdgeInsets.fromLTRB(_side(context), 0, _side(context), 8),
          child: _Facts(object: main, type: true),
        ),
      for (final o in others)
        if (!inArea(o)) _ObjectRow(object: o, rowHeight: sizes.sheetRow),
      for (var i = 0; i < areas.length; i++)
        if (widget.objects.any((o) => o.areaIndex == i)) ...[
          _AreaHeader(area: areas[i], onAdjust: widget.onAdjust),
          for (final o in others)
            if (o.areaIndex == i)
              _ObjectRow(object: o, rowHeight: sizes.sheetRow),
        ],
      Padding(
        padding: EdgeInsets.fromLTRB(
          _side(context),
          sizes.gapSmall,
          _side(context),
          sizes.gap,
        ),
        child: Text(
          cell.sourceLabel ??
              '${cell.name} · edition ${cell.edition}'
                  ' · update ${cell.update}'
                  ' · ${scale == null ? 'scale unknown' : '1:$scale'}',
          style: theme.textTheme.bodyMedium,
        ),
      ),
    ];
  }
}

/// A depth from [minM] to [maxM] metres, [maxM] null when only the least
/// depth is known. Below zero is what dries.
String depthText(double minM, double? maxM) {
  String n(double m) {
    final s = m.abs().toStringAsFixed(1);
    return s.endsWith('.0') ? s.substring(0, s.length - 2) : s;
  }

  if (maxM == null) {
    return minM < 0 ? 'Dries up to ${n(minM)} m' : 'At least ${n(minM)} m';
  }
  if (minM == maxM) {
    return minM < 0 ? 'Dries ${n(minM)} m' : '${n(minM)} m';
  }
  if (minM < 0) {
    return maxM <= 0
        ? 'Dries up to ${n(minM)} m'
        : 'Dries ${n(minM)} m to ${n(maxM)} m deep';
  }
  return '${n(minM)} to ${n(maxM)} m';
}

/// A position as the sheet of a place writes it. It wraps only between
/// latitude and longitude, never inside one.
String placePositionText(LatLonDto p) {
  String whole(String s) => s.replaceAll(' ', '\u00a0');
  return '${whole(formatLat(p.lat))} ${whole(formatLon(p.lon))}';
}

/// The words' margin: in the sidebar, that of every other page.
double _side(BuildContext context) => SidebarScope.maybeOf(context) == null
    ? 24
    : DhruvaSizes.of(context).pagePad;

/// Where the place buttons are for: the mark's name with its position under
/// it, or the position alone.
class _PlaceHead extends StatelessWidget {
  const _PlaceHead({required this.place, this.title});

  final PickedPlaceResult place;
  final String? title;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final name = place.name == title ? null : place.name;
    final position = placePositionText(place.at);
    return Padding(
      padding: EdgeInsets.fromLTRB(
        _side(context),
        0,
        _side(context),
        sizes.gap,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            name ?? position,
            key: const Key('placeHead'),
            // A very long name must not push the buttons far away.
            maxLines: 3,
            overflow: TextOverflow.ellipsis,
            style: name == null
                ? sizes.rowTitle(theme.textTheme)
                : sizes.sectionTitle(theme.textTheme),
          ),
          if (name != null)
            Text(
              position,
              key: const Key('placePosition'),
              style: sizes.rowTitle(theme.textTheme),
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
      padding: EdgeInsets.fromLTRB(
        _side(context),
        0,
        _side(context),
        sizes.gap,
      ),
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

/// One line for each thing, "what · value", under the plugin's name as a
/// small caption, then where they are from in few words. Directions are true; wind and waves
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
      padding: EdgeInsets.fromLTRB(
        _side(context),
        0,
        _side(context),
        sizes.gapSmall,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(name, style: theme.textTheme.bodySmall),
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
                    child: Text(
                      l.label,
                      style: sizes.rowDetail(theme.textTheme),
                    ),
                  ),
                  Expanded(
                    child: Text(
                      l.value,
                      key: Key('fieldValue_${l.label}'),
                      style: sizes.rowTitle(theme.textTheme),
                    ),
                  ),
                ],
              ),
            ),
          SizedBox(height: sizes.shortGap),
          for (final f in block.sources)
            Text(
              f,
              key: const Key('fieldsSource'),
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
        tilePadding: EdgeInsets.symmetric(horizontal: _side(context)),
        shape: const Border(),
        collapsedShape: const Border(),
        childrenPadding: EdgeInsets.fromLTRB(
          _side(context),
          0,
          _side(context),
          8,
        ),
        expandedAlignment: Alignment.centerLeft,
        expandedCrossAxisAlignment: CrossAxisAlignment.start,
        children: [_Facts(object: object)],
      ),
    );
  }
}

/// All the chart says about one object, one line each, left aligned.
class _Facts extends StatelessWidget {
  const _Facts({required this.object, this.type = false});

  final ChartObjectDto object;

  /// Says the class first.
  final bool type;

  @override
  Widget build(BuildContext context) {
    final text = object.text;
    Widget line(String s) => Padding(
      padding: const EdgeInsets.symmetric(vertical: 2),
      child: Text(s),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (type) line('Type: ${object.className}'),
        for (final a in object.attributes) line('${a.name}: ${a.value}'),
        if (text != null) line(text),
      ],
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

/// The header of one CM93 area: its name and scale, and Adjust position.
class _AreaHeader extends StatelessWidget {
  const _AreaHeader({required this.area, required this.onAdjust});

  final Cm93AreaDto area;
  final void Function(Cm93AreaDto)? onAdjust;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final onAdjust = this.onAdjust;
    return Padding(
      padding: EdgeInsets.symmetric(
        horizontal: _side(context),
        vertical: sizes.gapSmall,
      ),
      // The button is under the name: beside it, large text has no room.
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'CM93 area ${area.label} · 1:${area.scale}',
            style: theme.textTheme.titleMedium,
          ),
          if (onAdjust != null) ...[
            SizedBox(height: sizes.gapSmall),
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
