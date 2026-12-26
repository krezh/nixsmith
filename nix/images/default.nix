{
  lib,
  pkgs,
  nixsmith,
  web,
}:

let
  # The chart uses its own version as the tag.
  tag = (lib.importTOML ../../Cargo.toml).workspace.package.version;
  # Each image has only its own program.
  program =
    name:
    pkgs.runCommand name { } ''
      install -D ${nixsmith}/bin/${name} $out/bin/${name}
    '';
  worker =
    name: contents:
    import ./worker.nix {
      inherit lib pkgs tag;
      name = "ghcr.io/krezh/${name}";
      contents = [ (program name) ] ++ contents;
      command = [ name ];
    };
in
{
  server = import ./server.nix {
    inherit
      lib
      pkgs
      tag
      web
      ;
    server = program "nixsmith-server";
  };
  builder = worker "nixsmith-builder" [ ];
  evaluator = worker "nixsmith-evaluator" [ pkgs.nix-eval-jobs ];
}
