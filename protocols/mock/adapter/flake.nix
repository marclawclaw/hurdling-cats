{
  description = "Mock chat adapters for Hurdling Cats";

  inputs.logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";

  outputs = inputs@{ logos-module-builder, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      # Only what is built, so that other changes to the repository don't rebuild it.
      repo = nixpkgs.lib.fileset.toSource {
        root = ../../..;
        fileset = nixpkgs.lib.fileset.unions [ ./. ../../../interface ];
      };
      # One source, two modules: the second exists so that two adapters can be loaded at once.
      module = system: number:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          name = "hurdling_cats_mock${number}_module";
          metadata = builtins.toFile "metadata.json" (builtins.replaceStrings
            [ "hurdling_cats_mock_module" "Hurdling Cats: Mock" ]
            [ name "Hurdling Cats: Mock ${number}" ]
            (builtins.readFile ./metadata.json));
          # The builder copies the crate alone, so the link to interface/ has to become the real thing.
          # The module's contract is the shared one under the module's name, plus the test controls.
          src = pkgs.runCommand "${name}-src" { } ''
            cp -rL ${repo}/protocols/mock/adapter $out
            chmod -R u+w $out
            cp ${metadata} $out/metadata.json
            sed -i 's/HurdlingCatsMockModule/HurdlingCatsMock${number}Module/g' $out/rust-lib/src/lib.rs
            {
              sed 's/^module chat_provider {/module ${name} {/; /^}/d' ${repo}/interface/chat_provider.lidl
              cat $out/controls.lidl
              echo '}'
            } > $out/module.lidl
          '';
        in
        (logos-module-builder.lib.mkLogosModule {
          inherit src;
          configFile = metadata;
          flakeInputs = inputs;
        }).packages.${system};
    in {
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ] (system:
        let one = module system ""; two = module system "2"; in {
          lgx = one.lgx;
          lgx2 = two.lgx;
          # What a settings app needs to depend on one.
          lidl = one.lidl;
          lidl2 = two.lidl;
          default = one.default;
        });
    };
}
