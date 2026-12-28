# SPDX-License-Identifier: GPL-3.0-or-later

# Project-level configuration.
cmake_minimum_required(VERSION 3.13)
project(runner LANGUAGES CXX)

# The name of the executable created for the application. Change this to change
# the on-disk name of your application.
set(BINARY_NAME "dhruva")
# The unique GTK application identifier for this application. See:
# https://wiki.gnome.org/HowDoI/ChooseApplicationID
set(APPLICATION_ID "org.dhruvanav.dhruva")

# Explicitly opt in to modern CMake behaviors to avoid warnings with recent
# versions of CMake.
cmake_policy(SET CMP0063 NEW)

# Load bundled libraries from the lib/ directory relative to the binary.
set(CMAKE_INSTALL_RPATH "$ORIGIN/lib")

# Root filesystem for cross-building.
if(FLUTTER_TARGET_PLATFORM_SYSROOT)
  set(CMAKE_SYSROOT ${FLUTTER_TARGET_PLATFORM_SYSROOT})
  set(CMAKE_FIND_ROOT_PATH ${CMAKE_SYSROOT})
  set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
  set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
  set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
  set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
endif()

# Define build configuration options.
if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
  set(CMAKE_BUILD_TYPE "Debug" CACHE
    STRING "Flutter build mode" FORCE)
  set_property(CACHE CMAKE_BUILD_TYPE PROPERTY STRINGS
    "Debug" "Profile" "Release")
endif()

# Compilation settings that should be applied to most targets.
#
# Be cautious about adding new options here, as plugins use this function by
# default. In most cases, you should add new options to specific targets instead
# of modifying this function.
function(APPLY_STANDARD_SETTINGS TARGET)
  target_compile_features(${TARGET} PUBLIC cxx_std_14)
  target_compile_options(${TARGET} PRIVATE -Wall -Werror)
  target_compile_options(${TARGET} PRIVATE "$<$<NOT:$<CONFIG:Debug>>:-O3>")
  target_compile_definitions(${TARGET} PRIVATE "$<$<NOT:$<CONFIG:Debug>>:NDEBUG>")
endfunction()

# Flutter library and tool build rules.
set(FLUTTER_MANAGED_DIR "${CMAKE_CURRENT_SOURCE_DIR}/flutter")
add_subdirectory(${FLUTTER_MANAGED_DIR})

# System-level dependencies.
find_package(PkgConfig REQUIRED)
pkg_check_modules(GTK REQUIRED IMPORTED_TARGET gtk+-3.0)

# Application build; see runner/CMakeLists.txt.
add_subdirectory("runner")

# Run the Flutter tool portions of the build. This must not be removed.
add_dependencies(${BINARY_NAME} flutter_assemble)

