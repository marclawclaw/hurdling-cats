{
  description = "Settings app of the Ratspeak adapter";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";
    # The input's name is the dependency's name, which is how the builder finds it.
    hurdling_cats_ratspeak_module.url = "path:../adapter";
    hurdling_cats_ratspeak_module.inputs.logos-module-builder.follows = "logos-module-builder";
  };

  outputs = inputs@{ logos-module-builder, ... }:
    logos-module-builder.lib.mkLogosQmlModule {
      src = ./.;
      configFile = ./metadata.json;
      flakeInputs = inputs;
    };
}
