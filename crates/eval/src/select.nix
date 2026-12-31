# Picks what is evaluated from a flake.
{
  flake,
  kinds,
  systems,
}:
let
  inherit (builtins.getFlake flake) outputs;

  # Makes evix look inside a set.
  deep = set: set // { recurseForDerivations = true; };
  # Lists the outputs without evaluating them. The message is never shown.
  unevaluated = builtins.mapAttrs (_: _: throw "skipped");

  # evix leaves out anything else without a word. `output.rs` knows the message.
  package =
    value:
    if value.type or null == "derivation" || value.recurseForDerivations or false == true then
      value
    else
      throw "it is not a package";

  machines = builtins.mapAttrs (_: machine: package machine.config.system.build.toplevel);
  perSystem = builtins.mapAttrs (
    system: outputs:
    deep (
      if builtins.elem system systems then
        builtins.mapAttrs (_: package) outputs
      else
        unevaluated outputs
    )
  );
in
{
  # Below a name, because evix only shows where an error comes from if it belongs to one.
  flake = deep (
    builtins.listToAttrs (
      map (kind: {
        name = kind;
        value = deep ((if kind == "nixosConfigurations" then machines else perSystem) outputs.${kind});
      }) (builtins.filter (kind: outputs ? ${kind}) kinds)
    )
  );
}
