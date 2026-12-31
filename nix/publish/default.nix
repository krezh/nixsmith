{
  lib,
  pkgs,
  chart,
  images,
}:

let
  version = (lib.importTOML ../../Cargo.toml).workspace.package.version;
  publish =
    name: tools: push:
    pkgs.writeShellApplication {
      name = "publish-${name}";
      runtimeInputs = tools;
      text = ''
        if [ $# != 1 ]; then
          echo "usage: publish-${name} <registry>/<owner>" >&2
          exit 2
        fi
        target=$1
        config=$(mktemp -d)
        trap 'rm -rf "$config"' EXIT

        ${push}
      '';
    };
  publishImage =
    name: image:
    publish name [ pkgs.skopeo ] ''
      export REGISTRY_AUTH_FILE=$config/images.json

      # Only for tests.
      login_options=() copy_options=()
      if [ -n "''${PLAIN_HTTP:-}" ]; then
        login_options=(--tls-verify=false)
        copy_options=(--dest-tls-verify=false)
      fi

      skopeo login "''${login_options[@]}" "''${target%%/*}" \
        --username "$REGISTRY_USER" --password-stdin <<< "$REGISTRY_PASSWORD"
      skopeo --tmpdir "$config" --insecure-policy copy "''${copy_options[@]}" \
        docker-archive:${image} "docker://$target/nixsmith-${name}:${version}"
    '';
in
lib.mapAttrs publishImage images
// {
  chart = publish "chart" [ pkgs.kubernetes-helm ] ''
    export HELM_REGISTRY_CONFIG=$config/chart.json

    # Only for tests.
    options=()
    if [ -n "''${PLAIN_HTTP:-}" ]; then
      options=(--plain-http)
    fi

    helm registry login "''${options[@]}" "''${target%%/*}" \
      --username "$REGISTRY_USER" --password-stdin <<< "$REGISTRY_PASSWORD"
    helm push "''${options[@]}" ${chart} "oci://$target/charts"
  '';
}
