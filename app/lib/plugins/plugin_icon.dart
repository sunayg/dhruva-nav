// SPDX-License-Identifier: GPL-3.0-or-later

/// The icons a plugin can ask for by name in its `plugin.toml` (#342). The
/// app only looks up the word: it never picks an icon by a plugin's id or
/// name. Every icon is a const, so icon tree shaking keeps working.
///
/// The set leaves out the icons of Dhruva's own places and of safety. Names
/// can be added in any release, never removed. `docs/plugins/
/// writing-a-plugin.md` lists them for plugin authors.
library;

import 'package:material_ui/material_ui.dart';

const pluginIcons = <String, IconData>{
  'wind': Icons.air,
  'cloud': Icons.cloud,
  'rain': Icons.water_drop,
  'sun': Icons.wb_sunny,
  'moon': Icons.nightlight,
  'snow': Icons.ac_unit,
  'thermometer': Icons.thermostat,
  'fork': Icons.alt_route,
  'sailboat': Icons.sailing,
  'compass': Icons.explore,
  'globe': Icons.public,
  'satellite': Icons.satellite_alt,
  'radio': Icons.radio,
  'phone': Icons.phone,
  'people': Icons.groups,
  'camera': Icons.photo_camera,
  'book': Icons.menu_book,
  'list': Icons.checklist,
  'calendar': Icons.calendar_month,
  'clock': Icons.schedule,
  'chart': Icons.bar_chart,
  'gauge': Icons.speed,
  'ruler': Icons.straighten,
  'calculator': Icons.calculate,
  'fuel': Icons.local_gas_station,
  'battery': Icons.battery_full,
  'tools': Icons.build,
  'star': Icons.star,
};

/// The icon for a plugin's icon [name]: the puzzle piece for none, or for a
/// name this app does not know.
IconData pluginIcon(String? name) => pluginIcons[name] ?? Icons.extension;
