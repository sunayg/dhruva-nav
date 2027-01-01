#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests for version_code.sh: the Android version code a release tag gets.
# Run: scripts/test_version_code.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
fails=0

code() { "$here/version_code.sh" "$1" 2>/dev/null; }

expect() { # tag expected
  local got
  got=$(code "$1") || got="(refused)"
  if [ "$got" != "$2" ]; then
    echo "FAIL: $1 gave $got, want $2"
    fails=$((fails + 1))
  fi
}

refused() { # tag
  if code "$1" >/dev/null; then
    echo "FAIL: $1 was accepted, want refused"
    fails=$((fails + 1))
  fi
}

below() { # lower-tag higher-tag
  local a b
  a=$(code "$1") && b=$(code "$2") || {
    echo "FAIL: $1 or $2 refused"
    fails=$((fails + 1))
    return
  }
  if [ "$a" -ge "$b" ]; then
    echo "FAIL: $1 ($a) is not below $2 ($b)"
    fails=$((fails + 1))
  fi
}

expect v0.1.0 10099
expect v1.2.3 1020399
expect v0.2.0-beta.1 20001
expect v0.2.0-rc.2 20052
# Alpha and beta builds share one count, so a name change never gives a lower
# code: 1.0.0-alpha.7 came after 1.0.0-beta.6.
expect v1.0.0-alpha.7 1000007
below v1.0.0-beta.6 v1.0.0-alpha.7
below v1.0.0-alpha.7 v1.0.0-beta.8
below v1.0.0-alpha.48 v1.0.0-rc.1

# v0.1.0 was published with version code 1; every tag must be above it.
below v0.0.1-beta.1 v0.0.1
[ "$(code v0.0.1-beta.1)" -gt 1 ] || { echo "FAIL: codes must be above 1"; fails=$((fails + 1)); }

below v0.2.0-beta.1 v0.2.0-beta.2
below v0.2.0-beta.48 v0.2.0-rc.1
below v0.2.0-rc.48 v0.2.0
below v0.1.0 v0.1.1
below v0.1.99 v0.2.0
below v0.99.99 v1.0.0
below v1.0.0 v10.0.0

refused 0.1.0
refused v0.1
refused v0.1.0.1
refused v0.100.0
refused v0.1.100
refused v0.1.0-beta
refused v0.1.0-beta.0
refused v0.1.0-beta.49
refused v0.1.0-rc.49
refused v0.1.0-alpha
refused v0.1.0-alpha.0
refused v0.1.0-alpha.49
refused v0.1.0-gamma.1
refused v0.1.0-beta.1x
refused v01.1.0
refused v2100.0.0
refused ""

if [ "$fails" -ne 0 ]; then
  echo "$fails failed"
  exit 1
fi
echo "version_code: all tests passed"
