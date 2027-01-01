{
  pkgs,
  chart,
  cli,
  images,
}:

let
  nodes = {
    control = ./kubernetes-node.nix;
    worker = ./kubernetes-node.nix;
    services = ./services-node.nix;
  };
  start = builtins.readFile ./setup/start.py;
  # A small but complete NixOS system to upload and download.
  system =
    (pkgs.nixos {
      boot.isContainer = true;
      documentation.enable = false;
      system.stateVersion = pkgs.lib.trivial.release;
    }).config.system.build.toplevel;
  forward = host: guest: {
    from = "host";
    host = {
      address = "127.0.0.1";
      port = host;
    };
    guest.port = guest;
  };
  # Each starts its own machines, so they can run at the same time.
  test =
    name: checks:
    pkgs.testers.runNixOSTest {
      name = "nixsmith-${name}";
      node.specialArgs = { inherit images; };
      nodes = nodes // {
        services = {
          imports = [ nodes.services ];
          virtualisation.additionalPaths = [ system ];
          environment.systemPackages = [
            cli
            pkgs.zstd
          ];
        };
      };
      # There has to be one. This is never what ends a slow run.
      globalTimeout = 24 * 60 * 60;
      testScript =
        { nodes, ... }:
        ''
          SERVICES_IP = "${nodes.services.networking.primaryIPAddress}"
          DATABASE_URL = f"postgresql://nixsmith:nixsmith@{SERVICES_IP}/nixsmith"
          CHART = "${chart}"
          SYSTEM = "${system}"
        ''
        + pkgs.lib.concatMapStringsSep "\n" builtins.readFile (
          [
            ./setup/start.py
            ./setup/install.py
            ./setup/resources.py
            ./setup/system_cache.py
          ]
          ++ checks
        );
    };
in
{
  tests = pkgs.lib.mapAttrs test {
    e2e-builds = [
      ./checks/sandbox.py
      ./checks/install.py
      ./checks/resources.py
      ./checks/login.py
      ./setup/repo.py
      ./checks/evaluation.py
      ./checks/cli.py
      ./checks/pull_requests.py
      ./checks/cleanup.py
    ];
    e2e-cache = [
      ./checks/cache.py
      ./setup/repo.py
      ./checks/reinstall.py
    ];
    e2e-memory = [
      ./setup/repo.py
      ./checks/memory.py
    ];
  };

  cluster = pkgs.testers.runNixOSTest {
    name = "nixsmith-cluster";
    node.specialArgs = { inherit images; };
    nodes = nodes // {
      control = {
        imports = [ nodes.control ];
        virtualisation.forwardPorts = [ (forward 16443 6443) ];
      };
      services = {
        imports = [ nodes.services ];
        virtualisation.forwardPorts = [
          (forward 13000 3000)
          (forward 13900 3900)
          (forward 15432 5432)
        ];
      };
    };
    globalTimeout = 7 * 24 * 60 * 60;
    testScript = ''
      ${start}
      start_cluster()
      control.succeed("mkdir -p /tmp/out && kubectl config view --raw | sed s/:6443/:16443/ > /tmp/out/kubeconfig")
      control.copy_from_machine("/tmp/out/kubeconfig")
      serial_stdout_off()
      print("The cluster is ready. Press Ctrl-C to stop and remove it.")
      try:
          join_all()
      except KeyboardInterrupt:
          print("Stopping the cluster.")
          raise SystemExit(0)
    '';
  };
}
