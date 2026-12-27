{
  description = "Settings apps of the mock chat adapters";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";
    adapter.url = "path:../adapter";
    adapter.inputs.logos-module-builder.follows = "logos-module-builder";
  };

  outputs = { logos-module-builder, adapter, ... }:
    let
      nixpkgs = logos-module-builder.inputs.nixpkgs;
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      # One source, two apps, one for each mock adapter.
      app = system: number: icon:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          name = "hurdling_cats_mock${number}_ui";
          module = "hurdling_cats_mock${number}_module";
          metadata = builtins.toFile "metadata.json" (builtins.replaceStrings
            [ "hurdling_cats_mock_ui" "hurdling_cats_mock_module" "Mock Settings" ]
            [ name module "Mock ${number} Settings" ]
            (builtins.readFile ./metadata.json));
          src = pkgs.runCommand "${name}-src" { } ''
            mkdir $out
            cp ${./Main.qml} $out/Main.qml
            cp ${./. + "/${icon}"} $out/icon.png
            cp ${metadata} $out/metadata.json
            sed -i 's/hurdling_cats_mock_module/${module}/' $out/Main.qml
          '';
          dependency = {
            lgx = adapter.packages.${system}."lgx${number}";
            lidl = adapter.packages.${system}."lidl${number}";
          };
        in
        (logos-module-builder.lib.mkLogosQmlModule {
          inherit src;
          configFile = metadata;
          flakeInputs.${module}.packages.${system} = dependency;
        }).packages.${system};
    in {
      packages = nixpkgs.lib.genAttrs systems (system:
        let one = app system "" "icon.png"; two = app system "2" "icon2.png"; in {
          lgx = one.lgx;
          lgx2 = two.lgx;
          default = one.default;
        });
    };
}
