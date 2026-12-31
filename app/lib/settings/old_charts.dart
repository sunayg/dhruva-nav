// SPDX-License-Identifier: GPL-3.0-or-later

/// Charts their maker has cancelled: the engine leaves them out, and the
/// pages say so in the same words.
library;

/// "1 old chart left out", "4 old charts left out".
String oldChartsLine(int n) => '$n old ${n == 1 ? 'chart' : 'charts'} left out';

/// The cell's name from the path of the update file that cancels it.
String cellName(String path) {
  final file = path.substring(path.lastIndexOf(RegExp(r'[/\\]')) + 1);
  final dot = file.lastIndexOf('.');
  return dot > 0 ? file.substring(0, dot) : file;
}
