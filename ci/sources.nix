# The source of what a package of ours is built from besides this repository: `vendor`, the crates in its
# lock file as the builder gets them, and `sdk`, the Logos SDK that the builder adds.
{ nixpkgs, adapter }:
let
  pkgs = (builtins.getFlake nixpkgs).legacyPackages.x86_64-linux;
  node = (builtins.fromJSON (builtins.readFile (adapter + "/flake.lock"))).nodes.logos-rust-sdk.locked;
in {
  vendor = pkgs.rustPlatform.importCargoLock {
    lockFile = adapter + "/rust-lib/Cargo.lock";
    allowBuiltinFetchGit = true;
  };
  sdk = pkgs.runCommand "logos-rust-sdk-source" { } "cp -r ${builtins.fetchTree node} $out";
}
