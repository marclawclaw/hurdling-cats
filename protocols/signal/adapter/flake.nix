{
  description = "Signal for Hurdling Cats, and the stand-in for its settings app that tests call it through";

  inputs.logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";

  outputs = inputs@{ logos-module-builder, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      # Only what is built, so that other changes to the repository don't rebuild it.
      repo = nixpkgs.lib.fileset.toSource {
        root = ../../..;
        fileset = nixpkgs.lib.fileset.unions [ ./. ../../../interface ];
      };
      # The commit of it that presage wants, as in rust-lib/Cargo.lock.
      libsignal-service = builtins.fetchGit {
        url = "https://github.com/whisperfish/libsignal-service-rs";
        rev = "e4b545d588102fb21782c88cfef8e2e9f29d45d4";
        allRefs = true;
      };
      name = "hurdling_cats_signal_module";
      build = system: args: (logos-module-builder.lib.mkLogosModule args).packages.${system};
      # The builder copies the crate alone, so the link to interface/ has to become the real thing.
      # The module's contract is the shared one under the module's name, plus the settings app's calls.
      source = system: nixpkgs.legacyPackages.${system}.runCommand "${name}-src" { } ''
        cp -rL ${repo}/protocols/signal/adapter $out
        chmod -R u+w $out
        {
          sed 's/^module chat_provider {/module ${name} {/; /^}/d' ${repo}/interface/chat_provider.lidl
          cat $out/settings.lidl
          echo '}'
        } > $out/module.lidl
      '';
      # The same adapter, except that it only talks to the server of ../test-server, and never to Signal.
      testSource = system: nixpkgs.legacyPackages.${system}.runCommand "${name}-test-src" { } ''
        cp -r ${source system} $out
        chmod -R u+w $out
        cd $out/rust-lib
        cp -r ${libsignal-service} libsignal-service
        chmod -R u+w libsignal-service
        patch -d libsignal-service -p1 < ${../test-server/libsignal-service.patch}
        substituteInPlace Cargo.toml --replace-fail 'exclude = ["core"]' 'exclude = ["core", "libsignal-service"]'
        cat >> Cargo.toml <<'END'

        [patch."https://github.com/whisperfish/libsignal-service-rs"]
        libsignal-service = { path = "libsignal-service" }
        END
        grep -q 'libsignal-service-rs?rev=${libsignal-service.rev}#' Cargo.lock
        sed -i '/^source = "git+https:..github.com.whisperfish.libsignal-service-rs?/d' Cargo.lock
      '';
    in {
      # Reading another system here would mean building for it. The catalogue reads them all.
      packages = nixpkgs.lib.genAttrs [ "x86_64-linux" ] (system:
        let adapter = build system { src = source system; configFile = ./metadata.json; flakeInputs = inputs; }; in
        adapter // {
          test-server-lgx = (build system { src = testSource system; configFile = ./metadata.json; flakeInputs = inputs; }).lgx;
          test-ui-lgx = (build system {
            src = ./test-ui;
            configFile = ./test-ui/metadata.json;
            flakeInputs = inputs // { ${name}.packages.${system} = adapter; };
          }).lgx;
        });
    };
}
