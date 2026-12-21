// SPDX-License-Identifier: GPL-3.0-or-later

/// Credit and liability texts for the built-in tide data.
library;

/// From `crates/dhruva-tides/data/xtide/COPYING` (XTide free harmonics
/// set, David Flater): the origin note and the liability notice, copied
/// word for word apart from line breaks.
const xtideOrigin =
    'All data originated with the Center for Operational Oceanic Products '
    'and Services (CO-OPS), National Ocean Service (NOS), National Oceanic '
    'and Atmospheric Administration (NOAA), U.S.A. They were processed and '
    'modified for use with XTide by David Flater. This modified version of '
    'NOS data is not official government material, is not identical to the '
    'data as originally provided, and may introduce errors that were not '
    'present in the source data.';

/// From the same file: "From David Flater", in paragraphs.
const xtideLiability = <String>[
  'NOT FOR NAVIGATION',
  'DO NOT RELY ON THIS DATA FILE FOR DECISIONS THAT CAN RESULT IN HARM TO '
      'ANYONE OR ANYTHING.',
  'Highly trustworthy tide predictions cannot be achieved on a zero '
      "budget. If you need guaranteed results, don't use these data! "
      'Contact the tide authority for your region (NOAA in the U.S.).',
  'The user assumes the entire risk related to any use, misuse, or '
      'redistribution of these data. David Flater is providing these data '
      '"as is," and WITHOUT ANY WARRANTY; without any warranty that their '
      'use will NOT INFRINGE ANY RIGHTS, and without even the implied '
      'warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.',
  'In no event will David Flater be liable to you or to any third party '
      'for any direct, indirect, incidental, consequential, special or '
      'exemplary damages or lost profit resulting from any use, misuse, or '
      'redistribution of these data.',
];

/// Plain words for the third part of the same file (the NOS disclaimer):
/// the data is "as is" and NOS takes no liability.
const xtideNos =
    'NOS provides its data "as is", and is not liable for any use of it.';

/// The licence of the TICON constants file.
const ticonLicenceUrl = 'https://creativecommons.org/licenses/by-sa/4.0/';
