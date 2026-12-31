# Security

This page says who can do what, and what you have to decide. The [design](design.md#security) has the details.

## Who is trusted

| Who                                                     | Can                                                                           |
| ------------------------------------------------------- | ----------------------------------------------------------------------------- |
| Who may change resources or secrets in its namespace    | Everything                                                                    |
| Who can push to a branch that is built                  | Run code in trusted builds, and so put any result in the repo's cache         |
| Members of the OIDC group                               | Start, cancel and retry builds, see all repos, and push any result to a cache |
| Machines with a push token                              | Push any result to that one cache                                             |
| Everyone else who can log in                            | See all repos, builds and logs                                                |
| Everyone                                                | See repos with `publicRead`, and read public caches                           |

- Repos that share a cache trust each other. Give repos with different owners different caches.
- If your OIDC provider lets in people who should not see private repos, limit there who may use the client.
- Who leaves the group keeps their rights until their session ends, after 12 hours at most.

## Pull requests from forks

They run code from strangers. By default they are not built, and neither are those of people without write access to the repo.

If you allow them with `pullRequests.forks: true`, their builds are untrusted:

- Their results are in an area of their own, signed with another key. Your machines never see or accept them.
- They get no credentials for private inputs, and cannot read a private cache.
- They reach the internet and the server's endpoints for builds, but nothing else in the cluster. If the cluster does not enforce this, the build fails before any of their code runs.
- Import from derivation is off, the flake's `nixConfig` is ignored, and pods are never privileged.

What remains:

- They can use your pods and your internet connection. `maxPods` limits this for each repo, and `authors: team` limits who can.
- Pods share the kernel of their node. They run in user namespaces and with a seccomp profile, but a flaw in the kernel could still let a build out. Use `nodeSelector` in a BuilderPolicy to keep such builds on nodes of their own.
- With `authors: anyone` and `forks: false`, anyone who can create a branch in the repo runs trusted builds. They need write access for that anyway.

## The cluster

- The server runs under the Pod Security Standard `restricted`, and has no rights outside its two namespaces.
- Builds have a namespace of their own with the standard `baseline`. Do not run anything else there.
- In that namespace the server can create secrets, but not read them.
- A BuilderPolicy with `privileged: true` gives trusted builds full control over their node. Avoid it.
- The network policies block private addresses. If your nodes have public ones, add those to `workers.networkPolicy.blocked`.
- On k3s, pods always reach services of the type NodePort on their own node, whatever the policy says.
- The port for [metrics](monitoring.md) needs no login. Pods in other namespaces can read it unless you add a policy of your own.

## Secrets

- Secrets are never values of the chart, and never in the database. Of tokens, it only has hashes.
- In its own namespace the server can read secrets, but not create or change them.
- Signing keys and git credentials never reach a pod that builds.
- A public cache also has the sources of what is in it. Anything secret in a flake is then public.
- The logs of a repo with `publicRead` are public, so builds should not print secrets.

To give all webhooks of a git host new secrets, raise `webhookRotation` in its GitHost. The old ones work for one more day.
