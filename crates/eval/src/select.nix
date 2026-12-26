# Picks what nix-eval-jobs evaluates from a flake.
{ kinds, systems }:
flake:
let
  # Makes nix-eval-jobs look inside a set.
  deep = set: set // { recurseForDerivations = true; };
  # Lists the outputs without evaluating them. The message is never shown.
  unevaluated = builtins.mapAttrs (_: _: throw "skipped");

  machines = builtins.mapAttrs (_: machine: machine.config.system.build.toplevel);
  perSystem = builtins.mapAttrs (
    system: outputs: deep (if builtins.elem system systems then outputs else unevaluated outputs)
  );
in
deep (
  builtins.listToAttrs (
    map (kind: {
      name = kind;
      value = deep (
        (if kind == "nixosConfigurations" then machines else perSystem) flake.outputs.${kind}
      );
    }) (builtins.filter (kind: flake.outputs ? ${kind}) kinds)
  )
)
