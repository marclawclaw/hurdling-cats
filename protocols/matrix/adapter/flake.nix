{
  description = "Matrix for Hurdling Cats, and the stand-in for its settings app that tests call it through";

  inputs.logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";

  outputs = inputs@{ logos-module-builder, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      # Only what is built, so that other changes to the repository don't rebuild it.
      repo = nixpkgs.lib.fileset.toSource {
        root = ../../..;
        fileset = nixpkgs.lib.fileset.unions [ ./. ../../../interface ];
      };
      name = "hurdling_cats_matrix_module";
      build = system: args: (logos-module-builder.lib.mkLogosModule args).packages.${system};
      # The builder copies the crate alone, so the link to interface/ has to become the real thing.
      # The module's contract is the shared one under the module's name, plus the settings app's calls.
      source = system: nixpkgs.legacyPackages.${system}.runCommand "${name}-src" { } ''
        cp -rL ${repo}/protocols/matrix/adapter $out
        chmod -R u+w $out
        {
          sed 's/^module chat_provider {/module ${name} {/; /^}/d' ${repo}/interface/chat_provider.lidl
          cat $out/settings.lidl
          echo '}'
        } > $out/module.lidl
      '';
    in {
      # Reading another system here would mean building for it. The catalogue reads them all.
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" ] (system:
        let adapter = build system { src = source system; configFile = ./metadata.json; flakeInputs = inputs; }; in
        adapter // {
          test-ui-lgx = (build system {
            src = ./test-ui;
            configFile = ./test-ui/metadata.json;
            flakeInputs = inputs // { ${name}.packages.${system} = adapter; };
          }).lgx;
        });
    };
}
