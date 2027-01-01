// SPDX-License-Identifier: GPL-3.0-or-later

/// How a chart is named in the lists of charts.
library;

import '../engine/engine_api.dart';

/// A chart's short code: its file's name without the ending.
String chartCode(ChartInfoDto c) {
  final file = _file(c);
  final dot = file.lastIndexOf('.');
  return dot > 0 ? file.substring(0, dot) : file;
}

String _file(ChartInfoDto c) =>
    c.path.substring(c.path.lastIndexOf(RegExp(r'[/\\]')) + 1);

/// The row's title, and the code for the small line below when the title is
/// not the code itself. A name that is a title of its own stays; a chart
/// known only by its code is titled by [place], the town nearest its
/// middle, where there is one.
({String title, String? code}) chartTitle(ChartInfoDto c, String? place) {
  if (c.kind == ChartKindDto.cm93) return (title: c.name, code: null);
  final code = chartCode(c);
  final name = c.name.toLowerCase();
  if (name != code.toLowerCase() && name != _file(c).toLowerCase()) {
    return (title: c.name, code: code);
  }
  return place == null
      ? (title: c.name, code: null)
      : (title: place, code: code);
}
