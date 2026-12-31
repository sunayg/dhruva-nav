// SPDX-License-Identifier: GPL-3.0-or-later

// Labels along an axis never touch: the hours under the tide curve and the
// days under the time bar's slider.

import 'package:dhruva/widgets/label_fit.dart';
import 'package:flutter_test/flutter_test.dart';

/// [n] labels of [width], centred on even ticks and kept inside [room].
List<(double, double)> _row(int n, double width, double room) => [
  for (var i = 0; i < n; i++)
    (
      (room * i / (n - 1) - width / 2)
          .clamp(0.0, room > width ? room - width : 0.0)
          .toDouble(),
      width,
    ),
];

void main() {
  test('all_when_they_fit', () {
    expect(labelsThatFit(_row(5, 30, 400), 4), [0, 1, 2, 3, 4]);
  });

  test('every_twelve_hours_when_narrow', () {
    expect(labelsThatFit(_row(5, 30, 130), 4), [0, 2, 4]);
  });

  test('only_the_last_goes_when_it_is_pushed_in', () {
    expect(labelsThatFit(const [(0, 20), (30, 20), (60, 20), (78, 20)], 4), [
      0,
      1,
      2,
    ]);
  });

  test('never_touch_at_any_width', () {
    for (final n in [1, 2, 3, 5, 10, 16]) {
      for (var room = 1.0; room < 600; room += 7) {
        for (final width in [12.0, 30.0, 60.0]) {
          final row = n == 1 ? [(0.0, width)] : _row(n, width, room);
          final kept = labelsThatFit(row, 4);
          expect(kept, isNotEmpty);
          for (var k = 1; k < kept.length; k++) {
            final before = row[kept[k - 1]];
            expect(
              before.$1 + before.$2 + 4,
              lessThanOrEqualTo(row[kept[k]].$1),
              reason: '$n labels of $width in $room: $kept',
            );
          }
        }
      }
    }
    expect(labelsThatFit(const [], 4), isEmpty);
  });
}
