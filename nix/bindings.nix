# What the evaluator needs to be linked with Nix.
{ lib, pkgs }:

{
  # The same as in the images.
  buildInputs = [ pkgs.nixVersions.latest.dev ];
  env = {
    LIBCLANG_PATH = "${lib.getLib pkgs.rustc.llvmPackages.libclang}/lib";
    BINDGEN_EXTRA_CLANG_ARGS = "--sysroot=${pkgs.glibc.dev}";
  };
}
