// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'vector_settings_section.dart';

/// Settings › Charts › Vector charts: depths, display category and the
/// text switches of vector charts.
class VectorChartsPage extends StatelessWidget {
  const VectorChartsPage({super.key, required this.api});

  final EngineApi api;

  @override
  Widget build(BuildContext context) => DhruvaPage(
    key: const Key('vectorChartsPage'),
    api: api,
    title: 'Vector charts',
    child: ListView(
      padding: EdgeInsets.all(DhruvaSizes.of(context).pagePad),
      children: [VectorSettingsSection(api: api)],
    ),
  );
}
