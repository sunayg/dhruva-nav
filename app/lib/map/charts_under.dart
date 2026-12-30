// SPDX-License-Identifier: GPL-3.0-or-later

import '../engine/engine_api.dart';

/// The folder that lies over all of [charts] (one folder's charts on screen),
/// for the line "Under …" on its row; null when there is none. [under] is
/// [EngineApi.chartsUnder]'s answer. Every chart must be drawn and under the
/// same folder, and that another one than their own.
String? folderUnder(List<ChartHereDto> charts, Map<String, String> under) {
  String? over;
  for (final c in charts) {
    final folder = under[c.info.path];
    if (c.state != ChartHereStateDto.on_ ||
        folder == null ||
        folder == c.folder ||
        (over != null && over != folder)) {
      return null;
    }
    over = folder;
  }
  return over;
}
