// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:dhruva/engine/engine_api.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/fake_engine_api.dart';

ChartGroupDto group(String id, String name, [List<String> paths = const []]) =>
    ChartGroupDto(
      id: id,
      name: name,
      elements: [for (final p in paths) GroupElementDto(path: p, excluded: [])],
    );

ChartInfoDto chart(String path, double s, double w, double n, double e) =>
    ChartInfoDto(
      path: path,
      name: path,
      kind: ChartKindDto.bsb,
      south: s,
      west: w,
      north: n,
      east: e,
      scale: 50000,
    );

void main() {
  late FakeEngineApi api;
  late List<EngineEventKind> kinds;

  setUp(() {
    api = FakeEngineApi();
    kinds = [];
    api.events().listen((e) => kinds.add(e.kind));
  });
  tearDown(() => api.close());

  void expectInvalid(void Function() f) => expect(
    f,
    throwsA(
      isA<BridgeError>().having(
        (e) => e.kind,
        'kind',
        BridgeErrorKind.invalidInput,
      ),
    ),
  );

  test('fake_matches_rules: delete active falls back to all charts', () async {
    api.saveChartGroup(group('a', 'Coast'));
    api.setActiveChartGroup('a');
    expect(api.activeChartGroup(), 'a');
    api.deleteChartGroup('a');
    expect(api.activeChartGroup(), isNull);
    expect(api.listChartGroups(), isEmpty);
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [
      EngineEventKind.chartsChanged,
      EngineEventKind.chartsChanged,
    ]);
  });

  test('fake_matches_rules: names are checked', () {
    api.saveChartGroup(group('a', 'Coast'));
    expectInvalid(() => api.saveChartGroup(group('b', '  coast ')));
    expectInvalid(() => api.saveChartGroup(group('b', '   ')));
    api.saveChartGroup(group('a', ' COAST ')); // same id may keep its name
    expect(api.listChartGroups().single.name, 'COAST');
  });

  test('fake_matches_rules: detail range and events', () async {
    expect(api.chartDetail(), 0);
    expectInvalid(() => api.setChartDetail(6));
    expectInvalid(() => api.setChartDetail(-6));
    api.setChartDetail(-5);
    api.setChartDetail(5);
    expect(api.chartDetail(), 5);
    await Future<void>.delayed(Duration.zero);
    expect(kinds.length, 2);
  });

  test('fake_matches_rules: active group, hidden, covers', () async {
    expectInvalid(() => api.setActiveChartGroup('nope'));
    api.setActiveChartGroup(null);
    expect(api.groupCovers('nope', 10, 10), isFalse);
    api.chartList = [chart('/c/a.kap', 0, 0, 20, 20)];
    api.saveChartGroup(group('g', 'G', ['/c/']));
    expect(api.groupCovers('g', 10, 10), isTrue);
    expect(api.groupCovers(null, 10, 10), isTrue);
    expect(api.groupCovers('g', 30, 10), isFalse);
    api.setChartHidden('/c/./a.kap', true);
    expect(api.hiddenCharts(), ['/c/a.kap']);
    expect(api.groupCovers('g', 10, 10), isFalse);
    api.setChartHidden('/c/a.kap', false);
    expect(api.hiddenCharts(), isEmpty);
    await Future<void>.delayed(Duration.zero);
    expect(kinds, [
      EngineEventKind.chartsChanged, // set active null
      EngineEventKind.chartsChanged, // hide
      EngineEventKind.chartsChanged, // show
    ]);
  });

  test('new ids differ', () {
    expect(api.newChartGroupId(), isNot(api.newChartGroupId()));
  });
}
