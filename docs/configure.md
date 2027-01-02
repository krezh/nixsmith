# Repos, caches and builders

Nixsmith is configured with four kinds of Kubernetes resources, in the namespace of the server. Keep them in git with the rest of your cluster. Changes take effect without a restart.

The resources name the secrets they need. Nixsmith only reads those. Add them [the way you add the others](install.md#2-add-the-secrets).

`kubectl explain repository.spec` describes every field, and does the same for `githost`, `cache` and `builderpolicy`. `kubectl get nixsmith` lists all resources.

## Git hosts

Nixsmith creates, repairs and removes its webhooks itself.

### GitHub

[Register a GitHub App](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app) with:

- the repository permissions "Contents: read", "Pull requests: read", "Commit statuses: write" and "Webhooks: write",
- "Active" under "Webhook" turned off. Nixsmith adds a webhook to each repo instead, so an app that is also used for something else works too.

Create a private key for the app, and install the app on your repos. The secret has these keys:

| Key           | Value                                       |
| ------------- | ------------------------------------------- |
| `app-id`      | The app's id, such as `123456`              |
| `private-key` | The contents of the `.pem` file from GitHub |

```yaml
apiVersion: nixsmith.dev/v1alpha1
kind: GitHost
metadata:
  name: github
spec:
  type: github
  url: https://github.com
  credentialsSecretRef:
    name: github
```

### Forgejo and Gitea

Create a token with the scope `write:repository` for a user who is admin of the repos. The secret has it in the key `token`.

```yaml
apiVersion: nixsmith.dev/v1alpha1
kind: GitHost
metadata:
  name: forgejo
spec:
  type: forgejo # or gitea
  url: https://git.example.com
  credentialsSecretRef:
    name: forgejo
```

If Nixsmith has a private address, the git host has to be allowed to send webhooks there, with `ALLOWED_HOST_LIST`. Forgejo has it under `[webhook]`, and Gitea 28 under `[security]`.

## Caches

```yaml
apiVersion: nixsmith.dev/v1alpha1
kind: Cache
metadata:
  name: main
spec:
  public: true
  signingKeySecretRef:
    name: main-signing
  retention:
    maxAge: 60d
    maxSize: 500Gi
```

- `public: false` is the default. A private cache needs a secret with passwords, see [Private caches](use-a-cache.md#private-caches).
- Without `retention`, everything is kept. Clean-up never removes the latest results of a branch or open pull request, the newest push of each name, and what was used in the last two days.
- What is in an upstream cache is not built and not stored. The default is `cache.nixos.org`. If you set `upstreams`, list that one too if you want to keep it.
- All repos that use the same cache trust each other's results.

### Signing keys

Machines accept what is in a cache because it is signed. You make the keys for that, and the cache is not served without them. The secret has these keys:

| Key         | Value                                                                                        | Signs                                     |
| ----------- | -------------------------------------------------------------------------------------------- | ----------------------------------------- |
| `trusted`   | The output of `nix key generate-secret --key-name nixsmith-main-1`                           | What users of the cache get               |
| `untrusted` | The output of `nix key generate-secret --key-name nixsmith-main-untrusted-1`                 | Results of untrusted pull requests, which only their own builds see |

The two have to be different. Whoever has the key `trusted` can sign results that your machines accept.

This prints the public key that machines need, from the secret one on standard input:

```sh
nix key convert-secret-to-public
```

So it can go in the configuration of your machines before the cache exists.

## Repos

```yaml
apiVersion: nixsmith.dev/v1alpha1
kind: Repository
metadata:
  name: my-flake
spec:
  gitHostRef:
    name: github
  owner: example
  name: my-flake
  cacheRef:
    name: main
  branches: [main, "release-*"]
  publicRead: true
```

The repo needs a `flake.nix`. Nixsmith builds its `packages`, `checks`, `nixosConfigurations` and `devShells`, or only those in `outputs`. Anything in them that is not a package fails, except a set of packages with `recurseForDerivations = true`.

- Without `branches`, only the default branch is built. Pull requests are built too, see below.
- `publicRead` shows builds and logs without login. A private repo with a public cache gets a warning, because the cache also has its sources.
- `systems` limits what is built. The default is everything that the builder policy offers.
- `maxPods` stops one repo from using all pods.
- To require a successful build before merging, add the status `nixsmith` to the branch protection of the git host.

### Pull requests

By default, a pull request is built if its author has write access to the repo and its branch is in the same repo.

```yaml
spec:
  pullRequests:
    authors: team # or anyone
    extraAuthors: ["renovate[bot]"]
    forks: false
```

Read [Pull requests from forks](security.md#pull-requests-from-forks) before you allow more.

### The flake's own Nix settings

```yaml
spec:
  acceptFlakeConfig: true
```

Nixsmith then uses these settings from the `nixConfig` of the flake. It never reads that of untrusted pull requests.

- `extra-substituters` and `extra-trusted-public-keys`, for caches with an `http` or `https` address
- `extra-experimental-features`
- `allow-import-from-derivation`

The first three also work without `extra-`, but only add to Nixsmith's own. Every other setting is ignored, and the log of the evaluation names it. Otherwise everyone who can push to the repo could turn off the sandbox and read the credentials for private inputs.

- The caches in `extra-substituters`, with the keys in `extra-trusted-public-keys`, count as `upstreams` of the Cache until a week after a flake last named them. So they are used for every repo with that Cache, and machines that use it need them too.
- As in Nix, `extra-trusted-substituters` alone only allows caches, and does not use them.
- If one of the caches does not answer, builds wait for it.

### Private flake inputs

```yaml
spec:
  inputCredentialsSecretRef:
    name: my-flake-inputs
```

| Key             | Value                                                          |
| --------------- | -------------------------------------------------------------- |
| `access-tokens` | As in Nix's setting of that name, such as `github.com=…`       |
| `netrc`         | A netrc file, for inputs that are downloaded with a password   |

One of them is enough. Only trusted builds get them.

Nixsmith keeps the inputs of flakes in the cache, so that later evaluations start faster. It does not do that for a repo with this setting whose cache is public. But like every source, a private input that a package is built from still gets into the cache. If that must stay private, use a cache that is not public.

## Builders

The chart creates the BuilderPolicy `default`, which every repo uses that does not name another one with `builderPolicyRef`. Its fields can be set with `builderPolicy.spec` in the chart.

```yaml
apiVersion: nixsmith.dev/v1alpha1
kind: BuilderPolicy
metadata:
  name: large
spec:
  features: [benchmark, big-parallel, nixos-test]
  bigDerivations: [linux, chromium]
  builder:
    maxMemory: 64Gi
    timeout: 12h
  nodeSelector:
    example.com/builder: "true"
```

- `builder` and `evaluator` replace the chart's limits for this policy. This also counts for lower ones.
- `maxMemory` is how far the memory of a pod can grow while it builds. It has to fit on a node.
- The chart's builder pods reserve 2 GiB and may use 8 GiB from the start. Less makes their downloads slower. On small nodes, set a lower `resources.limits.memory`, or several builds on one node can use more than it has.
- `features` are the Nix system features that the pods offer. An output that needs another one is skipped, with the reason.
- `bigDerivations` get a pod of their own, so that others do not wait for them.
- CPU has no limit by default. Builds get what others do not need.

## Conditions

`kubectl describe` shows why something does not work.

| Repository       | Meaning                                                            |
| ---------------- | ------------------------------------------------------------------ |
| `Accepted`       | Everything it refers to exists, and no other Repository has the same repo |
| `Connected`      | Nixsmith can reach the repo                                        |
| `WebhookReady`   | The webhook works. Without it, pushes are found every ten minutes  |
| `InputsReady`    | The credentials for private inputs exist, or none are needed       |
| `StatusesSent`   | The git host accepted the last status                              |
| `SourcesExposed` | A warning: the repo is private, but its cache is public            |

A Cache has the condition `Ready`.
