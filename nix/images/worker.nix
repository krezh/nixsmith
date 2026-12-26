{
  lib,
  pkgs,
  name,
  tag,
  contents ? [ ],
  command ? null,
}:

let
  buildUsers = lib.genList (n: n + 1) 32;
  userName = n: "nixbld${toString n}";
  userId = n: toString (30000 + n);
in
pkgs.dockerTools.buildLayeredImage {
  inherit name tag;
  includeNixDB = true;

  contents = [
    pkgs.bashInteractive
    pkgs.coreutils
    pkgs.gitMinimal
    pkgs.nixVersions.latest
    pkgs.dockerTools.binSh
    pkgs.dockerTools.caCertificates
    (pkgs.fakeNss.override {
      extraPasswdLines = map (
        n: "${userName n}:x:${userId n}:30000:Nix build user:/var/empty:/bin/false"
      ) buildUsers;
      extraGroupLines = [ "nixbld:x:30000:${lib.concatMapStringsSep "," userName buildUsers}" ];
    })
    (pkgs.writeTextDir "etc/nix/nix.conf" ''
      experimental-features = nix-command flakes
      build-users-group = nixbld
      sandbox = true
      sandbox-fallback = false
      substituters =
    '')
  ]
  ++ contents;

  extraCommands = ''
    mkdir -p root
    mkdir -m 1777 tmp
  '';

  config = {
    Cmd = command;
    Env = [
      "HOME=/root"
      "PATH=/bin"
    ];
    Labels = {
      "org.opencontainers.image.licenses" = "AGPL-3.0-only";
      "org.opencontainers.image.source" = "https://github.com/krezh/nixsmith";
    };
  };
}
