# `riverctl`, River's own client, as the tests' other person. A quick build, as nothing here is about speed. It is never
# shipped. The program freenet comes from protocols/freenet/adapter#freenet.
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
  riverctl = pkgs.rustPlatform.buildRustPackage (quick // rec {
    pname = "riverctl";
    version = "0.2.38";
    src = pkgs.fetchCrate { inherit pname version; hash = "sha256-AH5vwhJCC+hWvVUUTGBsyhgSaYYB6CVKiBXSYQxLXDI="; };
    cargoHash = "sha256-4exF0disXbA5OqsymrW7KuWMEFPVq979skKlmD2jJ3w=";
  });
}
