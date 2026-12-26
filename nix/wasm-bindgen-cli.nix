{ lib, pkgs }:

# It has to be exactly the version of the crate. nixpkgs has several.
let
  packages = (lib.importTOML ../Cargo.lock).package;
  inherit (lib.findSingle (package: package.name == "wasm-bindgen")
    (throw "Cargo.lock has no wasm-bindgen")
    (throw "Cargo.lock has several versions of wasm-bindgen")
    packages
  ) version;
  name = "wasm-bindgen-cli_${lib.replaceStrings [ "." ] [ "_" ] version}";
in
pkgs.${name} or (throw "nixpkgs has no wasm-bindgen-cli ${version} yet")
