{
  description = "Freenet for Hurdling Cats, and the stand-in for its settings app that tests call it through";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";
    # The input's name is the dependency's name, which is how the builder finds it.
    freenet_node_module = {
      url = "github:marclawclaw/freenet-logos-module/1a0e15abb56e708f0886898cf7c45b38c8888a42";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
  };

  outputs = inputs@{ logos-module-builder, freenet_node_module, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      # Only what is built, so that other changes to the repository don't rebuild it.
      repo = nixpkgs.lib.fileset.toSource {
        root = ../../..;
        fileset = nixpkgs.lib.fileset.unions [ ./. ../../../interface ];
      };
      name = "hurdling_cats_freenet_module";
      build = system: args: (logos-module-builder.lib.mkLogosModule args).packages.${system};
      # The builder copies the crate alone, so the link to interface/ has to become the real thing.
      # The module's contract is the shared one under the module's name, plus the settings app's calls.
      source = system: nixpkgs.legacyPackages.${system}.runCommand "${name}-src" { } ''
        cp -rL ${repo}/protocols/freenet/adapter $out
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
        let
          adapter = build system { src = source system; configFile = ./metadata.json; flakeInputs = inputs; };
          node = freenet_node_module.packages.${system};
        in
        adapter // {
          # What has to be installed beside the adapter.
          freenet_node_module-lgx = node.lgx;
          freenet_node_module-lgx-portable = node.lgx-portable;
          # The program in it, for tests: bin/freenet.
          freenet = nixpkgs.legacyPackages.${system}.runCommand "freenet" { } "mkdir -p $out/bin && tar -xzf ${node.freenet} -C $out/bin && chmod 755 $out/bin/freenet";
          test-ui-lgx = (build system {
            src = ./test-ui;
            configFile = ./test-ui/metadata.json;
            flakeInputs = inputs // { ${name}.packages.${system} = adapter; };
          }).lgx;
        });
    };
}
