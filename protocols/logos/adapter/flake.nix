{
  description = "Logos Chat for Hurdling Cats, and the stand-in for its settings app that tests call it through";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";
    # The input's name is the dependency's name, which is how the builder finds it. It keeps its own
    # builder, so it is built as released.
    phi_chat_module.url = "github:marclawclaw/logos-chat-module/8f719b2ea2254b39220287e335c7535dd9ac0967";
  };

  outputs = inputs@{ logos-module-builder, phi_chat_module, ... }:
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
          chat = phi_chat_module.packages.${system};
          delivery = phi_chat_module.inputs.logos-delivery-module;
          needed = (builtins.head (nixpkgs.lib.importJSON ./metadata.json).dependencies).version;
          pinned = (nixpkgs.lib.importJSON "${phi_chat_module}/metadata.json").version;
        in
        # Basecamp doesn't open the adapter otherwise.
        assert nixpkgs.lib.assertMsg (needed == pinned) "metadata.json needs phi_chat_module ${needed}, but ${pinned} is pinned";
        adapter // {
          test-ui-lgx = (build system {
            src = ./test-ui;
            configFile = ./test-ui/metadata.json;
            flakeInputs = inputs // { ${name}.packages.${system} = adapter; };
          }).lgx;
          # What has to be installed beside the adapter, at the revisions phi_chat_module pins.
          phi_chat_module-lgx = chat.lgx;
          inherit (chat) delivery_module-lgx rln_module-lgx rln_lez_module-lgx membership_allocation_client_module-lgx;
          # The same for a released Basecamp. They are not re-exported, so they come from where phi_chat_module gets them.
          phi_chat_module-lgx-portable = chat.lgx-portable;
          delivery_module-lgx-portable = delivery.packages.${system}.lgx-portable;
          rln_module-lgx-portable = delivery.inputs.rln_module.packages.${system}.lgx-portable;
          rln_lez_module-lgx-portable = delivery.inputs.rln_lez_module.packages.${system}.lgx-portable;
          membership_allocation_client_module-lgx-portable = delivery.inputs.membership_allocation_client_module.packages.${system}.lgx-portable;
          dependency-licences = nixpkgs.legacyPackages.${system}.runCommand "dependency-licences" { } (''
            mkdir $out
          '' + nixpkgs.lib.concatStrings (nixpkgs.lib.mapAttrsToList (module: source: ''
            for file in ${source}/LICENSE* ${source}/COPYING*; do
              [ ! -f "$file" ] || cp "$file" $out/${module}-$(basename "$file").txt
            done
            echo "${module}: commit ${source.rev or "unknown"}" >> $out/SOURCES.txt
          '') {
            inherit phi_chat_module;
            delivery_module = delivery;
            inherit (delivery.inputs) logos-delivery rln_module rln_lez_module membership_allocation_client_module;
          }));
        } // nixpkgs.lib.optionalAttrs (chat ? community-server) { inherit (chat) community-server; });
    };
}
