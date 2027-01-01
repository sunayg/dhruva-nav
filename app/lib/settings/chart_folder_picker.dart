// SPDX-License-Identifier: GPL-3.0-or-later

/// Several folders at once from the Linux system picker. `file_picker` asks
/// for one folder only, so the XDG desktop portal is asked here.
library;

import 'dart:async';
import 'dart:io' show pid;

import 'package:dbus/dbus.dart';

const _portal = 'org.freedesktop.portal.Desktop';

int _requests = 0;

/// The folders the person picked, or null if they cancelled. Throws when the
/// portal can't be asked or gives no folder with a path. [client] is closed
/// when done; tests pass one for a bus of their own.
Future<List<String>?> pickPortalFolders({DBusClient? client}) async {
  final bus = client ?? DBusClient.session();
  StreamSubscription<DBusSignal>? sub;
  try {
    // Fails here with no bus. A signal stream that had to connect would
    // leave the call below waiting for ever.
    await bus.ping();
    // Listen before asking, so a fast answer is not lost. Its path is only
    // known when the call returns: keep what arrives until then.
    final answers = StreamController<DBusSignal>();
    sub = DBusSignalStream(
      bus,
      sender: _portal,
      interface: 'org.freedesktop.portal.Request',
      name: 'Response',
    ).listen(answers.add);
    final reply = await bus.callMethod(
      destination: _portal,
      path: DBusObjectPath('/org/freedesktop/portal/desktop'),
      interface: 'org.freedesktop.portal.FileChooser',
      name: 'OpenFile',
      values: [
        const DBusString(''), // no parent window
        const DBusString('Chart folders'),
        DBusDict.stringVariant({
          'handle_token': DBusString('dhruva_${pid}_${_requests++}'),
          'directory': const DBusBoolean(true),
          'multiple': const DBusBoolean(true),
        }),
      ],
      replySignature: DBusSignature('o'),
    );
    final request = reply.returnValues.first.asObjectPath();
    final answer = await answers.stream.firstWhere((s) => s.path == request);
    final code = answer.values[0].asUint32();
    if (code == 1) return null;
    if (code != 0) throw StateError('the folder picker failed ($code)');
    final uris = answer.values[1].asStringVariantDict()['uris'];
    final paths = [
      for (final text in uris?.asStringArray() ?? const <String>[])
        if (Uri.parse(text) case final uri when uri.scheme == 'file')
          uri.toFilePath(),
    ];
    if (paths.isEmpty) throw StateError('no folder with a path');
    return paths;
  } finally {
    await sub?.cancel();
    await bus.close();
  }
}
