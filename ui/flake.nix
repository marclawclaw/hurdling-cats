{
  description = "The Basecamp app of Hurdling Cats";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder/0.4.0";
    # The input's name is the dependency's name, which is how the builder finds it.
    hurdling_cats_module.url = "path:../hub";
    # For its contract alone. The one that Basecamp 0.4.2 ships.
    logos-intents-module = {
      url = "github:logos-co/logos-intents-module/76b1901b9dd6d76991ba58c1bdae78708354a8b8";
      flake = false;
    };
  };

  outputs = inputs@{ logos-module-builder, ... }:
    logos-module-builder.lib.mkLogosQmlModule {
      src = ./.;
      configFile = ./metadata.json;
      flakeInputs = inputs;
    };
}
