// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:flutter/scheduler.dart';
import 'package:flutter_map/flutter_map.dart';

/// When a tile layer acts on a move of the chart: after the frame that
/// draws it, not at once.
///
/// flutter_map 8.4 prunes old tiles with the camera of the last frame built.
/// A tile still in the image cache loads at once, so after a jump to a place
/// seen before the prune ran with the camera from before the jump: it threw
/// the new tiles away and nothing loaded them again (#235). Waiting a frame
/// lets the layer see the new camera first.
final TileUpdateTransformer afterFrameTileUpdates =
    TileUpdateTransformer.fromHandlers(
      handleData: (event, sink) {
        if (event.wasTriggeredByTap()) return;
        SchedulerBinding.instance
          ..addPostFrameCallback((_) => sink.add(event))
          // A move alone may not have asked for a frame yet.
          ..ensureVisualUpdate();
      },
    );
