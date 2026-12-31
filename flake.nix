{
  description = "Kubernetes-native CI, builder and cache for Nix";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;
      forAllSystems = lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
      ];
      workspaces = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          web = import ./nix/web.nix { inherit lib pkgs; };
          workspace =
            postgresql:
            import ./nix/workspace.nix {
              inherit
                lib
                pkgs
                postgresql
                web
                ;
            };
        in
        {
          inherit web;
          chart = import ./nix/chart.nix { inherit lib pkgs; };
          cli = import ./nix/cli.nix { inherit lib pkgs; };
          workspace-postgresql-18 = workspace pkgs.postgresql_18;
          workspace-postgresql-19 = workspace pkgs.postgresql_19;
        }
      );
      programs = forAllSystems (
        system:
        # The checks run the tests, and only those need the web UI.
        workspaces.${system}.workspace-postgresql-18.overrideAttrs (previous: {
          pname = "nixsmith-programs";
          doCheck = false;
          env = removeAttrs previous.env [ "WEB_DIR" ];
        })
      );
      images = forAllSystems (
        system:
        import ./nix/images {
          inherit lib;
          pkgs = nixpkgs.legacyPackages.${system};
          nixsmith = programs.${system};
          inherit (workspaces.${system}) web;
        }
      );
      publishing = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          parts = {
            inherit lib pkgs;
            inherit (workspaces.${system}) chart;
            images = images.${system};
          };
        in
        rec {
          programs = import ./nix/publish parts;
          test = import ./nix/publish/test.nix (parts // { inherit programs; });
        }
      );
      e2e = import ./tests/e2e {
        pkgs = nixpkgs.legacyPackages.x86_64-linux;
        images = images.x86_64-linux;
        inherit (workspaces.x86_64-linux) chart cli;
      };
    in
    {
      checks = lib.recursiveUpdate (forAllSystems (
        system:
        workspaces.${system}
        // {
          lint = import ./nix/lint.nix {
            pkgs = nixpkgs.legacyPackages.${system};
            workspace = workspaces.${system}.workspace-postgresql-18;
          };
          publish = publishing.${system}.test;
        }
      )) { x86_64-linux.e2e = e2e.test; };

      packages = lib.recursiveUpdate (forAllSystems (
        system:
        {
          inherit (workspaces.${system}) chart cli;
          programs = programs.${system};
        }
        // lib.mapAttrs' (name: lib.nameValuePair "${name}-image") images.${system}
        // lib.mapAttrs' (name: lib.nameValuePair "publish-${name}") publishing.${system}.programs
      )) { x86_64-linux.cluster = e2e.cluster.driver; };
    };
}
