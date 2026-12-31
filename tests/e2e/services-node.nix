{
  config,
  pkgs,
  ...
}:

let
  certificates = import ./certificates.nix {
    inherit pkgs;
    address = config.networking.primaryIPAddress;
  };
  s3 = {
    GARAGE_DEFAULT_ACCESS_KEY = "GK000000000000000000000001";
    GARAGE_DEFAULT_SECRET_KEY = "0000000000000000000000000000000000000000000000000000000000000001";
    GARAGE_DEFAULT_BUCKET = "nixsmith";
  };
in
{
  virtualisation = {
    memorySize = 2048;
    diskSize = 4096;
  };

  networking.firewall.enable = false;

  services.postgresql = {
    enable = true;
    package = pkgs.postgresql_18;
    enableTCPIP = true;
    authentication = "host nixsmith nixsmith all scram-sha-256";
    initialScript = pkgs.writeText "init.sql" ''
      CREATE ROLE nixsmith LOGIN PASSWORD 'nixsmith';
      CREATE DATABASE nixsmith OWNER nixsmith;
    '';
  };

  services.pgbouncer = {
    enable = true;
    settings = {
      databases.nixsmith = "host=127.0.0.1 dbname=nixsmith";
      pgbouncer = {
        listen_addr = "*";
        pool_mode = "session";
        default_pool_size = 50;
        auth_type = "cert";
        auth_file = "${pkgs.writeText "users" ''"nixsmith" "nixsmith"''}";
        client_tls_sslmode = "verify-full";
        client_tls_ca_file = "${certificates}/ca.crt";
        client_tls_cert_file = "${certificates}/server.crt";
        client_tls_key_file = "${certificates}/server.key";
      };
    };
  };
  environment.etc."certificates".source = certificates;

  services.garage = {
    enable = true;
    package = pkgs.garage_2;
    extraEnvironment = s3;
    settings = {
      replication_factor = 1;
      rpc_bind_addr = "[::]:3901";
      rpc_public_addr = "127.0.0.1:3901";
      rpc_secret = "0000000000000000000000000000000000000000000000000000000000000002";
      s3_api = {
        s3_region = "garage";
        api_bind_addr = "[::]:3900";
      };
    };
  };
  systemd.services.garage.serviceConfig.ExecStart =
    pkgs.lib.mkForce "${pkgs.garage_2}/bin/garage server --single-node --default-bucket";

  services.forgejo = {
    enable = true;
    package = pkgs.forgejo;
    settings = {
      server.ROOT_URL = "http://${config.networking.primaryIPAddress}:3000/";
      service.DISABLE_REGISTRATION = true;
      # The server has a private address here.
      webhook.ALLOWED_HOST_LIST = "private";
      repository = {
        ENABLE_PUSH_CREATE_USER = true;
        DEFAULT_PUSH_CREATE_PRIVATE = false;
      };
    };
  };

  environment.variables = {
    AWS_ACCESS_KEY_ID = s3.GARAGE_DEFAULT_ACCESS_KEY;
    AWS_SECRET_ACCESS_KEY = s3.GARAGE_DEFAULT_SECRET_KEY;
    AWS_DEFAULT_REGION = "garage";
    AWS_ENDPOINT_URL = "http://127.0.0.1:3900";
  };
  environment.etc."test-flake/flake.nix".source = ./flake/flake.nix;
  environment.etc."program32".source = pkgs.runCommandCC "program32" { } ''
    $CC -m32 -O1 -static -nostdlib -fno-pic -no-pie -fno-stack-protector -fcf-protection=none \
      ${./flake/program32.c} -o $out
  '';
  environment.etc."intruder".source =
    pkgs.runCommandCC "intruder" { buildInputs = [ pkgs.glibc.static ]; }
      ''
        $CC -O1 -static ${./flake/intruder.c} -o $out
      '';
  environment.systemPackages = [
    config.services.forgejo.package
    pkgs.awscli2
    pkgs.zstd
    pkgs.gitMinimal
  ];
}
