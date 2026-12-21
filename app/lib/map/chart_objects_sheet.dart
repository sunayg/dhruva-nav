// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_sheet.dart';

/// The sheet of what a tap on a vector chart found: the cell, a warning if
/// the cell may be out of date, and one expandable row per object. It is
/// never taller than [DhruvaSizes.sheetMaxScreenFraction] of the screen,
/// so the strips and the SIMULATOR banner stay in view; a long list
/// scrolls inside it.
Future<void> showChartObjectsSheet(BuildContext context, ObjectsAtDto found) {
  final cell = found.cell;
  if (cell == null) return Future.value();
  final maxHeight =
      MediaQuery.sizeOf(context).height *
      DhruvaSizes.of(context).sheetMaxScreenFraction;
  return showDhruvaSheet<void>(
    bodyScrolls: true,
    context: context,
    isScrollControlled: true,
    constraints: BoxConstraints(maxHeight: maxHeight),
    builder: (sheet) => ChartObjectsSheet(cell: cell, objects: found.objects),
  );
}

class ChartObjectsSheet extends StatelessWidget {
  const ChartObjectsSheet({
    super.key,
    required this.cell,
    required this.objects,
  });

  final CellSummaryDto cell;
  final List<ChartObjectDto> objects;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final warning = cell.warning;
    final scale = cell.scale;
    return SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 24),
            child: Text('Chart objects', style: theme.textTheme.headlineSmall),
          ),
          Padding(
            padding: const EdgeInsets.fromLTRB(24, 4, 24, 8),
            child: Text(
              '${cell.name} · edition ${cell.edition} · update ${cell.update}'
              ' · ${scale == null ? 'scale unknown' : '1:$scale'}',
              style: theme.textTheme.bodyMedium,
            ),
          ),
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
          Flexible(
            child: ListView(
              shrinkWrap: true,
              children: [
                for (final o in objects)
                  _ObjectRow(object: o, rowHeight: sizes.sheetRow),
              ],
            ),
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
