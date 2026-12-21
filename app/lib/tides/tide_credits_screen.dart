// SPDX-License-Identifier: GPL-3.0-or-later

import 'package:material_ui/material_ui.dart';

import '../engine/engine_api.dart';
import '../theme.dart';
import '../widgets/dhruva_page.dart';
import 'tide_credit_texts.dart';

/// Where the built-in tide data comes from: licence and attribution for
/// each set.
class TideCreditsScreen extends StatelessWidget {
  const TideCreditsScreen({super.key, required this.api});

  final EngineApi api;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sizes = DhruvaSizes.of(context);
    final heading = theme.textTheme.titleLarge?.copyWith(
      fontWeight: FontWeight.w800,
    );
    final body = sizes.rowDetail(theme.textTheme);
    Widget para(String text) => Padding(
      padding: EdgeInsets.only(top: sizes.gap),
      child: Text(text, style: body),
    );
    return DhruvaPage(
      api: api,
      title: 'Tide data credits',
      child: ListView(
        key: const Key('tideCredits'),
        padding: EdgeInsets.all(sizes.pagePad),
        children: [
          Text('XTide (built in)', style: heading),
          para(
            "Data from NOAA's National Ocean Service via XTide (David "
            'Flater). Public domain. Not official NOAA predictions.',
          ),
          para(xtideOrigin),
          for (final p in xtideLiability) para(p),
          para(xtideNos),
          SizedBox(height: sizes.sectionGap),
          Text('TICON (built in)', style: heading),
          para(
            'Tide constants from TICON, DGFI-TUM (Deutsches Geodätisches '
            'Forschungsinstitut der Technischen Universität München), '
            'licence CC BY-SA 4.0 ($ticonLicenceUrl).',
          ),
          para(
            'The TICON tide file was compiled by OpenCPN and Dhruva ships it '
            'unchanged.',
          ),
          para(
            'TICON is built from sea level records, some of them for '
            'non-commercial use only. The licence of the constants may '
            'carry that limit.',
          ),
          para('Predictions, not for primary navigation.'),
        ],
      ),
    );
  }
}
