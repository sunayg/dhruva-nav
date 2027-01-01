#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Print the Android version code for a release tag.
#
#   scripts/version_code.sh v0.2.0        -> 20099
#   scripts/version_code.sh v0.2.0-beta.3 -> 20003
#   scripts/version_code.sh v1.0.0-alpha.7 -> 1000007
#   scripts/version_code.sh v0.2.0-rc.1   -> 20051
#
# code = major * 1000000 + minor * 10000 + patch * 100 + stage, where stage
# is alpha or beta N (1-48), rc 50 + N (51-98) or 99 for the final release.
# Alpha and beta share one count: after alpha.9 comes beta.10, never beta.1. So
# every later version, and every later pre-release of one version, gets a
# higher code, as Android and Google Play require. Minor and patch stay
# under 100. Any other tag is refused with a plain message.
set -euo pipefail

tag="${1:-}"
re='^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]?)\.(0|[1-9][0-9]?)(-(alpha|beta|rc)\.([1-9][0-9]?))?$'
if ! [[ "$tag" =~ $re ]]; then
  echo "Tag '$tag' cannot become an Android version code. Use vMAJOR.MINOR.PATCH, optionally with -alpha.N, -beta.N or -rc.N (N from 1 to 48); minor and patch below 100." >&2
  exit 1
fi
major=${BASH_REMATCH[1]}
minor=${BASH_REMATCH[2]}
patch=${BASH_REMATCH[3]}
kind=${BASH_REMATCH[5]}
n=${BASH_REMATCH[6]}

case "$kind" in
  "") stage=99 ;;
  alpha | beta) stage=$n ;;
  rc) stage=$((50 + n)) ;;
esac
if [ -n "$kind" ] && [ "$n" -gt 48 ]; then
  echo "Tag '$tag': pre-release number $n is above 48." >&2
  exit 1
fi

code=$((major * 1000000 + minor * 10000 + patch * 100 + stage))
# Google Play's limit.
if [ "$code" -gt 2100000000 ]; then
  echo "Tag '$tag': version code $code is above Google Play's limit 2100000000." >&2
  exit 1
fi
echo "$code"
