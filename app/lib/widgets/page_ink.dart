// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

/// An [InkWell] for a row that stands on the page's margin: the hover and
/// pressed grey reaches [reach] past it on both sides, so it never ends at
/// the letters.
class PageInk extends InkWell {
  const PageInk({super.key, required this.reach, super.onTap, super.child});

  final double reach;

  @override
  RectCallback? getRectCallback(RenderBox referenceBox) =>
      () =>
          Offset(-reach, 0) &
          Size(referenceBox.size.width + 2 * reach, referenceBox.size.height);
}
