{
  description = "The hub of Hurdling Cats, and the stand-in for its UI that tests call it through";

  inputs.logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";

  outputs = inputs@{ logos-module-builder, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      # Only what is built, so that other changes to the repository don't rebuild it.
      repo = nixpkgs.lib.fileset.toSource {
        root = ./..;
        fileset = nixpkgs.lib.fileset.unions [ ./. ./../interface ];
      };
      module = system: path: flakeInputs:
        (logos-module-builder.lib.mkLogosModule {
          # The builder copies the crate alone, so the link to interface/ has to become the real thing.
          src = nixpkgs.legacyPackages.${system}.runCommand "hurdling-cats-hub-src" { } ''
            cp -rL ${repo}/${path} $out
          '';
          configFile = ./.. + "/${path}/metadata.json";
          inherit flakeInputs;
        }).packages.${system};
      # Reading another system here would mean building for it. The catalogue reads them all.
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" ] (system:
        let hub = module system "hub" inputs; in
        hub // {
          test-ui-lgx = (module system "hub/test-ui" (inputs // { hurdling_cats_module.packages.${system} = hub; })).lgx;
        });
    in { inherit packages; };
}
