{
  config,
  images,
  lib,
  nodes,
  pkgs,
  ...
}:

let
  isControl = config.networking.hostName == "control";
in
{
  virtualisation = {
    cores = 4;
    memorySize = 3072;
    diskSize = 8192;
  };

  networking.firewall.enable = false;

  systemd.tmpfiles.rules = [
    "L+ /var/lib/kubelet/seccomp/nixsmith/builder.json - - - - ${../../deploy/seccomp/builder.json}"
  ];

  services.k3s = {
    enable = true;
    role = if isControl then "server" else "agent";
    serverAddr = lib.mkIf (!isControl) "https://${nodes.control.networking.primaryIPAddress}:6443";
    tokenFile = pkgs.writeText "k3s-token" "only-for-tests";
    nodeIP = config.networking.primaryIPAddress;
    images = [
      config.services.k3s.package.airgap-images
      images.server
      images.builder
      images.evaluator
      # Nix without Nixsmith, to test the sandbox and the network.
      (import ../../nix/images/worker.nix {
        inherit lib pkgs;
        name = "nixsmith.test/nix";
        tag = "test";
      })
    ];
    disable = lib.mkIf isControl [
      "metrics-server"
      "servicelb"
      "traefik"
    ];
    # Until a node reports again that it is ready, k3s may not enforce network policies on it.
    extraKubeletConfig.nodeStatusReportFrequency = "10s";
    extraFlags = [
      "--flannel-iface eth1"
    ]
    ++ lib.optional isControl "--service-node-port-range 8080-8090";
  };

  environment.sessionVariables.KUBECONFIG = lib.mkIf isControl "/etc/rancher/k3s/k3s.yaml";
  environment.systemPackages = [
    pkgs.kubectl
  ]
  ++ lib.optional isControl pkgs.kubernetes-helm;
}
