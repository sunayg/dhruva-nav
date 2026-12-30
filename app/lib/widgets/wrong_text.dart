// SPDX-License-Identifier: GPL-3.0-or-later

import '../engine/engine_api.dart';

/// Said in place of why, when the engine gave no words of its own. The kind
/// of error goes to the log only.
const somethingWentWrongText = 'Something went wrong. Try again.';

/// The engine failed and said nothing about why.
bool isWordlessError(Object e) => e is BridgeError && e.message.isEmpty;

/// What follows a finished sentence about [e]: [somethingWentWrongText] when
/// the engine gave no words, else nothing.
String wrongTail(Object e) =>
    isWordlessError(e) ? ' $somethingWentWrongText' : '';
