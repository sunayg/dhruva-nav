// SPDX-License-Identifier: GPL-3.0-or-later

/// What a colour mode paints vector charts with: the engine's S-52 colour
/// table, its symbol table and the mode's symbol atlas.
library;

import 'dart:typed_data';
import 'dart:ui' as ui;

import '../../engine/engine_api.dart';

/// The colour an unknown colour id paints (the engine's `UNKNOWN_COLOUR`).
const ui.Color kUnknownS52Colour = ui.Color(0xFFFF00FF);

/// The colours, symbols and atlas of one colour mode. Immutable: a new
/// atlas makes a new style, so cached label drawing is rebuilt for it.
class VectorStyle {
  VectorStyle({
    required this.mode,
    required Uint8List rgba,
    required List<S52SymbolDto> symbols,
    this.atlas,
    this.textOutline,
    this.textPlates = false,
  }) : colours = _colours(rgba),
       symbols = {for (final s in symbols) s.id: s};

  VectorStyle._(
    this.mode,
    this.colours,
    this.symbols,
    this.atlas,
    this.textOutline,
    this.textPlates,
  );

  final ColourModeDto mode;

  /// By colour id.
  final List<ui.Color> colours;

  /// By symbol id.
  final Map<int, S52SymbolDto> symbols;

  /// The mode's atlas; null until it is decoded (symbols are not drawn
  /// until then). Owned by the layer, which disposes of it.
  final ui.Image? atlas;

  /// The colour id every text is outlined in; none when null.
  final int? textOutline;

  /// Every text is a little larger, bold, and stands on a small solid label
  /// in the colour [textOutline] names, in place of the outline.
  final bool textPlates;

  VectorStyle withAtlas(ui.Image? atlas) =>
      VectorStyle._(mode, colours, symbols, atlas, textOutline, textPlates);

  ui.Color colour(int id) =>
      id < colours.length ? colours[id] : kUnknownS52Colour;

  static List<ui.Color> _colours(Uint8List rgba) => [
    for (var i = 0; i + 3 < rgba.length; i += 4)
      ui.Color.fromARGB(rgba[i + 3], rgba[i], rgba[i + 1], rgba[i + 2]),
  ];
}

/// Decodes an atlas PNG. Throws if it is not an image.
Future<ui.Image> decodeAtlas(Uint8List png) async {
  final codec = await ui.instantiateImageCodec(png);
  try {
    return (await codec.getNextFrame()).image;
  } finally {
    codec.dispose();
  }
}
