{
  description = "Test flake for Nixsmith, buildable without internet";

  outputs =
    _:
    let
      system = "x86_64-linux";

      run =
        name: script:
        derivation {
          inherit name system;
          builder = "/bin/sh";
          args = [
            "-ec"
            script
          ];
        };

      # Fails when built outside Nix's sandbox, where the pod's network card is visible.
      shared = run "shared" ''
        while read -r line; do
          case $line in *eth0*) echo "not sandboxed"; exit 1 ;; esac
        done < /proc/net/dev
        echo shared > $out
      '';

      usesShared =
        name:
        run name ''
          read -r content < ${shared}
          echo "${name} $content" > $out
        '';
    in
    {
      packages.${system} = {
        one = usesShared "one";
        two = usesShared "two";

        broken = run "broken" ''
          echo "this output always fails"
          exit 1
        '';

        fixed = derivation {
          name = "fixed";
          inherit system;
          builder = "/bin/sh";
          args = [
            "-ec"
            "echo fixed > $out"
          ];
          outputHashMode = "flat";
          outputHashAlgo = "sha256";
          outputHash = builtins.hashString "sha256" "fixed\n";
        };
      };

      checks.${system}.check = builtins.warn "'old' has been renamed to 'check'" (usesShared "check");

      devShells.${system}.default = usesShared "shell";

      nixosConfigurations.machine.config.system.build.toplevel = usesShared "nixos-system-machine";
    };
}
