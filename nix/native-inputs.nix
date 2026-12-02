{
  fetchFromGitHub,
  fetchurl,
  stdenv,
}:

let
  sources = import ./sources.nix;
  lock = builtins.fromJSON (builtins.readFile ../heron-plugins.lock.json);
  pluginRelease = lock.release;
  pluginPlatform =
    if stdenv.hostPlatform.isDarwin then
      "macos-universal"
    else if stdenv.hostPlatform.isAarch64 then
      "linux-arm64"
    else
      "linux-x64";
  runtime = pluginRelease.assets.${pluginPlatform}.runtime;
in
{
  inherit pluginPlatform pluginRelease;
  pluginFile = runtime.file;
  plugins = fetchurl {
    url = "https://github.com/${lock.repository}/releases/download/v${pluginRelease.version}/${runtime.file}";
    hash = runtime.sha256;
  };
  vst3sdk = fetchFromGitHub {
    owner = "steinbergmedia";
    repo = "vst3sdk";
    inherit (sources.vst3sdk) rev hash;
    fetchSubmodules = true;
  };
  araSdk = fetchFromGitHub {
    owner = "Celemony";
    repo = "ARA_SDK";
    inherit (sources.araSdk) rev hash;
    fetchSubmodules = true;
  };
}
