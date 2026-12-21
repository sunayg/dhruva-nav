// SPDX-License-Identifier: GPL-3.0-or-later

/// Chart symbols of marks, by the `sym` name a GPX file (OpenCPN, Garmin)
/// or Dhruva's own MOB mark gives. An unknown name is a circle.
library;

import 'package:material_ui/material_ui.dart';

import '../mob/mob_symbol.dart';

enum MarkSymbol { pin, circle, anchor, mob, danger, fuel, marina, flag, fish }

const _names = <String, MarkSymbol>{
  'anchor': MarkSymbol.anchor,
  'anchorage': MarkSymbol.anchor,
  'mob': MarkSymbol.mob,
  'man overboard': MarkSymbol.mob,
  'danger': MarkSymbol.danger,
  'skull and crossbones': MarkSymbol.danger,
  'wreck': MarkSymbol.danger,
  'shipwreck': MarkSymbol.danger,
  'fuel': MarkSymbol.fuel,
  'gas station': MarkSymbol.fuel,
  'marina': MarkSymbol.marina,
  'boat ramp': MarkSymbol.marina,
  'fishing area': MarkSymbol.fish,
  'fish': MarkSymbol.fish,
};

const _icons = <MarkSymbol, IconData>{
  MarkSymbol.pin: Icons.place,
  MarkSymbol.circle: Icons.circle,
  MarkSymbol.anchor: Icons.anchor,
  MarkSymbol.danger: Icons.warning,
  MarkSymbol.fuel: Icons.local_gas_station,
  MarkSymbol.marina: Icons.directions_boat,
  MarkSymbol.flag: Icons.flag,
  MarkSymbol.fish: Icons.set_meal,
};

/// The symbol for a `sym` name. No name is the plain pin; a name nobody
/// knows is a circle. Case, spaces, `_`, `-` and `,` do not matter
/// ("Flag, Blue" is a flag).
MarkSymbol markSymbolFor(String? sym) {
  final key = (sym ?? '').trim().toLowerCase().replaceAll(
    RegExp(r'[\s_,-]+'),
    ' ',
  );
  if (key.isEmpty) return MarkSymbol.pin;
  if (key == 'flag' || key.startsWith('flag ')) return MarkSymbol.flag;
  return _names[key] ?? MarkSymbol.circle;
}

/// A mark's symbol in one colour from the theme (no white at night).
class MarkSymbolIcon extends StatelessWidget {
  const MarkSymbolIcon({
    super.key,
    required this.sym,
    required this.size,
    required this.color,
  });

  final String? sym;
  final double size;
  final Color color;

  @override
  Widget build(BuildContext context) => switch (markSymbolFor(sym)) {
    MarkSymbol.mob => SizedBox.square(
      dimension: size,
      child: CustomPaint(painter: MobSymbolPainter(color)),
    ),
    final s => Icon(_icons[s], size: size, color: color),
  };
}
