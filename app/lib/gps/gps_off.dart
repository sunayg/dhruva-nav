// SPDX-License-Identifier: GPL-3.0-or-later

/// Why the device GPS gives nothing, and the words for it: the one place
/// they are chosen.
library;

/// The kinds of "off". Code reads the kind, never the words.
enum GpsOff {
  /// No permission yet, or refused once: Android still asks.
  notAllowed,

  /// Refused for good: only Android's settings can change it.
  refused,

  /// Location is turned off on the device.
  locationOff,

  /// Only approximate location is allowed.
  imprecise,

  /// The stream failed or ended; it is taken again by itself.
  stopped,

  /// The platform could not say whether location may be used.
  unavailable,
}

/// One sentence for the MOB screen, which has no button for it.
String gpsOffSentence(GpsOff off) => switch (off) {
  GpsOff.notAllowed => 'GPS is off.',
  GpsOff.unavailable => "No GPS. Can't get location.",
  GpsOff.refused => 'GPS is off: Android does not let Dhruva use it.',
  GpsOff.locationOff => 'Location is off on this device.',
  GpsOff.imprecise => 'GPS is off: precise location is off.',
  GpsOff.stopped => 'GPS gives no positions. Dhruva keeps trying.',
};

/// The words for [off]: a [title], a line under it, and the one button (null
/// when there is nothing to press). On [linux] the button opens Settings ›
/// GPS, whatever the kind.
({String title, String? detail, String? button}) gpsOffWords(
  GpsOff off, {
  required bool linux,
}) {
  if (linux) {
    return (title: 'No GPS found', detail: null, button: 'Set up');
  }
  final (detail, button) = switch (off) {
    GpsOff.notAllowed => (null, 'Turn on'),
    GpsOff.refused => ('Android does not let Dhruva use it', 'Settings'),
    GpsOff.locationOff => (null, 'Turn on'),
    GpsOff.imprecise => ('Precise location is off', 'Settings'),
    GpsOff.stopped => ('No positions. Dhruva keeps trying.', null),
    GpsOff.unavailable => ("Can't get location", 'Turn on'),
  };
  final title = off == GpsOff.unavailable ? 'NO GPS' : 'GPS is off';
  return (title: title, detail: detail, button: button);
}
