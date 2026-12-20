# Dhruva watch app (Zepp OS)

Skeleton only. The real watch app is built in stage 7. Today the project
builds and its single page shows "Dhruva" in 64 px centred text.

- Target: Amazfit T-Rex 3 (480 px round), Zepp OS API level 3.0 or newer.
- Config: `app.json` (config v3). `appId` 20001 is the Zeus template
  placeholder; replace it with a real id from the Zepp developer portal
  before any release.

## Build

    cd watch
    npm install       # editor type definitions only (@zeppos/device-types);
                      # not needed to build
    zeus build        # writes a .zab under dist/

## Open risk (spec 5.3)

Whether the phone-to-watch link works with no internet (on a boat) is not
known. It must be tested before stage 7 starts. The earlier Zepp OS project
dropped direct BLE in favour of the side-service route, and that route may
depend on the Zepp phone app's cloud. This spike decides how the watch gets
position, route and alarm data.

## Licence

GPL-3.0-or-later. Every source file starts with an SPDX header.
