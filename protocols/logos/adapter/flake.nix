{
  description = "Logos Chat for Hurdling Cats, and the stand-in for its settings app that tests call it through";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";
    # The input's name is the dependency's name, which is how the builder finds it. It keeps its own
    # builder, so it is built as released.
    chat_module.url = "github:logos-co/logos-chat-module/v0.4.1";
  };

  outputs = inputs@{ logos-module-builder, chat_module, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      # Only what is built, so that other changes to the repository don't rebuild it.
      repo = nixpkgs.lib.fileset.toSource {
        root = ../../..;
        fileset = nixpkgs.lib.fileset.unions [ ./. ../../../interface ];
      };
      name = "hurdling_cats_logos_module";
      build = system: args: (logos-module-builder.lib.mkLogosModule args).packages.${system};
      # The builder copies the crate alone, so the link to interface/ has to become the real thing.
      # The module's contract is the shared one under the module's name, plus the settings app's calls.
      source = system: nixpkgs.legacyPackages.${system}.runCommand "${name}-src" { } ''
        cp -rL ${repo}/protocols/logos/adapter $out
        chmod -R u+w $out
        {
          sed 's/^module chat_provider {/module ${name} {/; /^}/d' ${repo}/interface/chat_provider.lidl
          cat $out/settings.lidl
          echo '}'
        } > $out/module.lidl
      '';
    in {
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ] (system:
        let
          adapter = build system { src = source system; configFile = ./metadata.json; flakeInputs = inputs; };
          chat = chat_module.packages.${system};
        in
        adapter // {
          test-ui-lgx = (build system {
            src = ./test-ui;
            configFile = ./test-ui/metadata.json;
            flakeInputs = inputs // { ${name}.packages.${system} = adapter; };
          }).lgx;
          # What has to be installed beside the adapter, at the revisions chat_module pins.
          chat_module-lgx = chat.lgx;
          inherit (chat) delivery_module-lgx rln_module-lgx rln_lez_module-lgx membership_allocation_client_module-lgx;
        });
    };
}
