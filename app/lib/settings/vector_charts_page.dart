// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'settings_deps.dart';
import 'vector_settings_section.dart';

/// Settings › Charts › Vector charts: depths (they save by themselves),
/// display category and the text switches of vector charts.
class VectorChartsPage extends StatelessWidget {
  const VectorChartsPage({super.key, required this.deps});

  final SettingsDeps deps;

  @override
  Widget build(BuildContext context) => DhruvaPage(
    key: const Key('vectorChartsPage'),
    api: deps.api,
    title: 'Vector charts',
    child: ListView(
      padding: EdgeInsets.all(DhruvaSizes.of(context).pagePad),
      children: [VectorSettingsSection(api: deps.api)],
    ),
  );
}
