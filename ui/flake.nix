{
  description = "The Basecamp app of Hurdling Cats";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";
    # The input's name is the dependency's name, which is how the builder finds it.
    hurdling_cats_module.url = "path:../hub";
  };

  outputs = inputs@{ logos-module-builder, ... }:
    logos-module-builder.lib.mkLogosQmlModule {
      src = ./.;
      configFile = ./metadata.json;
      flakeInputs = inputs;
    };
}
