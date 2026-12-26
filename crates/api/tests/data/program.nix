# The .drv files next to this one come from here, by `nix-instantiate program.nix`.
let
  make =
    name: more:
    derivation (
      {
        inherit name;
        system = "x86_64-linux";
        builder = "/bin/sh";
        source = builtins.toFile "${name}-source" name;
      }
      // more
    );
in
make "program" { library = make "library" { }; }
