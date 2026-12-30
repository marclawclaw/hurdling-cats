# What the tests run Freenet with: `node`, the program freenet as it was released, and `riverctl`, River's own client.
# Quick builds, as nothing here is about speed. Neither is ever shipped.
{ nixpkgs }:
let
  pkgs = (builtins.getFlake nixpkgs).legacyPackages.${builtins.currentSystem};
  quick = {
    doCheck = false;
    dontCargoUseSystemLibs = true;  # The C libraries that come with the crates, as in their own releases.
    CARGO_PROFILE_RELEASE_LTO = "false";
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16";
    CARGO_PROFILE_RELEASE_OPT_LEVEL = "1";
    CARGO_PROFILE_RELEASE_DEBUG = "0";
  };
in {
  node = pkgs.rustPlatform.buildRustPackage (quick // {
    pname = "freenet";
    version = "1.0.0";
    src = pkgs.fetchFromGitHub {
      owner = "freenet";
      repo = "freenet-core";
      rev = "v1.0.0";
      hash = "sha256-bPeYsGbKXSI7ZCOOUSv2MchdhOXanYsVKGk0h6cUcaw=";
    };
    cargoHash = "sha256-3TeaumWavosaMO3d1EWmUxNPzeGqe062ilvV92R2rgs=";
    cargoBuildFlags = [ "-p" "freenet" "--bin" "freenet" ];
  });
  riverctl = pkgs.rustPlatform.buildRustPackage (quick // rec {
    pname = "riverctl";
    version = "0.2.38";
    src = pkgs.fetchCrate { inherit pname version; hash = "sha256-AH5vwhJCC+hWvVUUTGBsyhgSaYYB6CVKiBXSYQxLXDI="; };
    cargoHash = "sha256-4exF0disXbA5OqsymrW7KuWMEFPVq979skKlmD2jJ3w=";
  });
}
