# Using a cache

A cache is a normal Nix binary cache. Its address and public keys are on the page "Caches" in the web UI and in `nixsmith caches`. The admin can also [get the public key from the secret one](configure.md#signing-keys).

## On NixOS

```nix
{
  nix.settings = {
    extra-substituters = [ "https://nixsmith.example.com/cache/main" ];
    extra-trusted-public-keys = [ "nixsmith-main-1:…" ];
  };
}
```

## On other machines

In `/etc/nix/nix.conf`, followed by a restart of the Nix daemon:

```text
extra-substituters = https://nixsmith.example.com/cache/main
extra-trusted-public-keys = nixsmith-main-1:…
```

Check that it works:

```sh
nix store info --store https://nixsmith.example.com/cache/main
```

## Private caches

The admin gives each reader a password, in a secret with one key per reader. The key is a name such as `laptop`, and the value is random, such as from `openssl rand -hex 32`.

```yaml
spec:
  public: false
  readersSecretRef:
    name: main-readers
```

On the machine, the password goes in a netrc file that only root can read. The login name does not matter.

```text
machine nixsmith.example.com
login nix
password …
```

Tell Nix where it is with the setting `netrc-file`, for example `nix.settings.netrc-file = "/etc/nix/netrc";`. To take the access away, remove the reader's key from the secret.

## Pushing without a build

The command line program `nixsmith` sends finished results from your own machine to a cache. It is the package `cli` of Nixsmith's flake, so `nix run github:krezh/nixsmith#cli -- caches` runs it without installing it.

```sh
nix build
nixsmith login https://nixsmith.example.com
nixsmith push main ./result --name laptop
```

- It sends everything the result refers to, except what the cache or its upstreams already have.
- It never builds. A flake output such as `.#hello` works too if it is already built.
- Clean-up always keeps the newest push of a name. Pushes without a name go by the limits of the cache.
- `nixsmith push --forget laptop main` lets clean-up remove that push.
- You have to be in the OIDC group.

**Everyone who uses the cache trusts what you push.**

Machines, such as another CI system, use a push token. The admin creates it like the password of a reader, in a secret that `pushersSecretRef` names. The machine then needs no login:

```sh
export NIXSMITH_SERVER=https://nixsmith.example.com
export NIXSMITH_TOKEN=…
nixsmith push main ./result
```

## Changing the signing key

The [secret with the signing keys](configure.md#signing-keys) can have more than one key in `trusted`, one per line. All of them sign.

1. Make a new key with `nix key generate-secret --key-name nixsmith-main-2`, and add it to `trusted` as a second line.
2. Add its public key to all machines.
3. Remove the old line.
