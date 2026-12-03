cmake_minimum_required(VERSION 3.25)
project(HeronNative LANGUAGES NONE)
get_filename_component(ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../.." ABSOLUTE)
file(STRINGS "${ROOT}/VERSION" HERON_VERSION LIMIT_COUNT 1)
set(HERON_BIN_DIR "${ROOT}/target/release" CACHE PATH "Directory of the three compiled host executables")
set(HERON_PLUGIN_DIR "${ROOT}/target/bundles" CACHE PATH "Verified built-in plug-in bundles")
if(NOT EXISTS "${HERON_PLUGIN_DIR}/bundle-manifest.json")
  message(FATAL_ERROR "Prepare the locked plug-in release with mise run plugins:prepare")
endif()

if(APPLE)
  set(bin "Heron Native.app/Contents/MacOS")
  set(resources "Heron Native.app/Contents/Resources")
  configure_file(Info.plist.in Info.plist @ONLY)
  install(FILES "${CMAKE_CURRENT_BINARY_DIR}/Info.plist" DESTINATION "Heron Native.app/Contents")
  install(FILES "${ROOT}/apps/desktop/build/icon.icns" DESTINATION "${resources}")
  set(CPACK_GENERATOR DragNDrop)
elseif(WIN32)
  set(bin bin)
  set(resources bin)
  set(suffix ".exe")
  set(CPACK_GENERATOR NSIS)
  set(CPACK_PACKAGE_EXECUTABLES heron-native-desktop "Heron Native")
  set(CPACK_NSIS_MUI_ICON "${ROOT}/apps/desktop/build/icon.ico")
  set(CPACK_NSIS_DISPLAY_NAME "Heron Native")
  set(CPACK_NSIS_INSTALLED_ICON_NAME "bin\\heron-native-desktop.exe")
  # Register Open With while preserving the user's current default DAW.
  set(CPACK_NSIS_EXTRA_INSTALL_COMMANDS [=[
    WriteRegStr SHCTX "Software\Classes\Heron.Native.Project" "" "Heron Studio or Live project"
    WriteRegStr SHCTX "Software\Classes\Heron.Native.Project\DefaultIcon" "" "$INSTDIR\bin\heron-native-desktop.exe,0"
    WriteRegStr SHCTX "Software\Classes\Heron.Native.Project\shell\open\command" "" '"$INSTDIR\bin\heron-native-desktop.exe" "%1"'
    WriteRegStr SHCTX "Software\Classes\.hrs\OpenWithProgids" "Heron.Native.Project" ""
    WriteRegStr SHCTX "Software\Classes\.heron\OpenWithProgids" "Heron.Native.Project" ""
    WriteRegStr SHCTX "Software\Classes\.hrl\OpenWithProgids" "Heron.Native.Project" ""
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ]=])
  set(CPACK_NSIS_EXTRA_UNINSTALL_COMMANDS [=[
    DeleteRegValue SHCTX "Software\Classes\.hrs\OpenWithProgids" "Heron.Native.Project"
    DeleteRegValue SHCTX "Software\Classes\.heron\OpenWithProgids" "Heron.Native.Project"
    DeleteRegValue SHCTX "Software\Classes\.hrl\OpenWithProgids" "Heron.Native.Project"
    DeleteRegKey SHCTX "Software\Classes\Heron.Native.Project"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ]=])
else()
  set(bin bin)
  set(resources share/heron-native)
  install(FILES heron-native.desktop DESTINATION share/applications)
  install(FILES heron-project.xml DESTINATION share/mime/packages)
  install(FILES "${ROOT}/apps/desktop/build/icons/256x256.png"
    DESTINATION share/icons/hicolor/256x256/apps RENAME heron-native.png)
  set(CPACK_GENERATOR TGZ)
endif()

foreach(program heron-native-desktop heron-vst3-probe heron-clap-probe)
  install(PROGRAMS "${HERON_BIN_DIR}/${program}${suffix}" DESTINATION "${bin}")
endforeach()
install(DIRECTORY "${HERON_PLUGIN_DIR}/" DESTINATION "${resources}/plugins")
install(FILES "${ROOT}/THIRD_PARTY_NOTICES.txt" "${ROOT}/LICENSE" DESTINATION "${resources}")
install(FILES
  "${ROOT}/crates/native-ui/fonts/LICENSE-Inter"
  "${ROOT}/crates/native-ui/fonts/LICENSE-Cascadia"
  "${ROOT}/crates/native-ui/LICENSE-Lucide"
  DESTINATION "${resources}/licenses")

set(CPACK_PACKAGE_NAME "Heron Native")
set(CPACK_VERBATIM_VARIABLES YES)
set(CPACK_PACKAGE_VENDOR "minori-live")
set(CPACK_PACKAGE_VERSION "${HERON_VERSION}")
set(CPACK_PACKAGE_DIRECTORY "${ROOT}/release/native")
set(CPACK_PACKAGE_FILE_NAME "Heron-Native-${HERON_VERSION}-${CMAKE_SYSTEM_NAME}-${CMAKE_SYSTEM_PROCESSOR}")
set(CPACK_PACKAGE_INSTALL_DIRECTORY "Heron Native")
set(release_diagnostics OFF)
if("$ENV{HERON_RELEASE_BUILD}" STREQUAL "true")
  set(release_diagnostics ON)
endif()
option(HERON_DIAGNOSTICS_SMOKE "Build the native SDK for a local diagnostics smoke test" OFF)
if(release_diagnostics OR HERON_DIAGNOSTICS_SMOKE)
  if(APPLE)
    set(CMAKE_OSX_ARCHITECTURES "arm64;x86_64")
  endif()
  add_subdirectory(diagnostics)
endif()
if(release_diagnostics)
  file(WRITE "${CMAKE_CURRENT_BINARY_DIR}/heron-release" "${HERON_VERSION}\n")
  if(APPLE)
    install(FILES "${CMAKE_CURRENT_BINARY_DIR}/heron-release" DESTINATION "${resources}")
  else()
    install(FILES "${CMAKE_CURRENT_BINARY_DIR}/heron-release" DESTINATION "${bin}")
  endif()
endif()
include(CPack)
