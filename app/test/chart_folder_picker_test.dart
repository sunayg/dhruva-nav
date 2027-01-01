// SPDX-License-Identifier: GPL-3.0-or-later

// The folder picker asked over D-Bus, against a fake portal on a bus of its
// own: no session bus is needed.

import 'dart:io';

import 'package:dbus/dbus.dart';
import 'package:dhruva/settings/chart_folder_picker.dart';
import 'package:dhruva/settings/settings_platform.dart';
import 'package:flutter_test/flutter_test.dart';

const _desktop = '/org/freedesktop/portal/desktop';

/// Answers OpenFile with [code] and [uris], or with a D-Bus error.
class FakePortal extends DBusObject {
  FakePortal() : super(DBusObjectPath(_desktop));

  int code = 0;
  List<String> uris = const [];
  bool fails = false;

  /// Send the answer before the call returns.
  bool early = false;
  final calls = <List<DBusValue>>[];

  @override
  Future<DBusMethodResponse> handleMethodCall(DBusMethodCall call) async {
    if (call.interface != 'org.freedesktop.portal.FileChooser' ||
        call.name != 'OpenFile') {
      return DBusMethodErrorResponse.unknownMethod();
    }
    calls.add(call.values);
    if (fails) return DBusMethodErrorResponse.failed('no backend');
    final token = call.values[2].asStringVariantDict()['handle_token']!;
    final request = DBusObjectPath('$_desktop/request/x/${token.asString()}');
    Future<void> answer(DBusObjectPath path, int code, List<String> uris) =>
        client!.emitSignal(
          path: path,
          interface: 'org.freedesktop.portal.Request',
          name: 'Response',
          values: [
            DBusUint32(code),
            DBusDict.stringVariant({'uris': DBusArray.string(uris)}),
          ],
        );
    Future<void> both() async {
      // Someone else's request is not ours.
      await answer(DBusObjectPath('$_desktop/request/x/other'), 0, [
        'file:///not/this',
      ]);
      await answer(request, code, uris);
    }

    if (early) {
      await both();
    } else {
      Future<void>.delayed(const Duration(milliseconds: 20), both);
    }
    return DBusMethodSuccessResponse([request]);
  }
}

void main() {
  late Directory dir;
  late DBusServer server;
  late DBusAddress address;
  late DBusClient service;
  late FakePortal portal;

  setUp(() async {
    dir = await Directory.systemTemp.createTemp('dhruva-bus');
    server = DBusServer();
    address = await server.listenAddress(DBusAddress.unix(dir: dir));
    service = DBusClient(address);
    portal = FakePortal();
    await service.registerObject(portal);
    await service.requestName('org.freedesktop.portal.Desktop');
  });
  tearDown(() async {
    await service.close();
    await server.close();
    await dir.delete(recursive: true);
  });

  Future<List<String>?> pick() =>
      pickPortalFolders(client: DBusClient(address));

  test('it_asks_for_several_folders', () async {
    portal.uris = ['file:///a'];
    await pick();
    await pick();
    final [parent, title, options] = portal.calls.first;
    expect(parent.asString(), '');
    expect(title.asString(), 'Chart folders');
    final asked = options.asStringVariantDict();
    expect(asked['directory'], const DBusBoolean(true));
    expect(asked['multiple'], const DBusBoolean(true));
    expect(
      asked['handle_token'],
      isNot(portal.calls.last[2].asStringVariantDict()['handle_token']),
    );
  });

  for (final early in [false, true]) {
    test('the_folders_come_back_as_paths${early ? ' at once' : ''}', () async {
      portal
        ..early = early
        ..uris = [
          'file:///home/a/My%20charts',
          'smb://nas/charts',
          'file:///media/usb',
        ];
      expect(await pick(), ['/home/a/My charts', '/media/usb']);
    });
  }

  test('cancel_is_null', () async {
    portal.code = 1;
    expect(await pick(), isNull);
  });

  test('a_failure_throws', () async {
    portal.code = 2;
    await expectLater(pick(), throwsA(anything));
    portal
      ..code = 0
      ..uris = ['smb://nas/charts'];
    await expectLater(pick(), throwsA(anything));
    portal.fails = true;
    await expectLater(pick(), throwsA(isA<DBusMethodResponseException>()));
  });

  test('no_portal_and_no_bus_throw', () async {
    await service.releaseName('org.freedesktop.portal.Desktop');
    await expectLater(pick(), throwsA(isA<DBusMethodResponseException>()));
    await expectLater(
      pickPortalFolders(
        client: DBusClient(DBusAddress.unix(path: '${dir.path}/none')),
      ),
      throwsA(isA<SocketException>()),
    );
  });

  test('the_platform_says_picker_unavailable_on_any_failure', () async {
    DefaultSettingsPlatform platform(Future<List<String>?> Function() pick) =>
        DefaultSettingsPlatform(isAndroid: false, foldersPicker: pick);
    expect(await platform(() async => ['/a', '/b']).pickChartFolders(), [
      '/a',
      '/b',
    ]);
    expect(await platform(() async => null).pickChartFolders(), isNull);
    for (final fail in <Future<List<String>?> Function()>[
      () async => throw StateError('D-Bus: no portal'),
      () => throw 'plain string',
    ]) {
      await expectLater(
        platform(fail).pickChartFolders(),
        throwsA(isA<PickerUnavailable>()),
      );
    }
  });
}
