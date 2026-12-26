{
  lib,
  pkgs,
  server,
  tag,
  web,
}:

pkgs.dockerTools.buildLayeredImage {
  name = "ghcr.io/krezh/nixsmith-server";
  inherit tag;

  contents = [ pkgs.dockerTools.caCertificates ];

  config = {
    Entrypoint = [ (lib.getExe' server "nixsmith-server") ];
    Env = [ "WEB_DIR=${web}" ];
    User = "65532:65532";
    ExposedPorts = {
      "8080/tcp" = { };
      "8081/tcp" = { };
    };
    Labels = {
      "org.opencontainers.image.licenses" = "AGPL-3.0-only";
      "org.opencontainers.image.source" = "https://github.com/krezh/nixsmith";
    };
  };
}
