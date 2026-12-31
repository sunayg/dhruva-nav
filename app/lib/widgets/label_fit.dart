// SPDX-License-Identifier: GPL-3.0-or-later

/// Which labels along an axis are drawn, so that none touches another.
library;

/// The labels to draw, as indexes into [labels]: the left edge and the width
/// of each, from left to right. All of them if they are [gap] apart; else
/// every second, every third and so on. The last one, which is often pushed
/// in from the edge, goes by itself when it is the only one in the way.
List<int> labelsThatFit(List<(double, double)> labels, double gap) {
  final n = labels.length;
  bool clear(int a, int b) => labels[a].$1 + labels[a].$2 + gap <= labels[b].$1;
  for (var step = 1; step < n; step++) {
    final kept = [for (var i = 0; i < n; i += step) i];
    var ok = true;
    for (var k = 1; k < kept.length - 1; k++) {
      ok = ok && clear(kept[k - 1], kept[k]);
    }
    if (!ok) continue;
    if (kept.length > 1 && !clear(kept[kept.length - 2], kept.last)) {
      // With two left there is no in between to thin out.
      if (kept.length == 2 && step < n - 1) continue;
      kept.removeLast();
    }
    return kept;
  }
  return [if (n > 0) 0];
}
