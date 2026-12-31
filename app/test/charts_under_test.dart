// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:dhruva/map/charts_under.dart';
import 'package:flutter_test/flutter_test.dart';

ChartHereDto chart(String name, [ChartHereStateDto? state]) => ChartHereDto(
  info: ChartInfoDto(
    path: '/a/$name',
    name: name,
    kind: ChartKindDto.bsb,
    south: 0,
    west: 0,
    north: 1,
    east: 1,
    scale: 50000,
    adjustedAreas: 0,
  ),
  state: state ?? ChartHereStateDto.on_,
  folder: '/a',
  folderName: 'a',
  folderTotal: 1,
  onTop: false,
);

void main() {
  final two = [chart('1'), chart('2')];

  test('all under one other folder', () {
    expect(folderUnder(two, {'/a/1': '/b', '/a/2': '/b'}), '/b');
  });

  test('none, some or different folders: no line', () {
    expect(folderUnder(two, {}), isNull);
    expect(folderUnder(two, {'/a/1': '/b'}), isNull);
    expect(folderUnder(two, {'/a/1': '/b', '/a/2': '/c'}), isNull);
    expect(folderUnder(two, {'/a/1': '/a', '/a/2': '/a'}), isNull);
    expect(folderUnder(const [], {}), isNull);
  });

  test('a chart that is off or not drawn: no line', () {
    for (final state in [ChartHereStateDto.off, ChartHereStateDto.zoomIn]) {
      expect(folderUnder([chart('1', state)], {'/a/1': '/b'}), isNull);
    }
  });
}
