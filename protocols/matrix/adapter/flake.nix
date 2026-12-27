{
  description = "Matrix for Hurdling Cats";

  inputs.logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";

  outputs = inputs@{ logos-module-builder, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      # The builder copies the crate alone, so the link to interface/ has to become the real thing.
      source = system: nixpkgs.legacyPackages.${system}.runCommand "hurdling-cats-matrix-src" { } ''
        cp -rL ${../../..}/protocols/matrix/adapter $out
      '';
    in {
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ] (system:
        (logos-module-builder.lib.mkLogosModule {
          src = source system;
          configFile = ./metadata.json;
          flakeInputs = inputs;
        }).packages.${system});
    };
}
