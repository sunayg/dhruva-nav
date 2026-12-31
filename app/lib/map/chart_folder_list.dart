// SPDX-License-Identifier: GPL-3.0-or-later

/// The rows of "Charts on screen": one for each chart folder, and one for
/// each chart of an opened folder, each with its switch.
library;

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../layout/sidebar.dart';
import '../theme.dart';
import '../widgets/chart_names.dart';
import 'charts_under.dart';

/// The charts on screen as folders, topmost first (the engine's order).
/// World maps are never listed.
Map<String, List<ChartHereDto>> foldersOnScreen(List<ChartHereDto> here) {
  final folders = <String, List<ChartHereDto>>{};
  for (final c in here) {
    if (c.info.kind == ChartKindDto.basemap) continue;
    folders.putIfAbsent(c.folder, () => []).add(c);
  }
  return folders;
}

bool _shown(ChartHereDto c) => c.state != ChartHereStateDto.off;

/// The small line of a folder's row, in the spec's order and words; empty
/// when there is nothing to say. [total] is how many charts the folder has,
/// [underName] the name of a folder by its path.
String folderLine(
  List<ChartHereDto> charts,
  int total,
  Map<String, String> under,
  String Function(String folder) underName,
) {
  final n = charts.length;
  final shown = charts.where(_shown).length;
  final hidden = n - shown;
  final drawn = [
    for (final c in charts)
      if (c.state == ChartHereStateDto.on_) c,
  ];
  final over = folderUnder(drawn, under);
  return [
    if (total > 1)
      '$n ${n == 1 ? 'chart' : 'charts'}'
          '${shown > 0 && hidden > 0 ? ', $hidden hidden' : ''}',
    if (drawn.isEmpty && charts.any((c) => c.state == ChartHereStateDto.zoomIn))
      'Zoom in to see'
    else if (over != null)
      'Covered by ${underName(over)}',
  ].join(' · ');
}

/// "8,530".
String _grouped(int n) {
  final s = '$n';
  return [
    for (var i = 0; i < s.length; i++)
      '${i > 0 && (s.length - i) % 3 == 0 ? ',' : ''}${s[i]}',
  ].join();
}

/// The small line of a single chart: its code, its place where the title
/// is not already it, and its scale.
String chartLine(
  ChartHereDto c, {
  required Map<String, String> under,
  required String Function(String folder) underName,
}) {
  final over = under[c.info.path];
  final (:title, :code) = chartTitle(c.info, c.place);
  return [
    if (c.info.kind == ChartKindDto.cm93)
      'CM93 (not official)'
    else ...[
      ?code,
      if (c.place != title) ?c.place,
      '1:${_grouped(c.info.scale)}',
    ],
    if (c.state == ChartHereStateDto.zoomIn)
      'Zoom in to see'
    else if (c.state == ChartHereStateDto.on_ && over != null)
      over == c.folder
          ? 'Covered by another chart'
          : 'Covered by ${underName(over)}',
  ].join(' · ');
}

/// A row with a name, a small line, a chevron when [onOpen] is given, and a
/// switch. A row switched off is grey, but at night.
class ChartSwitchRow extends StatelessWidget {
  const ChartSwitchRow({
    super.key,
    required this.name,
    required this.line,
    required this.value,
    required this.switchKey,
    required this.onChanged,
    this.onOpen,
    this.inset,
  });

  final String name;
  final String line;
  final bool value;
  final Key switchKey;
  final ValueChanged<bool> onChanged;
  final VoidCallback? onOpen;

  /// The words' left padding; null: the sheet's. In the sidebar the
  /// switch keeps as far from the other side.
  final double? inset;

  @override
  Widget build(BuildContext context) {
    final sizes = DhruvaSizes.of(context);
    final theme = Theme.of(context);
    // Night's red on black is as dim as text can be: there only the switch
    // says it is off.
    final night = theme.colorScheme.onSurface == nightRed;
    final grey = value || night ? null : theme.hintColor;
    final words = ConstrainedBox(
      constraints: BoxConstraints(minHeight: sizes.sheetRow),
      child: Padding(
        padding: EdgeInsets.fromLTRB(
          inset ?? sizes.gap,
          sizes.gapSmall,
          0,
          sizes.gapSmall,
        ),
        child: Row(
          children: [
            Expanded(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    name,
                    style: theme.textTheme.titleMedium?.copyWith(color: grey),
                  ),
                  if (line.isNotEmpty)
                    Text(
                      line,
                      style: sizes
                          .rowDetail(theme.textTheme)
                          ?.copyWith(color: grey),
                    ),
                ],
              ),
            ),
            if (onOpen != null) const Icon(Icons.chevron_right),
          ],
        ),
      ),
    );
    return Row(
      children: [
        Expanded(
          child: onOpen == null
              ? words
              : Semantics(
                  button: true,
                  child: InkWell(onTap: onOpen, child: words),
                ),
        ),
        Padding(
          // The switch has a gap of its own at its end.
          padding: EdgeInsets.fromLTRB(
            sizes.gapSmall,
            0,
            // In the sidebar the switches stand where other pages have them.
            SidebarScope.maybeOf(context) == null
                ? sizes.gapSmall
                : inset ?? sizes.gapSmall,
            0,
          ),
          child: MergeSemantics(
            child: Semantics(
              label: 'Show $name',
              child: SizedBox(
                height: sizes.sheetRow,
                child: Switch(
                  key: switchKey,
                  materialTapTargetSize: MaterialTapTargetSize.padded,
                  value: value,
                  onChanged: onChanged,
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}
