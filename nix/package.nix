{
  lib,
  pkgs,
  stdenv,
  rustPlatform,
  rustfmt,
  fetchFromGitHub,
  fetchurl,
  cmake,
  pkg-config,
  unzip,
  jq,
  makeWrapper,
}:

let
  inputs = import ./native-inputs.nix { inherit stdenv fetchurl fetchFromGitHub; };
  inherit (stdenv.hostPlatform) isDarwin isLinux;
  program = "heron-native-desktop";
in
rustPlatform.buildRustPackage {
  pname = "heron";
  version = lib.trim (builtins.readFile ../VERSION);
  src = lib.cleanSource ../.;
  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    program
    "-p"
    "heron-vst3-host"
    "-p"
    "heron-clap-host"
    "--bins"
  ];
  cargoTestFlags = [
    "-p"
    "heron-project-document"
    "-p"
    "heron-native-updater"
    "-p"
    "heron-project-storage"
    "-p"
    "heron-project-container"
  ];
  nativeBuildInputs = [
    rustPlatform.bindgenHook
    rustfmt
    cmake
    pkg-config
    unzip
    jq
    makeWrapper
  ]
  ++ lib.optionals isLinux [
    pkgs.autoPatchelfHook
    pkgs.wrapGAppsHook4
  ];
  buildInputs = lib.optionals isLinux [
    pkgs.alsa-lib
    pkgs.gtk4
    pkgs.gtk3
    pkgs.harfbuzz
    pkgs.fontconfig
    pkgs.freetype
    pkgs.libX11
    pkgs.libXcursor
    pkgs.libXrandr
    pkgs.libXinerama
    pkgs.libXext
    pkgs.libxcb
    pkgs.libxkbcommon
    pkgs.libGL
    stdenv.cc.cc.lib
  ];
  dontUseCmakeConfigure = true;
  dontWrapGApps = true;
  postPatch = ''
    mkdir -p third_party/vst3sdk third_party/ARA_SDK
    cp -r ${inputs.vst3sdk}/. third_party/vst3sdk/
    cp -r ${inputs.araSdk}/. third_party/ARA_SDK/
    mkdir -p plugin-release
    unzip -q ${inputs.plugins} -d plugin-release
    jq -e --arg platform '${inputs.pluginPlatform}' \
      --arg version '${inputs.pluginRelease.version}' --arg source '${inputs.pluginRelease.sourceCommit}' \
      '.schemaVersion == 1 and .platform == $platform and .version == $version and .sourceCommit == $source' \
      plugin-release/bundle-manifest.json >/dev/null
    cp plugin-release/bundle-manifest.json plugin-release/bundles/
  '';
  installPhase = ''
    runHook preInstall
    cmake -S packaging/native -B native-install \
      -DHERON_BIN_DIR="$PWD/target/${stdenv.hostPlatform.rust.rustcTarget}/release" \
      -DHERON_PLUGIN_DIR="$PWD/plugin-release/bundles"
    cmake --install native-install --prefix "$out${lib.optionalString isDarwin "/Applications"}"
    ${lib.optionalString isDarwin ''
      mkdir -p "$out/bin"
      makeWrapper "$out/Applications/Heron Native.app/Contents/MacOS/${program}" "$out/bin/${program}"
    ''}
    ln -s ${program} "$out/bin/heron"
    runHook postInstall
  '';
  postFixup = lib.optionalString isLinux ''
    wrapProgram "$out/bin/${program}" "''${gappsWrapperArgs[@]}"
  '';
  # The universal VST3 release carries its own macOS code signatures.
  dontStrip = isDarwin;
  meta = {
    mainProgram = "heron";
    description = "Heron digital audio workstation with the native NSH desktop";
    homepage = "https://heron.minori.live/";
    license = lib.licenses.gpl3Only;
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
      "x86_64-darwin"
      "aarch64-darwin"
    ];
  };
}
