// SPDX-License-Identifier: GPL-3.0-or-later

/// What the plugins' fields say at a tapped place, read again while its
/// sheet is open, so it never keeps the wind of another time.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';

import 'field_format.dart';

/// The blocks of one place, each under its plugin's name.
typedef NamedFieldBlocks = List<(String, FieldBlock)>;

/// "None", for a sheet with no fields.
class NoFields implements ValueListenable<NamedFieldBlocks> {
  const NoFields();

  @override
  NamedFieldBlocks get value => const [];

  @override
  void addListener(VoidCallback listener) {}

  @override
  void removeListener(VoidCallback listener) {}
}

class PlaceFields {
  /// [read] asks the engine at the place, at the chart time of that moment.
  /// It is read again each time [follow] notifies.
  PlaceFields({required this.read, required this.follow}) {
    follow.addListener(_changed);
  }

  final Future<NamedFieldBlocks> Function() read;
  final Listenable follow;

  final _blocks = ValueNotifier<NamedFieldBlocks>(const []);
  ValueListenable<NamedFieldBlocks> get blocks => _blocks;

  int _asked = 0;
  int _applied = 0;
  bool _disposed = false;

  void _changed() => unawaited(refresh());

  /// An older reply is used only while nothing newer has been (under Play
  /// there is always a newer one on its way). A failed read clears the
  /// blocks: old wind never stays under a new time.
  Future<void> refresh() async {
    if (_disposed) return;
    final n = ++_asked;
    var got = const <(String, FieldBlock)>[];
    try {
      got = await read();
    } catch (e) {
      debugPrint('fieldsAt failed: $e');
    }
    if (_disposed || n < _applied) return;
    _applied = n;
    _blocks.value = got;
  }

  /// Stop reading. A sheet still on the screen keeps what it shows.
  void dispose() {
    _disposed = true;
    follow.removeListener(_changed);
  }
}
