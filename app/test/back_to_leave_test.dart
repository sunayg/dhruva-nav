// SPDX-License-Identifier: GPL-3.0-or-later

// Leaving the app from the chart takes two Backs.

import 'package:dhruva/app.dart';
import 'package:dhruva_fakes/fake_engine_api.dart';
import 'package:flutter/services.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  late FakeEngineApi api;
  late List<String> calls;

  setUp(() {
    api = FakeEngineApi();
    calls = [];
  });
  tearDown(() => api.close());

  Future<void> start(WidgetTester tester) async {
    tester.view.physicalSize = const Size(411, 914);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(DhruvaApp(api: api));
    await tester.pumpAndSettle();
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      calls.add(call.method);
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
  }

  Future<void> back(WidgetTester tester) async {
    await tester.binding.handlePopRoute();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
  }

  Finder asking() => find.text('Press again to leave');
  bool left() => calls.contains('SystemNavigator.pop');

  testWidgets('the first Back only asks; a second leaves', (tester) async {
    await start(tester);
    await back(tester);
    expect(asking(), findsOneWidget);
    expect(left(), isFalse);
    await back(tester);
    expect(left(), isTrue);
  });

  testWidgets('after the message is gone it starts over', (tester) async {
    await start(tester);
    await back(tester);
    await tester.pump(const Duration(seconds: 3));
    await tester.pumpAndSettle();
    await back(tester);
    expect(left(), isFalse);
    expect(asking(), findsOneWidget);
  });

  testWidgets('a touch on the chart starts it over', (tester) async {
    await start(tester);
    await back(tester);
    await tester.tapAt(tester.getCenter(find.byType(FlutterMap)));
    await tester.pump(const Duration(milliseconds: 400));
    await back(tester);
    expect(left(), isFalse);
  });

  testWidgets('a Back that closed a page starts it over', (tester) async {
    await start(tester);
    await back(tester);
    final navigator = tester.state<NavigatorState>(
      find.byType(Navigator).first,
    );
    navigator.push(MaterialPageRoute<void>(builder: (_) => const Scaffold()));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    await back(tester);
    await tester.pump(const Duration(milliseconds: 500));
    await back(tester);
    expect(left(), isFalse);
  });

  testWidgets('Escape never leaves', (tester) async {
    await start(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(left(), isFalse);
    expect(asking(), findsNothing);
  });
}
