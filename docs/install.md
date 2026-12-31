# Installing Nixsmith

Everything that Nixsmith needs in Kubernetes is a file, so it can all be in the git repo that your cluster is made from. Nothing has to be done by hand in the cluster, and a new one gets the same files.

The examples use [Flux](https://fluxcd.io), the namespace `nixsmith` and the address `https://nixsmith.example.com`. For other tools, see [Without Flux](#without-flux).

## What you need

- Kubernetes 1.36 or newer with x86_64 nodes.
- A network plugin that enforces network policies. Without one, builds of pull requests from forks fail on purpose.
- PostgreSQL 18 or 19, with an empty database whose owner Nixsmith connects as. Connect directly, or through a pooler in session mode.
- An empty S3 bucket. Add a lifecycle rule that aborts incomplete multipart uploads after a day.
- An address that users and git hosts can reach.
- For login, an OIDC provider. Without one, only what is public is visible, and nobody can start or cancel builds.

## 1. Put the seccomp profile on every node

Builds run in Nix's sandbox, which needs a few system calls that Kubernetes blocks by default. The profile [`deploy/seccomp/builder.json`](../deploy/seccomp/builder.json) allows them. Add it to the configuration of every node that runs builds, at this path:

```text
/var/lib/kubelet/seccomp/nixsmith/builder.json
```

If the kubelet's root directory is not `/var/lib/kubelet`, use its `seccomp` folder instead.

Some systems choose the path themselves. Talos has a [document for seccomp profiles](https://docs.siderolabs.com/kubernetes-guides/security/seccomp-profiles), and puts them into the folder `profiles`. With the name `nixsmith-builder.json` there, set this in the chart:

```yaml
builderPolicy:
  spec:
    seccompProfile: profiles/nixsmith-builder.json
```

## 2. Add the secrets

Nixsmith only reads these secrets, and never creates or changes one of them. How they get into the namespace is up to you: encrypted in git, from a password manager, or another way.

| Secret               | Keys                                          | Value                                                                            |
| -------------------- | --------------------------------------------- | -------------------------------------------------------------------------------- |
| `nixsmith-database`  | `uri`                                         | `postgresql://user:password@host/nixsmith`                                       |
| `nixsmith-s3`        | `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`  | From your S3 provider                                                            |
| `nixsmith-webhooks`  | `key`                                         | At least 32 random characters, such as from `openssl rand -hex 32`               |
| `nixsmith-oidc`      | `client-id`, `client-secret`                  | From your OIDC provider, see below                                               |
| `main-signing`       | `trusted`, `untrusted`                        | The [signing keys](configure.md#signing-keys) of the cache `main`                |
| `github` or `forgejo` | Depends on the [git host](configure.md#git-hosts) | From your git host                                                          |

The names are examples. The values of the chart and the resources below say which secret is used for what.

For login, register a confidential client at your OIDC provider with the redirect address `https://nixsmith.example.com/auth/callback`.

**Keep the secrets outside the cluster.** A new cluster needs the same signing keys, or your machines do not accept the cache any more. It also needs the same webhook key.

## 3. Add the chart

```yaml
apiVersion: v1
kind: Namespace
metadata:
  name: nixsmith
---
apiVersion: source.toolkit.fluxcd.io/v1
kind: OCIRepository
metadata:
  name: nixsmith
  namespace: nixsmith
spec:
  interval: 1h
  url: oci://ghcr.io/krezh/charts/nixsmith
  ref:
    tag: … # the version to install
  layerSelector:
    mediaType: application/vnd.cncf.helm.chart.content.v1.tar+gzip
    operation: copy
---
apiVersion: helm.toolkit.fluxcd.io/v2
kind: HelmRelease
metadata:
  name: nixsmith
  namespace: nixsmith
spec:
  interval: 1h
  chartRef:
    kind: OCIRepository
    name: nixsmith
  install:
    crds: CreateReplace
  upgrade:
    crds: CreateReplace
  values:
    publicUrl: https://nixsmith.example.com
    database:
      existingSecret:
        name: nixsmith-database
    s3:
      bucket: nixsmith
      region: us-east-1
      endpoint: https://s3.example.com # leave out for AWS
      existingSecret: nixsmith-s3
    webhooks:
      existingSecret:
        name: nixsmith-webhooks
    oidc:
      issuer: https://id.example.com
      group: ci # its members may start and cancel builds, and push to caches
      existingSecret:
        name: nixsmith-oidc
    ingress:
      server:
        enabled: true
        className: nginx
        tls:
          - secretName: nixsmith-tls
            hosts: [nixsmith.example.com]
```

- `crds: CreateReplace` also updates the resource definitions. Helm does not do that by itself.
- For the Gateway API, use `route.server` with `enabled: true` and `parentRefs` instead of `ingress`.
- An ingress controller may limit the size of requests. Uploads to the cache can be several gigabytes, so turn that limit off for this host.
- Builds may use up to 10 pods, and each up to 16 GiB of memory. Lower `workers.builder.maxMemory` if your nodes are smaller.
- Pods that build cannot reach private addresses. If your git host or an upstream cache has one, add it to `workers.networkPolicy.trustedEgress`. This is only for trusted builds.
- If your cluster's DNS pods do not have the label `k8s-app: kube-dns` in `kube-system`, set `workers.networkPolicy.dns`.

[`values.yaml`](../deploy/chart/values.yaml) in the chart explains every setting. The server's part of it is made with bjw-s's `common` library, the one behind `app-template`, so everything that works there works here too.

### PostgreSQL with a client certificate

The address of the database can name certificates instead of a password. Mount them into the server's pod:

```yaml
persistence:
  certificates:
    type: secret
    name: nixsmith-postgres-cert # with tls.crt, tls.key and ca.crt
    defaultMode: 0600
    globalMounts:
      - path: /certificates
        readOnly: true
```

The address is then, on one line:

```text
postgresql://nixsmith@host/nixsmith?sslmode=verify-full&sslcert=/certificates/tls.crt&sslkey=/certificates/tls.key&sslrootcert=/certificates/ca.crt
```

## 4. Add a git host, a cache and a repo

```yaml
apiVersion: nixsmith.dev/v1alpha1
kind: GitHost
metadata:
  name: github
  namespace: nixsmith
spec:
  type: github
  url: https://github.com
  credentialsSecretRef:
    name: github
---
apiVersion: nixsmith.dev/v1alpha1
kind: Cache
metadata:
  name: main
  namespace: nixsmith
spec:
  public: true
  signingKeySecretRef:
    name: main-signing
---
apiVersion: nixsmith.dev/v1alpha1
kind: Repository
metadata:
  name: my-flake
  namespace: nixsmith
spec:
  gitHostRef:
    name: github
  owner: example
  name: my-flake
  cacheRef:
    name: main
```

[Repos, caches and builders](configure.md) explains these resources and what the git host needs.

Kubernetes only accepts them once the chart has installed their definitions. So put them in a folder of their own, with a Flux Kustomization that waits for the one with the chart:

```yaml
apiVersion: kustomize.toolkit.fluxcd.io/v1
kind: Kustomization
metadata:
  name: nixsmith
  namespace: flux-system
spec:
  interval: 1h
  path: ./nixsmith/chart
  prune: true
  wait: true
  sourceRef:
    kind: GitRepository
    name: flux-system
---
apiVersion: kustomize.toolkit.fluxcd.io/v1
kind: Kustomization
metadata:
  name: nixsmith-resources
  namespace: flux-system
spec:
  dependsOn:
    - name: nixsmith
  interval: 1h
  path: ./nixsmith/resources
  prune: true
  sourceRef:
    kind: GitRepository
    name: flux-system
```

Then open the web UI to follow the first build, and [let your machines use the cache](use-a-cache.md).

## Without Flux

Any tool that installs Helm charts works. It has to do two things that Helm does not:

- update the resource definitions, which are in the chart's folder `crds`, before the rest of the chart,
- add the resources of step 4 only after these definitions.

## Upgrading

Read the release notes, [make a backup](backups.md), and change the version in git. The server updates its database when it starts. An older version does not start with a newer database.

## A new cluster with the old data

Nixsmith keeps everything that lasts in PostgreSQL, in the bucket, in git and in your secrets. To move to a new cluster, or to install the old one again:

1. Restore PostgreSQL if it was in the cluster. The bucket stays as it is, or is restored too.
2. Let your tool apply the same files and secrets as before.

The first server that starts compares the database with the bucket. It goes on where the old one stopped, and nothing is built that is there already. [Backups](backups.md#restoring) says what happens if one of them is older.

**The database has to be restored before the server can do anything.** With an empty database and a bucket that has files, the server does not start.

## Problems

| What you see                                                                | What to do                                                                                          |
| --------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| The server does not start                                                   | `kubectl logs deployment/nixsmith` names the setting or service that does not work                  |
| The log says that the database is empty, but the bucket is not              | [Restore the database](backups.md#restoring), or empty the bucket to start from nothing             |
| A cache is not served                                                       | `kubectl describe cache <name>` names the secret or key that is missing                             |
| Nothing is built                                                            | `kubectl describe repository <name>` shows under "Conditions" what is missing                       |
| A pod does not start, and the build says that a seccomp profile is missing  | Do step 1 on that node                                                                              |
| A build of a fork fails because the cluster does not isolate it             | The network plugin does not enforce network policies                                                |
| Pods do not start because no node has room                                  | Lower `workers.builder.resources` or add nodes                                                      |
| `WebhookReady` is false on GitHub                                           | The app needs the permission "Webhooks: write", also accepted for its installation                  |
| `WebhookReady` is false on Forgejo or Gitea                                 | The token has to belong to an admin of the repo                                                     |
| Pushes to Forgejo or Gitea are only noticed after up to ten minutes         | The git host does not send webhooks to private addresses. [Allow the address](configure.md#forgejo-and-gitea) |