# === Rust engine ===
# Build the bridge crate (app/rust, a member of the repo-root Cargo
# workspace) with cargo and ship libdhruva_bridge.so in the bundle's lib/.
# Always a release build: debug-built tile rendering is far too slow.
# lib/main.dart loads it from <executable dir>/lib/.
get_filename_component(DHRUVA_REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
find_program(CARGO cargo HINTS "$ENV{HOME}/.cargo/bin" REQUIRED)
set(DHRUVA_BRIDGE_LIB "${DHRUVA_REPO_ROOT}/target/release/libdhruva_bridge.so")
# Always run cargo; it rebuilds only what changed.
add_custom_target(dhruva_bridge ALL
  COMMAND "${CARGO}" build --release -p dhruva_bridge
          --manifest-path "${DHRUVA_REPO_ROOT}/Cargo.toml"
  WORKING_DIRECTORY "${DHRUVA_REPO_ROOT}"
  BYPRODUCTS "${DHRUVA_BRIDGE_LIB}"
  COMMENT "Building the Rust engine (cargo build --release -p dhruva_bridge)"
  USES_TERMINAL
)
add_dependencies(${BINARY_NAME} dhruva_bridge)

# The plugin host (crates/dhruva-plugin-host): a separate program the engine
# starts for plugins, so Wasmtime never loads into the app. It ships next to
# the bridge in lib/ (lib/dhruva-plugin-host); the app finds it there.
set(DHRUVA_PLUGIN_HOST "${DHRUVA_REPO_ROOT}/target/release/dhruva-plugin-host")
add_custom_target(dhruva_plugin_host ALL
  COMMAND "${CARGO}" build --release -p dhruva-plugin-host --bin dhruva-plugin-host
          --manifest-path "${DHRUVA_REPO_ROOT}/Cargo.toml"
  WORKING_DIRECTORY "${DHRUVA_REPO_ROOT}"
  BYPRODUCTS "${DHRUVA_PLUGIN_HOST}"
  COMMENT "Building the plugin host (cargo build --release -p dhruva-plugin-host)"
  USES_TERMINAL
)
# One cargo at a time: the two targets share one target folder.
add_dependencies(dhruva_plugin_host dhruva_bridge)
add_dependencies(${BINARY_NAME} dhruva_plugin_host)

# Dhruva's MCP server (crates/dhruvad): a separate program an AI app starts,
# so the MCP library never loads into the app. It ships in lib/ (lib/dhruvad);
# Settings > Connected apps shows that path.
set(DHRUVAD "${DHRUVA_REPO_ROOT}/target/release/dhruvad")
add_custom_target(dhruva_mcp_server ALL
  COMMAND "${CARGO}" build --release -p dhruvad --bin dhruvad
          --manifest-path "${DHRUVA_REPO_ROOT}/Cargo.toml"
  WORKING_DIRECTORY "${DHRUVA_REPO_ROOT}"
  BYPRODUCTS "${DHRUVAD}"
  COMMENT "Building Dhruva's MCP server (cargo build --release -p dhruvad)"
  USES_TERMINAL
)
add_dependencies(dhruva_mcp_server dhruva_plugin_host)
add_dependencies(${BINARY_NAME} dhruva_mcp_server)

# Only the install-generated bundle's copy of the executable will launch
# correctly, since the resources must in the right relative locations. To avoid
# people trying to run the unbundled copy, put it in a subdirectory instead of
# the default top-level location.
set_target_properties(${BINARY_NAME}
  PROPERTIES
  RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/intermediates_do_not_run"
)


# Generated plugin build rules, which manage building the plugins and adding
# them to the application.
include(flutter/generated_plugins.cmake)


# === Installation ===
# By default, "installing" just makes a relocatable bundle in the build
# directory.
set(BUILD_BUNDLE_DIR "${PROJECT_BINARY_DIR}/bundle")
if(CMAKE_INSTALL_PREFIX_INITIALIZED_TO_DEFAULT)
  set(CMAKE_INSTALL_PREFIX "${BUILD_BUNDLE_DIR}" CACHE PATH "..." FORCE)
endif()

# Start with a clean build bundle directory every time.
install(CODE "
  file(REMOVE_RECURSE \"${BUILD_BUNDLE_DIR}/\")
  " COMPONENT Runtime)

set(INSTALL_BUNDLE_DATA_DIR "${CMAKE_INSTALL_PREFIX}/data")
set(INSTALL_BUNDLE_LIB_DIR "${CMAKE_INSTALL_PREFIX}/lib")

install(TARGETS ${BINARY_NAME} RUNTIME DESTINATION "${CMAKE_INSTALL_PREFIX}"
  COMPONENT Runtime)

install(FILES "${FLUTTER_ICU_DATA_FILE}" DESTINATION "${INSTALL_BUNDLE_DATA_DIR}"
  COMPONENT Runtime)

install(FILES "${FLUTTER_LIBRARY}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  COMPONENT Runtime)

install(FILES "${DHRUVA_BRIDGE_LIB}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  COMPONENT Runtime)

# PROGRAMS, not FILES: the host must keep its executable bit.
install(PROGRAMS "${DHRUVA_PLUGIN_HOST}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  COMPONENT Runtime)

install(PROGRAMS "${DHRUVAD}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
  COMPONENT Runtime)

foreach(bundled_library ${PLUGIN_BUNDLED_LIBRARIES})
  install(FILES "${bundled_library}"
    DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
    COMPONENT Runtime)
endforeach(bundled_library)

# Copy the native assets provided by the hook/build.dart from all packages.
set(NATIVE_ASSETS_DIR "${PROJECT_BUILD_DIR}native_assets/linux/")
install(DIRECTORY "${NATIVE_ASSETS_DIR}"
   DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
   COMPONENT Runtime)

# Fully re-copy the assets directory on each build to avoid having stale files
# from a previous install.
set(FLUTTER_ASSET_DIR_NAME "flutter_assets")
install(CODE "
  file(REMOVE_RECURSE \"${INSTALL_BUNDLE_DATA_DIR}/${FLUTTER_ASSET_DIR_NAME}\")
  " COMPONENT Runtime)
install(DIRECTORY "${PROJECT_BUILD_DIR}/${FLUTTER_ASSET_DIR_NAME}"
  DESTINATION "${INSTALL_BUNDLE_DATA_DIR}" COMPONENT Runtime)

# App icon: the window icon (data/icon.png) and, for packagers, a desktop
# file and hicolor icons under share/.
install(FILES "icons/hicolor/256x256/apps/${APPLICATION_ID}.png"
  DESTINATION "${INSTALL_BUNDLE_DATA_DIR}" RENAME "icon.png" COMPONENT Runtime)
install(DIRECTORY "icons/hicolor"
  DESTINATION "${CMAKE_INSTALL_PREFIX}/share/icons" COMPONENT Runtime)
install(FILES "${APPLICATION_ID}.desktop"
  DESTINATION "${CMAKE_INSTALL_PREFIX}/share/applications" COMPONENT Runtime)

# Install the AOT library on non-Debug builds only.
if(NOT CMAKE_BUILD_TYPE MATCHES "Debug")
  install(FILES "${AOT_LIBRARY}" DESTINATION "${INSTALL_BUNDLE_LIB_DIR}"
    COMPONENT Runtime)
endif()
