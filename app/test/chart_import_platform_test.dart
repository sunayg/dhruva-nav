// SPDX-License-Identifier: GPL-3.0-or-later

// The real platform's import-service calls and events, on a fake channel.

import 'package:dhruva/settings/chart_import_platform.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('test/chart_import');
  late DefaultChartImportPlatform platform;
  final calls = <MethodCall>[];

  setUp(() {
    calls.clear();
    platform = DefaultChartImportPlatform(channel);
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
          calls.add(call);
          return null;
        });
  });
  tearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, null);
  });

  test('startImport and releaseGrants use the service channel', () async {
    await platform.startImport('imp1', 'Maps');
    await platform.releaseGrants(const ['content://keep']);
    expect(calls.map((c) => c.method), ['startImport', 'releaseGrants']);
    expect(calls[0].arguments, {'id': 'imp1', 'title': 'Maps'});
    expect(calls[1].arguments, {
      'keep': ['content://keep'],
    });
  });

  Future<void> fromAndroid(String method, Object? args) async {
    await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .handlePlatformMessage(
          channel.name,
          channel.codec.encodeMethodCall(MethodCall(method, args)),
          (_) {},
        );
  }

  test('importEnded and refused reach the events stream', () async {
    final seen = <ImportPlatformEvent>[];
    final sub = platform.events.listen(seen.add);
    addTearDown(sub.cancel);
    await fromAndroid('importEnded', {'id': 'imp1', 'word': 'stopped\twhy'});
    await fromAndroid('refused', {'message': 'no service'});
    await pumpEventQueue();
    expect(seen, hasLength(2));
    final ended = seen[0] as ImportPlatformEnded;
    expect((ended.id, ended.word), ('imp1', 'stopped\twhy'));
    expect((seen[1] as ImportPlatformRefused).message, 'no service');
  });

  test('statFiles gives null for a document that cannot be read', () async {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
          calls.add(call);
          return [
            {'uri': 'doc://a', 'size': 5, 'modifiedMs': 9},
            null,
          ];
        });
    final r = await platform.statFiles(['doc://a', 'doc://b']);
    expect(calls.single.arguments, {
      'uris': ['doc://a', 'doc://b'],
    });
    expect((r[0]!.size, r[0]!.modifiedMs), (5, 9));
    expect(r[1], isNull);
  });
}
