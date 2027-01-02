# Nixsmith design

How Nixsmith works inside. To use it, start with [Installing Nixsmith](install.md).

Nixsmith watches git repos, evaluates and builds what changed in Kubernetes, keeps the results in its own cache, and reports back to the git host.

## Components

| Program              | Runs as                          | Does                                                                  |
| -------------------- | -------------------------------- | --------------------------------------------------------------------- |
| `nixsmith-server`    | Deployment, one or more replicas | API, web UI, cache, webhooks, controllers, scheduler                  |
| `nixsmith-evaluator` | One pod per build                | Evaluates the flake, uploads the `.drv` files and the list of outputs |
| `nixsmith-builder`   | One pod per step                 | Builds a set of derivations with Nix's daemon, uploads the results    |
| `nixsmith`           | On a user's machine              | Command line, using only the API                                      |

Outside services: PostgreSQL for all state, S3 for NARs and finished logs, an OIDC provider for login.

Every replica serves the API, web UI and cache. Controllers and the scheduler run on one replica at a time, chosen with a PostgreSQL advisory lock.

Pods run in their own namespace, separate from the server's. There the server may only manage pods and secrets.

### How they talk

- Pods call the server over HTTP. The server never calls a pod.
- Nothing asks every few seconds whether something changed. The server watches its resources, its secrets and the worker pods in Kubernetes, and PostgreSQL announces changes with `LISTEN`/`NOTIFY`. What arrives within 200 ms is handled together.
- A notification only says what kind of thing changed. Whoever gets it reads the current state from the database. After a lost connection, everything is read again.
- Timers are only for deadlines, like a pod that has been silent for two minutes, and for trying again five seconds after an error. Two things are still looked at regularly, because nothing announces them: missed webhooks (see "Webhooks") and the memory of a builder pod (see "Builder pods").
- A replica that does not lead waits for the advisory lock, and gets it as soon as it is free. It waits with a new statement every minute, because PostgreSQL cannot clean up rows that were replaced since the oldest one started. The leader notices when the connection that holds the lock is closed. It then stops what only the leader does at once, also in the middle of it.
- The API writes what a user asked for to the database. Only the scheduler acts on it.

## Crates

| Crate       | Responsibility                                                                        | May depend on                                       |
| ----------- | ------------------------------------------------------------------------------------- | --------------------------------------------------- |
| `core`      | Shared types, rules and wording, API and worker messages. Must compile to WebAssembly | nothing                                             |
| `forge`     | Git hosts: webhooks, events, statuses, pull requests, git access                      | `core`                                              |
| `eval`      | Fetches the inputs of flakes and evaluates them with evix                             | `core`                                              |
| `scheduler` | Plans steps and decides what runs next, as plain functions                            | `core`                                              |
| `engine`    | Runs builds through Nix's daemon                                                      | `core`                                              |
| `store`     | PostgreSQL and S3                                                                     | `core`                                              |
| `logs`      | Moves finished logs to S3, and reads logs from wherever they are                      | `core`, `store`                                     |
| `cache`     | Binary cache, reading `.drv` files, upload checks, signing, upstream caches, clean-up | `core`, `store`                                     |
| `k8s`       | Resources, and creating and watching pods                                             | `core`                                              |
| `client`    | Requests to the server, and uploading from the local Nix store                        | `core`                                              |
| `worker`    | What pods tell and ask the server                                                     | `core`, `client`                                    |
| `login`     | Asks the OIDC provider who someone is                                                 | nothing                                             |
| `api`       | HTTP API, sessions, logs, worker endpoints, webhook endpoints, git proxy              | `core`, `store`, `cache`, `forge`, `login`, `logs`  |
| `web`       | Leptos UI, running in the browser on top of the API                                   | `core`                                              |
| `cli`       | Command line program                                                                  | `core`, `client`                                    |
| `server`    | Program: connects the parts, metrics and health checks                                | `api`, `k8s`, `scheduler`, and what those use       |
| `evaluator` | Program                                                                               | `core`, `eval`, `worker`                            |
| `builder`   | Program                                                                               | `core`, `engine`, `worker`                          |

The server serves the built files of `web`, but does not link to it. Pods contain no database, signing or git host code.

`crates/structure/src/rules.rs` enforces this for the crates that exist. When a crate is added, its row is copied there.

### Interfaces

Only these sit behind a trait. Storage uses the `object_store` library, whose own trait lets tests keep files in memory.

```rust
trait GitHost {
    async fn ensure_webhook(&self, repo: &RepoRef, wanted: &WantedWebhook) -> Result<HookId>;
    async fn remove_webhook(&self, repo: &RepoRef, id: &HookId) -> Result<()>;
    async fn heads(&self, repo: &RepoRef) -> Result<Heads>;
    async fn pull_requests(&self, repo: &RepoRef) -> Result<Vec<PullRequest>>;
    async fn pull_request(&self, repo: &RepoRef, number: i64) -> Result<Option<PullRequest>>;
    async fn can_write(&self, repo: &RepoRef, user: &UserName) -> Result<bool>;
    async fn is_on_branch(&self, repo: &RepoRef, branch: &str, commit: &CommitId) -> Result<bool>;
    async fn resolve(&self, repo: &RepoRef, reference: &str) -> Result<Commit>;
    async fn git_access(&self, repo: &RepoRef) -> Result<GitAccess>;
    async fn set_status(&self, repo: &RepoRef, commit: &CommitId, status: &CommitStatus) -> Result<()>;
}

trait Engine {
    async fn fetch(&self, paths: &[StorePath]) -> Result<Vec<StorePath>>;
    async fn build(&self, request: BuildRequest, log: &dyn Fn(&str)) -> Result<Outcome>;
}
```

- Checking and reading events is not part of it. Forgejo and Gitea send them with GitHub's signature, headers and names too, so one reader serves all three.
- Methods are added with the feature that needs them.
- `resolve` finds the commit and its message for a branch or a commit id, for builds that someone starts by hand.
- `heads` returns the default branch's name and all branches. `pull_requests` returns the open ones, and `pull_request` a single one if it is open, each with number, title, author, commit, target branch, and whether it is from a fork.
- `can_write` uses `/repos/{owner}/{repo}/collaborators/{user}/permission`, which GitHub, Forgejo and Gitea all have. Only a clear yes counts.
- `is_on_branch` compares a commit with a branch, for builds that someone starts by hand.
- `git_access` gives the clone address and a credential, for the server's git proxy only.
- `Engine::fetch` gets paths from the caches, and returns those that it could not get. Nix gives up on all downloads when one fails and only prints why, so this tries again after 1, 5 and 20 seconds and logs what Nix printed. `Engine::build` builds one derivation, and passes on each line of its log at once. Dropping a future cancels it. The order and what follows a failure are up to `builder`, so they work the same with any engine.

## From push to result

1. **Event.** The webhook signature is checked in constant time before anything in the body is used. Bodies without a signature, or for an unknown repo, are not even received. Then the branch and pull request rules decide whether to build.
2. **Evaluation.** An evaluator pod fetches the flake's inputs, and then evaluates `packages`, `checks`, `nixosConfigurations` and `devShells`. For a NixOS configuration it builds `config.system.build.toplevel`.
3. **Upload.** It sends the `.drv` files, from which the server reads the dependency graph itself, so a pod cannot lie about it. Then it sends the list of outputs, in parts of at most 1 MiB. The server answers with what no cache has, and the pod uploads the `.drv` files and sources that are needed to build that.
4. **Planning.** The server drops what the cache or an upstream cache already has, and divides the rest into steps. This can take minutes for a whole system, so it happens next to the scheduler, for up to four scopes at once. Builds of the same scope share steps and are planned one after another.
5. **Building.** Each step runs in a fresh builder pod. Every finished derivation is uploaded at once, not only at the end.
6. **Reporting.** Statuses go to the git host as they change. Failed updates are retried.

There is one build per repo, commit and scope. A push and a pull request for the same commit are two refs of the same build. A commit that already has a trusted build is not built again for an untrusted pull request.

A pull request is built at its own newest commit, not at a merge with the target branch.

A push event names the commit before it. If the database has another one, or the branch was deleted, the server asks the git host for the current state instead.

Missed events are found by comparing branches and pull requests with the database, at startup and every ten minutes. A pull request that the list of the git host does not contain is asked for by its number before it counts as closed.

### Scopes

A scope decides which builds share work and results. It is one of:

- a cache's trusted builds, from every repo that uses the cache,
- one untrusted pull request in a cache. Its own commits share with each other, and with nothing else.

`ResultScope` in `core` holds this rule.

### Source access

Pods never hold git credentials. The server offers each evaluator a read-only git proxy for its one repo and adds the credentials itself. The flake still sees its real revision.

A fork's commit is fetched by its id from the base repo, which has it under the pull request's ref. So forks need no access of their own.

Private flake inputs need extra credentials on the Repository resource. The evaluator gets them with its job, and only for trusted builds.

### Evaluation rules

- One broken output is reported and does not stop the others.
- Outputs that need a system or feature no builder offers are skipped, and shown as skipped with the reason.
- Import from derivation is allowed for trusted builds and off for untrusted ones. What it builds stays in the evaluator pod. If an output needs it too, a builder builds it again.
- The evaluator fetches only the commit itself, without its history. So `self.revCount` is not available.
- With `acceptFlakeConfig`, trusted evaluations use the caches, their keys, the experimental features and `allow-import-from-derivation` of the flake's `nixConfig`, and report the caches. Other settings could turn off the sandbox or read the pod's tokens, so they are ignored. These count as upstreams of the whole Cache, because its repos share steps and results. They do for a week after they were last named, so that builds that rely on them can finish, or until the setting is turned off. Pods of untrusted builds use them too, but cannot add any. The server's own caches are left out.
- A derivation whose `.drv` file is larger than 16 MiB cannot be built. Only the outputs that need it fail.
- What Nix prints is passed on as it comes, and only its end is kept for the reason of a failure.
- Lines that start with `evaluation warning:` are also kept with the build, each only once and with how often it came, and at most 100 of them. The web UI shows them without opening the log. Of a longer warning this is the first line, because Nix does not mark where it ends. A build with warnings still succeeds.
- Content-addressed derivations whose output path is unknown before building are refused with a clear message in the first version.

### Memory of an evaluation

The evaluator uses [evix](https://github.com/manic-systems/evix), a library that runs Nix's own evaluator in worker processes. The workers are the same program, started again. Unlike in nix-eval-jobs, Nix's garbage collector works while an output is evaluated. The largest system of one real flake then needs 2.2 GiB instead of 3.6 GiB.

- Inputs are fetched first, two at a time, by a separate `nix` process. The memory this takes is free again before the evaluation.
- Three quarters of the pod's memory are for workers, and the number of workers follows from that, at about 4 GiB each.
- A worker that used more than 1500 MiB starts again before the next output.
- A worker cannot get more than its share. Nix then collects garbage more often, and if that is not enough, only this output fails, and its reason names the limit. Without this limit the kernel would stop the whole pod.

`vendor/nix-bindings-sys` is a copy of the crate through which evix calls Nix, with one line changed to build with Nix 2.36. It can go once evix uses a release that does.

### Flake inputs

The evaluator uploads the inputs to the build's scope, while it evaluates. Later evaluations find them there, because Nix asks its caches for every locked input before it asks where the input comes from. So an evaluation also works if that place is down.

- With credentials for private inputs, any input can be private. So if the cache is public, none are uploaded here. One that a derivation has as its source is uploaded like any other source.- The inputs of an untrusted pull request stay in its own area, like all its results.
- They are not needed by any result, so clean-up goes by their last use, and each evaluation is one.
- A failed upload does not stop the evaluation.

### Derivations and sources

A `.drv` file is only the recipe for a build. A large NixOS configuration has about 25,000 of them, 95 MB together, and nearly all change with each nixpkgs update. Most are never needed again, because a cache already has their results.

- **PostgreSQL holds the graph**, and no file contents. The server sees every `.drv` file once, in a compressed stream, and does not keep it.
- **S3 holds the `.drv` files of what has to be built**, as one compressed bundle per evaluation. A scope remembers which bundle has which file. If the scheduler needs a file that is in no bundle, because clean-up removed a result, the flake is evaluated again.
- The server calculates the path of each file again, and refuses one that does not match or whose inputs it does not have. It checks each one when it arrives, so an upload without end cannot fill its memory.
- It also calculates the output paths again, as Nix does. For that it keeps one hash per derivation. Otherwise a `.drv` file could claim the path of another package. Checked with all files of such a configuration.
- Each scope has its own list of derivations. Another pull request has to upload the full files, and does not learn that they exist.
- Only sources that a build still needs are uploaded, because all sources together are 1.1 GB.

### Reporting to the git host

Commit statuses are used on every host, since GitHub, Forgejo and Gitea all have them. GitHub shows them among a commit's checks.

- `nixsmith` is the overall result, and the one to require in branch protection. It names up to three outputs that were built or failed, such as "Built mars and hello in 14 min, 43 from the cache".
- Each failed output also gets `nixsmith: <output>` with a link to its log, for at most 20 outputs. The overall status says how many more there are. The text is the first error in the end of the log, or else its last line.
- When a retry succeeds, the statuses of outputs that failed before are updated.
- Cancelled builds use the state `error` with the text "Cancelled", because GitHub has no such state. Refused pull requests use it too, with the reason.
- Several builds can have the same commit. A trusted one counts first, then the newest untrusted one, and a refused one last. Otherwise anyone could replace the result of a commit by opening a pull request with it.
- While a build runs, updates for its commit are combined, and sent at most once every ten seconds. The final one is sent at once.
- Statuses do not say how many outputs are built so far. GitHub accepts 1,000 statuses per commit and name, and [about 500 such requests an hour](https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api), which long builds would use up.
- PostgreSQL knows what the host was last told, so only changes are sent, also after a restart. Triggers note which commits changed, in the same transaction.
- A refused update is tried again after 10 seconds, then after twice as long each time, up to 15 minutes, and given up after a day. A host that does not answer gets no statuses for 30 seconds, and one that wants fewer requests gets none for as long as it asks.

### Webhooks

- The public address is one server setting. Every repo has its own webhook. On GitHub, the app creates it, and the app's own webhook is not used.
- Secrets are not stored. Each is derived with HMAC from the server's webhook key, the git host with its address, the repo and a rotation number. So a server that was replaced cannot sign events for the new one.
- The address is `/webhooks/<git host>/<repo id>`. So the server knows which secret to check with before it reads the body.
- Raising `webhookRotation` on the GitHost gives every webhook a new secret. The previous one is accepted for one day. Forgejo and Gitea ignore a new secret for an existing webhook without an error, so there a new webhook replaces the old one. A hash of the secret is stored, so a changed webhook key is noticed too.
- The server checks a repo when it starts, when a setting changes and every ten minutes, or after a minute if something failed. It repairs a webhook that was changed, disabled or deleted. It finds its own by the stored id, or by its address if the id is gone. It never touches others. An id only counts for the server it came from.
- On GitHub, the app needs write access to "Webhooks". If that is missing, `WebhookReady` says so.

**Missed pushes.** Each check also compares the branches on the git host with the newest known commits, and builds what is new. An event is not trusted to be the newest: it names the commit it replaces, and if that is not the one the server knows, nothing changes and the git host is asked after 70 seconds. The check leaves out branches that changed in the last minute, since a git host can show the old commit for a moment.

**Private addresses.** Forgejo and Gitea refuse to send webhooks to private addresses unless the admin allows it, with `ALLOWED_HOST_LIST` under `[webhook]` in Forgejo and under `[security]` in Gitea 28.

## Planning steps

Let _M_ be the derivations that must be built: walk down from each output and stop at anything already in a cache.

1. **Reuse.** If a derivation in _M_ already belongs to an unfinished step in the same scope, wait for that step.
2. **Share.** For each remaining derivation, find which outputs need it. If two or more do, it is shared.
3. **Big ones alone.** A shared derivation gets its own step if it asks for `big-parallel` or the admin listed its name.
4. **Group the rest.** Shared derivations go in one step when they are needed by the same outputs _and_ depend on the same big derivations.
5. **Outputs.** Each output gets a step with everything only it needs. An output with nothing left gets no step.

The second condition in rule 4 matters. Without it, a group could contain both something a big derivation needs and something that needs the big derivation, and the two steps would wait for each other forever.

A build is linked to every step it needs, also indirectly. Those steps can also have derivations that only builds of another repo need, so `build_derivations` says which ones the build itself needs. It shows only those. Every missing derivation belongs to exactly one unfinished step per scope, so nothing is built twice within a scope.

A step is ready when everything it needs from other steps is in the cache. It does not have to wait for those steps to finish completely.

### Choosing what runs

Ready steps run oldest build first, within a limit for the whole installation and one per repo. Steps that more builds wait for go first within a build. Evaluator pods count towards both limits.

## States

```text
build:       queued → evaluating → building → succeeded | failed | cancelled
             not_allowed   (a pull request the rules refuse, with the reason)
output:      waiting → building → succeeded | failed | dependency_failed | cancelled
             skipped
derivation:  waiting → building → succeeded | failed | dependency_failed | cancelled
step:        waiting → ready → running → finished | cancelled
attempt:     created → running → finished | lost | cancelled
```

- Derivation states are kept per step. An output's state follows from its derivation, so a build that shares a step does not fail because of something it does not need.
- A build succeeds when every output that was not skipped succeeds. If any output fails to evaluate or build, it fails.
- An attempt is one pod, for one step or one evaluation. Its name comes from the attempt's id, so creating it twice is harmless.

| What happens                                | Result                                                                                                                                         |
| ------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| A derivation fails                          | Failed, no retry. What needs it becomes `dependency_failed` and names it. The rest of the step goes on                                         |
| Pod or node disappears                      | Attempt lost, and a new one starts. After three lost attempts, what is unfinished fails                                                        |
| No heartbeat for two minutes                | Same. Its token stops working, also for an upload that has already begun, and the pod is deleted first                                                                                     |
| A pod has not started after 15 minutes      | Same, and the reason includes what Kubernetes says, for example that no node has room                                                          |
| A builder uses three quarters of its memory | The limit of the running pod is doubled, up to `builder.maxMemory`, or raised by what its node has room for. The build goes on                 |
| Out of memory anyway                        | A new pod gets twice the memory, up to `builder.maxMemory`. After that, the derivations that were running fail, and the reason names the limit |
| Timeout                                     | Failed as "timed out", no retry                                                                                                                |
| Server restarts                             | Pods keep building and resend unconfirmed events. The new server compares database and pods, and counts missing heartbeats from its own start  |
| PostgreSQL or S3 is down                    | Nothing new starts. Pods repeat requests until their time limit                                                                                |
| New push to a branch or pull request        | An older build that no ref points to any more is cancelled, except for pods already running, which finish                                      |
| User cancels a build                        | Its steps stop, also running ones, unless another build needs them                                                                             |
| User retries a build                        | The same build goes on with new steps for what failed or was cancelled. If evaluation failed or did not finish, it is evaluated again                            |
| User starts a build                         | The branch or commit is looked up on the git host. If that build exists and is finished, it is retried                                         |

Users can only start trusted builds of commits on a branch of the repo itself. A fork's commit is refused.

Retries skip finished derivations whose results are still in a cache. What clean-up has removed is built again. The same check is made when a successful build is started by hand, or when a branch or pull request moves to one that no other is at. A new pod for the same step starts with the memory that the last one said it had, but never with more than `builder.maxMemory`, or less than usual.

## Database

| Table                  | Holds                                                                                                                                               |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `repos`                | Synced from the Repository resource, and since when inactive                                                                                        |
| `webhooks`             | Git host, repo, id on the host and which server that is, rotation number, hash of the secret, state                        |
| `events`               | Delivery ids already handled                                                                                                                        |
| `scopes`               | Cache, and the pull request if untrusted                                                                                                            |
| `builds`               | Repo, commit, scope, state, reason. Unique per repo, commit and scope                                                                               |
| `build_refs`           | Branches and pull requests that point to a build, with a pull request's target branch                                                               |
| `outputs`              | Build, attribute, system, derivation, state, evaluation error                                                                                       |
| `build_warnings`       | Build, text, and how often the flake printed it                                                                                                     |
| `derivations`          | Path, name, system, required features, sources, and the hash that output paths of others follow from. Filled only from files the server has checked |
| `scope_derivations`    | Which scope has which derivation, and in which bundle its `.drv` file is, if it was needed                                                          |
| `derivation_bundles`   | Files in S3 with `.drv` files, and when last needed                                                                                                 |
| `derivation_outputs`   | Derivation, output name, store path, and the hash if fixed                                                                                          |
| `derivation_inputs`    | Edges of the graph                                                                                                                                  |
| `steps`                | Scope, kind, state                                                                                                                                  |
| `step_derivations`     | Step, scope, derivation, state                                                                                                                      |
| `build_steps`          | Which builds need which step                                                                                                                        |
| `build_derivations`    | What was built for each build                                                                                                                       |
| `attempts`             | Step or evaluated build, pod, state, heartbeat, last event number, hash of the pod's token                                                          |
| `log_chunks`           | Attempt, derivation, position, lines. Moved to S3 at the end                                                                                        |
| `logs`                 | Attempt, derivation, S3 key, size                                                                                                                   |
| `log_uploads`          | Files with logs that are being written to S3                                                                                                        |
| `caches`               | Synced from the Cache resource, and since when inactive                                                                                             |
| `cache_paths`          | Scope, store path, object, how a path follows from its contents if it does, and the attempt, user or push token that added it                       |
| `path_info`            | Scope or upstream, store path, size, references. Outlives the file itself                                                                           |
| `objects`              | NARs: hash, size, size when compressed, when last needed                                                                                            |
| `chunks`               | Files in S3 with parts of NARs: state, hash of the contents, size, when last needed                                                                 |
| `object_chunks`        | Which chunks a NAR consists of, in their order                                                                                                      |
| `flake_caches`         | Repo, address and keys of the caches that accepted flakes name, and when that was last |
| `upstream_paths`       | What upstream caches answered, kept for one hour if missing and one day if present. Only counts for the same address and keys                                                                  |
| `pushes`, `push_paths` | Cache, name if given, who pushed, when, whether complete, and the paths                                                                             |
| `roots`                | What clean-up must keep for pushes                                                                                                                  |
| `status_updates`       | Commits whose statuses changed, and when they were last tried                                                                                       |
| `sent_statuses`        | What the git host was last told about each commit                                                                                                   |
| `sessions`             | Hash of the token, user, whether in the group, when it ends                                                                                         |
| `build_times`          | How many builds of each repo ended in which state, and how long they took. For metrics                                                              |
| `ended_pods`           | How many pods ended, by kind and state. For metrics                                                                                                 |

- The migrations in `crates/store/migrations` hold the exact columns. A released migration is never edited, only followed by a new one.
- PostgreSQL 18 and 19 are supported, and all tests run on both. The server refuses to start on anything older.
- Builds, steps and cached paths each have a required scope, and the queries in `store` always take one.
- `step_inputs` says what a step needs from which other step. A plan is saved with the same few statements however many steps it has, because everything else that changes steps waits meanwhile. Changes to steps follow one another, with a lock that all replicas share. Cancelling a replaced build and giving up on an evaluation use it too, and check first whether the branch came back or the result arrived in the meantime.
- A partial unique index on scope and derivation in `step_derivations`, for rows still waiting or building, prevents double work.

### S3

```text
chunks/<first two characters>/<random id>.zst
derivations/<random id>.zst
logs/<attempt id>/<random id>.zst
```

Random names mean an upload can never overwrite an existing file. If the same chunk or NAR was stored in the meantime, the new one is dropped and the old one is used. Uploading always needs the full contents, so nobody learns whether something already exists.

A row in `chunks`, `derivation_bundles` or `log_uploads` is written before the upload starts, so clean-up can find uploads that were never finished.

### Chunks

NARs are cut into chunks of about 1 MiB, and each chunk is stored once for all caches. The cuts follow from the contents (FastCDC), so an insertion changes only the chunks around it. A NAR below 256 KiB is always one chunk.

Measured in December 2026 with 6 GB of packages from a NixOS machine, two or three builds of each:

| Average size | Stored  | Files  |
| ------------ | ------- | ------ |
| Whole NARs   | 2.01 GB | 1,091  |
| 64 KiB       | 1.59 GB | 46,171 |
| 256 KiB      | 1.59 GB | 12,379 |
| **1 MiB**    | 1.60 GB | 3,767  |
| 4 MiB        | 1.68 GB | 1,688  |

- The server cuts and compresses. Clients send and receive whole NARs, so plain Nix works.
- Each chunk is compressed with zstd on its own. Joined together they are still one valid zstd file, so a download needs no compression.
- The narinfo has no `FileHash`, which Nix does not need. It checks the signed `NarHash`.
- The sizes can change later. Old chunks stay readable, but are no longer shared with new ones.

### Logs

Logs are kept per derivation, because builds of different repos can share a step. A user sees a derivation's log only through a build they may see that needs it.

Pods send whole lines with their position, at most 256 KiB at a time. A part that arrives twice is ignored, and one that is missing is an error. The whole log arrives before the result of its derivation. New lines are in the database, and the replica that leads moves finished logs to S3.

Each log is cut off at 32 MiB, with a note at the end. Finished logs, builds and older pushes are deleted from the database after a set age.

## Cache

Nixsmith's own code, not an existing cache server or library, so that it can also show and compare revisions.

It is a standard Nix binary cache at `/cache/<name>`, readable by any Nix. A private one asks for a password, which Nix takes from its netrc file. The admin keeps the accepted passwords in a Kubernetes secret.

A public cache also exposes the sources that its results refer to. A Repository without `publicRead` that uses a public cache gets a warning condition.

Every upload has two steps, so a NAR can be sent in parallel and nothing half finished is ever visible:

1. `PUT /cache/<name>/upload/nar` with the NAR, compressed with zstd. The server measures hashes and sizes itself and answers with them and an id.
2. `PUT /cache/<name>/upload/paths/<store path>` with that id, the hash, the size and the references. This makes the path visible, all at once. If the path exists already, the first one stays.

An upload from a pod becomes visible only after the server has checked that:

- the token belongs to a running attempt,
- a builder uploads only outputs of derivations in its step,
- an evaluator uploads only paths that follow from their contents, such as sources. The server calculates the path itself, from the contents, name and references. This works for SHA-256, which Nix uses for them,
- the contents match the NAR hash and size,
- everything it refers to is already in the same scope, in the cache's trusted results if the pod may read those, or in an upstream cache.

Pods read through `/worker/v1/cache`, which shows exactly what their scope may read. A private cache's trusted results are hidden from untrusted builds, which then build those parts again.

### Pushing from a client

`nixsmith push <cache> <path or flake output>…` uploads finished results from any machine with Nix, without running a build. It never builds anything itself: a result missing from the local store is an error, and so is a flake that needs import from derivation. It ignores the flake's own Nix settings, which could allow that again.

- It sends everything the path refers to, dependencies first, and skips what the cache or its upstreams already have. An interrupted push can simply be run again.
- It reads the local store with Nix's own commands, and uses the same upload steps and hash checks as builder pods.
- Results become part of the cache's trusted area and are signed by the server. Later builds use them instead of building.
- The server can check that an upload is undamaged, but not that it was built honestly. **Whoever may push is fully trusted by everyone who uses the cache.**
- People need to be in the OIDC group. Machines such as CI runners use a push token, which the admin sets per cache in a Kubernetes secret. It gives access to nothing else.
- Each pushed path records who added it, so an admin can find and remove everything from one source.
- With `--name laptop`, clean-up always keeps the newest push of that name in that cache, with everything it refers to. A name counts as updated only when the whole push has arrived. Of two pushes at the same time, the one that finishes last has the name. Older pushes of the name, and pushes without one, go by age and size.
- `nixsmith push --forget laptop <cache>` drops a name, so clean-up may remove its results.
- `roots` has what a push asked for from its start. Completing a named push removes the roots of the older pushes of that name, and completing one without a name removes its own.
- Clean-up keeps everything the roots refer to and, while a push is unfinished, its `push_paths`. It removes unfinished pushes that were given up.

### Signing

- The server signs each path when it serves it, so a new key works at once for everything. Signing keys never enter a pod.
- The secret holds one or more keys, and all of them sign. To rotate, add the new key, wait until machines trust it, then remove the old one.
- The admin makes the keys. The server never does, because they have to outlive the cluster, and a secret that only exists in the cluster is easily lost. Without its secret, a cache is not served. The public keys are in the Cache's status.
- Every replica reads the secrets again when one changes, so new keys, passwords and tokens need no restart. If Kubernetes does not answer, it keeps using the last ones. Whether a cache is public always follows from its resource as it is now, and passwords and tokens from a secret that the resource no longer names are not accepted.
- Untrusted areas use a separate key, so their results are never accepted as trusted ones. A cache whose secret has the same key for both, also under another name, is not served, and its condition says why.

### Untrusted areas

Each untrusted pull request has its own area in the cache. Only pods building that pull request can read or write it, and normal users of the cache never see it. When its pull request is closed, clean-up empties the area, also in a cache without limits. If it is opened again, its earlier builds no longer count, and it is evaluated again. What clean-up has not removed yet is used.

### Clean-up

Kept: the latest successful results of each branch and pull request, and the newest push of each name, with everything they refer to, and whatever unfinished builds and pushes use. An output that failed in the newest build keeps its last good result. A build whose evaluation did not finish does not count as the newest. The rest goes when it was unused for longer than `maxAge`, or while the cache is larger than `maxSize`, starting with what was unused for the longest.

- Builds that someone started by hand, of a commit or of a branch that is not built otherwise, belong to no branch. Their results go by age and size.
- A cache without limits keeps everything, also after its resource is removed. Only what closed pull requests left in their untrusted areas goes.
- A use is a download, a build or push that finds the path in the cache, or uploading it again. It also counts for everything the path refers to, because Nix does not ask for what it already has.
- Nothing that was used in the last two days goes, whatever the limits say.
- Nothing that stays may refer to something that goes, also if another cache uses this one as upstream. If that protects the oldest paths of a cache that is too large, newer ones go instead. The decision is a plain function over all paths, `cleanup/plan.rs` in `cache`.
- Paths are removed 500 at a time, each before what it refers to, so stopping at any point leaves complete results. Clean-up locks their files' rows and checks that nobody used them since it decided. If someone did, it removes nothing and decides again. Whoever looks for a path locks the same row first, so they either find it and can use it, or find that it is gone.
- Chunks that no NAR needs are deleted a day after their last use, and uploads that never finished a day after they began. `.drv` bundles go after 30 days without use. The database forgets which files are in a bundle before the bundle is deleted, so an interruption leaves no reference to a missing file.
- Pushes that are not complete after 7 days are given up. The results of a repo whose resource was removed are kept for 30 days.
- Logs are deleted after `LOG_MAX_AGE`, 90 days by default, and finished builds and old pushes after `BUILD_MAX_AGE`, 365 days by default. The build a branch is at stays, and so do the builds that have its latest results. Steps, derivations, sizes and references go once no build or push in the history needs them. While flakes are evaluated, derivations that were uploaded or asked for since an hour before the oldest of these evaluations began stay too, with everything they need.

It runs on the leading server: when that starts, when the limits of a cache change, at most once an hour after builds and pushes, and once a day otherwise, because things also get old when nothing happens.

S3 keeps the parts of large uploads that were interrupted, and does not show them as files. Nixsmith writes files of up to 64 MiB in one request, so this can only happen to larger `.drv` bundles. A lifecycle rule on the bucket that aborts incomplete multipart uploads removes them.

### Packages from upstream caches

Planned. Every build pod starts with an empty store, so today each one downloads everything it needs from the upstream caches itself. Nixsmith will keep those packages in S3, and each one then comes over the internet once.

**Measured** in January 2027, with pods that start to download at the same moment. The nodes have 10 Gbit/s between each other and 1 Gbit/s to the internet. Speeds are of compressed files and for all pods together:

| Pods | From Nixsmith's cache in S3 | From cache.nixos.org |
| ---- | --------------------------- | -------------------- |
| 1    | 145 MB/s                    | 100 MB/s             |
| 3    | 355 MB/s                    | 105 MB/s             |
| 6    | 375 MB/s                    | 115 MB/s             |

The two sets were different packages of 2.6 and 4.7 GB unpacked, and those in S3 may still have been in memory there. In a real build of four NixOS systems and a few packages, the pods downloaded 36 GB, 31 GB of it from the internet, and the last system began to build after 4.5 minutes. At 375 MB/s, 36 GB take about 1.5 minutes. That is an estimate.

#### What a pod sees

Only `/worker/v1/cache` changes, which pods ask first already:

1. Nix asks for a path. If no scope that the pod may read has it, the server looks among the kept packages, and then asks the upstream caches.
2. The answer has the upstream's own signature, hash, size and references. Only the address of the file is Nixsmith's.
3. Nix downloads the file from the server. If it is not kept yet, the server gets it from the upstream cache, stores it, and passes it on meanwhile.

- Pods keep the upstream caches in their settings. If the server cannot get a path, it says that it does not have it, and Nix asks the upstream cache itself. So a problem with this makes builds slower, but does not fail them.
- Nothing changes for `/cache/<name>`. Other machines get upstream packages from upstream, and a public cache does not pass on what belongs to others.
- Evaluator pods use the same address, so this works for them too.

#### One download for all

After an update, all pods want the same new packages at the same moment. So the download is shared, also between replicas of the server:

- The first request adds a row for the download. Its replica gets the file, cuts it into chunks as for any other NAR, and records each chunk once it is in S3.
- Everyone who wants the file, also the first, gets the chunks that are there and then each new one. Replicas hear of new chunks from PostgreSQL, as they do of new log lines. So nobody waits for the whole file, and Nix, which gives up after 300 seconds without data, always gets some.
- A pod that goes away does not stop the download, because others can want it.
- While it runs, its replica renews the time in the row. If it has not done so for a minute, another replica starts again.
- If a download fails, the connections to the pods break and the row goes. Nix then tries again.
- Each replica gets at most 32 files at once. Each can need four chunks of up to 4 MiB in memory, before and after compression, so this needs at most about 1 GiB. Cutting and compressing needs processor time on the server the first time.

#### What can be trusted

- A package is only kept if a key of that upstream cache signed it, as is checked today. The server compares the hash of what it got with the signed one. If it differs, the file is dropped.
- The server does not sign these packages. Pods check the upstream's signature themselves, so they trust nobody new.
- Kept packages belong to an upstream cache, which means its address and keys, and not to a scope. A pod only gets those of the upstream caches of its own Cache. So a cache that one flake names is not used for builds of another Cache.
- Since everyone gets the same signed contents, trusted builds and pull requests can share them. A pull request can make the server keep more packages, but cannot change one. It could find out from the time a download takes that a package was used before. For packages from a cache that it can read anyway, that is acceptable.
- The file has to be at the upstream cache's own address. A narinfo that names another host is ignored.

#### Storage

The chunks go to `chunks/` like all others, so parts that a package shares with Nixsmith's own results are stored once. New tables:

| Table             | Holds                                                                         |
| ----------------- | ----------------------------------------------------------------------------- |
| `kept_packages`   | Upstream cache, store path, object, references, signatures, when last used     |
| `kept_downloads`  | Upstream cache, store path, which replica gets it, and when it last said so    |
| `download_chunks` | Which chunks of an unfinished download are there, in their order               |

A kept package is only a copy. It does not count as a result: planning and uploads still ask the upstream caches what they have. Otherwise a result could refer to something that other machines cannot get.

- **Clean-up:** by age and size, starting with what was unused for the longest. Every pod asks for each path it needs, so the last use is known exactly. Something that stays may refer to something that goes, because the server can get that again. As for everything else, nothing that was used in the last two days goes, so for that long it can be more than the limit.
- **Limits:** for the whole server, since several Caches can use the same upstream cache. They are apart from `retention`, so upstream packages never push out Nixsmith's own results.
- **Starting from old data:** a kept package with a missing chunk is forgotten. No build starts again because of it.
- **Second bucket:** kept packages are not copied there.

#### Settings

| Chart value                | Default | Meaning                                             |
| -------------------------- | ------- | --------------------------------------------------- |
| `upstreamPackages.keep`    | `true`  | Off: pods ask the upstream caches, as before        |
| `upstreamPackages.maxSize` | `100Gi` | The most that is kept, as stored in S3              |
| `upstreamPackages.maxAge`  | `30d`   | How long a package stays after its last use         |

One NixOS desktop needs 8.4 GB from cache.nixos.org, compressed. An update of nixpkgs replaces most of that.

Metrics: how much is kept, how much came from upstream caches, and how much was read from what is kept.

#### What stays slow

- The first build after an update still waits for the internet, but for each package once instead of once for each pod.
- Each pod still downloads and unpacks everything it needs. At 145 MB/s, a system of 13 GB takes about 1.5 minutes.
- A single pod is mostly limited by its memory. Linux counts files that are not on disk yet as memory of the pod, and slows the pod down when they become too many for its limit. Measured with 10 GB unpacked, 4.7 GB compressed, twice each:

| Memory limit | Time      | Compressed   |
| ------------ | --------- | ------------ |
| 2 GiB        | 70 s      | 67 MB/s      |
| 4 GiB        | 37 to 58 s | 80 to 125 MB/s |
| 8 GiB        | 31 to 32 s | 150 MB/s     |

Builder pods start with 2 GiB. They get more when a build needs it, but this does not count the file cache, so downloads never lead to more. The pods in the first table had 4 GiB. With enough memory, unpacking is what takes the time: without the network it was only about a tenth faster, and neither more downloads at once nor a volume instead of the container's file system made a clear difference.

#### What else was considered

- **A volume with a Nix store for all pods:** only one Nix may write to a store at a time. Trusted builds and pull requests would also need separate volumes, and not every cluster has volumes that several nodes can use.
- **Keeping packages on the nodes:** uses their disks, and helps only when a pod comes to the same node again.
- **Downloading ahead, once the plan is known:** only helps the first build, and can be added later.

### Starting from old data

A new cluster can start with the database and the bucket of an old one. Everything else is in git and in the admin's secrets, so nothing that lasts is only in the cluster. The two do not have to be from the same moment.

Before the server connects for anything else, and before it changes the database's schema, it checks that not just one of them is empty. If the database is empty and the bucket has files, it does not start. A new database would otherwise be filled before the old one is restored.

Each time a replica starts to lead, it compares both once. It plans no builds and runs no clean-up before that is done, because both trust the database. `storage_check.rs` in `cache` does it:

- It reads what the database counts on first, and then lists the files, so a file that is written meanwhile does not seem to be missing. Chunks are compared in 256 parts by the start of their id, 16 at a time.
- A path whose NAR has a missing chunk leaves the cache, with every path that needs it. The chunk's row goes too, so the next upload of the same contents writes a new file.
- The current builds of branches and open pull requests start again if they need such a path, and so does every build that has not ended. Their flakes are evaluated again, since that also uploads the sources and `.drv` files that are missing.
- All of this is one transaction. If it is interrupted, the next check finds the same again.
- Paths that people or machines pushed may exist nowhere else, so the log names each one that is lost.
- Files that the database does not know are added to it as uploads that never finished, dated so that clean-up deletes them when they are a week old.
- If the bucket has none of the chunks that the database counts on, it is probably another one. Then nothing is changed, and the replica does not lead until that is fixed. Otherwise a wrong setting would empty the caches, and delete the files of someone else.

The bucket alone is not enough. Only the database knows which chunks a NAR consists of and which path it belongs to.

### A second bucket

Planned for after the first version: an optional second bucket, for storage that has no backup of its own. It belongs on other storage than the first one. With one bucket, nothing changes.

- **Writing:** a file goes to the first bucket, and nothing waits for the second. The database remembers in the same transaction what is still to be copied, and the leading server copies it right after. If the second bucket is out of reach, builds go on and the copies follow later.
- **Reading:** from the first bucket. A file that is missing there comes from the second one, and is put back.
- **Starting with an empty first bucket:** the check at the start counts a file as lost only if both buckets lack it. The leading server fills the first bucket from the second. Meanwhile the caches are served and builds run.
- **Lost in both:** the same as with one bucket.
- **Wrong bucket:** a first bucket that has files, but none that the database counts on, is still refused. The same goes for the second one. An empty database does not start if either bucket has files.
- **Deleting:** what clean-up deletes from the first bucket stays in the second for a number of days that the admin sets. That has to be at least as long as the oldest database backup is kept, so that every backup still has its files. Files in the second bucket that the database does not know go after the same time.
- **Turning it on later:** everything that the first bucket has is copied once.
- **Metrics:** how many files are still to be copied, and for how long the oldest one has waited.

If the first bucket is lost, files that were not copied yet are lost with it. The database needs its own backup, because neither bucket can be read without it.

### Comparing revisions

Planned for after the first version: showing what changed between two builds or two pushes of a name, and posting it on a pull request. A pull request is compared with the commit it branched from, or with the newest build of its target branch if that commit was never built. The comparison includes packages added, removed and updated, the change in total size, and which dependency caused a rebuild.

The first version stores what this needs, because it cannot be recovered later:

- The size and references of every path an output needs, also those that come from an upstream cache. The server reads them once the output is available.
- The dependency graph of every build.
- Both stay for as long as the build or push is kept, even after clean-up has deleted the files. An old revision can then still be compared, but not downloaded.

Comparing the contents of files needs the files themselves, so it only works for results that are still in the cache.

### No cache on each node

Measured in December 2026 on a small Talos cluster, in an empty pod on another node than the cache:

| Test                                 | Result |
| ------------------------------------ | ------ |
| One 682 MB download                  | 0.7 s  |
| Seven downloads, 3.3 GB              | 3.6 s  |
| Unpacking those to disk              | 3.8 s  |
| Normal Nix fetch, 339 paths, 4.4 GiB | 6.4 s  |

A 37 GB system would take about a minute at that speed. That is an estimate. The files may also have been in memory on the cache's side, and slower clusters will differ. A newer measurement, with several pods at once, is under [packages from upstream caches](#packages-from-upstream-caches).

## Kubernetes resources

Namespaced, and only read from Nixsmith's own namespace. The API group is `nixsmith.dev`, starting at version `v1alpha1`.

**GitHost**

| Field                  | Meaning                                                                                                                                                                                 |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `type`                 | `github`, `forgejo` or `gitea`                                                                                                                                                          |
| `url`                  | Address of the git host                                                                                                                                                                 |
| `credentialsSecretRef` | GitHub: `app-id` and `private-key` of an app with read access to "Contents" and "Pull requests" and write access to "Commit statuses" and "Webhooks". Without pull requests, access to them is not needed. Others: a `token` with the scope `write:repository`, whose user is admin of the repos |
| `webhookRotation`      | A number, raised to give every webhook a new secret                                                                                                                                     |

**Cache**

| Field                                   | Default          | Meaning                                    |
| --------------------------------------- | ---------------- | ------------------------------------------ |
| `public`                                | `false`          | Readable without a password                |
| `readersSecretRef`                      | none             | Passwords for a private cache, one per key |
| `pushersSecretRef`                      | none             | Push tokens for machines, one per key      |
| `signingKeySecretRef`                   | required         | Keys `trusted` and `untrusted`             |
| `upstreams[]`                           | cache.nixos.org  | `url` and `publicKeys`                     |
| `retention.maxAge`, `retention.maxSize` | none             | Clean-up limits                            |

**Repository**

| Field                                     | Default                   | Meaning                                        |
| ----------------------------------------- | ------------------------- | ---------------------------------------------- |
| `gitHostRef`, `owner`, `name`, `cacheRef` | required                  |                                                |
| `builderPolicyRef`                        | `default`                 | Which BuilderPolicy to use                     |
| `branches`                                | the repo's default branch | Names, with `*` allowed                        |
| `pullRequests.enabled`                    | `true`                    |                                                |
| `pullRequests.authors`                    | `team`                    | Or `anyone`                                    |
| `pullRequests.extraAuthors`               | none                      |                                                |
| `pullRequests.forks`                      | `false`                   |                                                |
| `publicRead`                              | `false`                   | Visible without login                          |
| `outputs`                                 | the four kinds above      | Which kinds to build                           |
| `systems`                                 | all the policy offers     |                                                |
| `acceptFlakeConfig`                       | `false`                   | Whether evaluations use caches and a few other settings from the flake's `nixConfig` |
| `inputCredentialsSecretRef`               | none                      | `access-tokens` and `netrc`, as Nix reads them |
| `maxPods`                                 | none                      | Limit for this repo                            |

**BuilderPolicy**

| Field                                      | Default                     | Meaning                                                    |
| ------------------------------------------ | --------------------------- | ---------------------------------------------------------- |
| `systems`                                  | `x86_64-linux`              |                                                            |
| `features`                                 | `benchmark`, `big-parallel` | Nix system features the pods offer                         |
| `privileged`                               | `false`                     | Never applies to untrusted builds                          |
| `seccompProfile`                           | the bundled one             | A `Localhost` path, or `Unconfined`                        |
| `builder.resources`, `builder.timeout`     | set in the chart            |                                                            |
| `builder.maxMemory`                        | set in the chart            | How far the memory of a pod can grow. Has to fit on a node |
| `evaluator.resources`, `evaluator.timeout` | set in the chart            |                                                            |
| `bigDerivations`                           | none                        | Names that get their own pod, with or without a version    |
| `nodeSelector`, `tolerations`              | none                        |                                                            |

The rest is server configuration, set through the chart: the public address, database, S3, OIDC issuer, client and group, the webhook key, the limit on all pods, log size, how long logs and builds are kept, and extra addresses that pods may reach.

Repository reports conditions, each with a reason and a message:

| Condition        | Meaning                                                                                                    |
| ---------------- | ---------------------------------------------------------------------------------------------------------- |
| `Accepted`       | Everything it refers to exists, and no older Repository builds the same repo. Only accepted ones are built |
| `SourcesExposed` | A warning: the repo is private in Nixsmith, but its cache is public                                        |
| `InputsReady`    | The credentials for private inputs exist, or none are needed. Otherwise trusted evaluations wait           |
| `Connected`      | Nixsmith can reach the repo on the git host                                                                |
| `WebhookReady`   | The webhook works                                                                                          |
| `StatusesSent`   | The git host accepted the last status. Missing until there is one                                          |

Cache has one condition, `Ready`. When false, it names the secret or key that is missing or wrong, and the cache is not served.

Kubernetes itself refuses invalid fields when a resource is applied. The definitions in `deploy/chart/crds` are generated from the types in `k8s`, and a test fails if they are outdated.

Changes take effect without a restart. Builds are only planned and started with settings that are saved in the database. Until that worked, they wait. Removing a Repository or Cache deletes no data: its row becomes inactive, and active again with its history if it returns, also under another resource name. Clean-up decides when inactive data goes.

Deleting a Repository removes its webhook. If the host stays unreachable, deletion goes through after a day and the leftover webhook is logged.

### Which pull requests are built

With the defaults, a pull request is built only if both hold:

- its author is on the team, meaning they have write access to the repo on the git host, or are listed in `extraAuthors`,
- its branch is in the same repo, not in a fork.

An admin can loosen each rule separately. `authors: team` with `forks: true` builds team members' forks but nobody else's. Builds from forks are always untrusted, whoever the author is.

`extraAuthors` is for bots such as Renovate, whose access the git host may not report as write.

The check runs before anything is evaluated, and again for every new commit. While a commit is built, the check is repeated when a setting changes and every ten minutes. If the pull request is not allowed any more, its build and pods stop, unless a branch needs them too. Finished builds stay as they are. If the git host cannot answer, nothing new is built, running builds go on, and the check is retried. The web UI shows pull requests that were not built, with the reason.

- An event only says which pull request to look at. The server asks the git host for its state, because events can arrive late or in another order.
- A pull request counts as one from the repo itself only if its branch is in the same repo and its ref is a branch. On Forgejo and Gitea, everyone who can read a repo can push to `refs/for/<branch>` there, which opens a pull request that claims to come from the repo. That counts as a fork.
- A commit that was allowed is not checked again. If the settings become stricter, unfinished builds that they no longer allow are stopped.
- A pull request that is refused gets a build in its own untrusted area, which says why. It never stands in the way of a trusted build of the same commit.
- With `enabled: false`, open pull requests are treated as if they were closed.

Builds that someone starts by hand are trusted. Git hosts also find commits that only exist in a fork, so a commit has to be on the default branch or be the newest one of another branch.

## Installing

`nix/images` builds one image each for the server, the builder and the evaluator, and `deploy/chart` is the Helm chart. Both have the version of the workspace. `values.yaml` explains every setting.

The chart is based on bjw-s's `common` library chart. Everything about the server's pod, service, routes and service account is a value of that library, with Nixsmith's defaults. The chart turns its own settings into environment variables of the server, and has templates only for what is in the namespace of the builds and for access to the Kubernetes API. The library is in the repo as an archive in `deploy/chart/charts`, so that a build needs no network. Renovate updates it.

The chart needs Kubernetes 1.36, where user namespaces for pods are stable.

- Secrets are never values of the chart. It only takes the names of existing ones: the database's address, S3 keys, the webhook key and the OIDC client.
- In its own namespace the server may read the resources, write their status, and read secrets. In the namespace for builds it may manage pods, resize them and create secrets, but not read them. It has no rights in the whole cluster.
- `/healthz` says that the server runs, and `/readyz` that it knows the caches and reaches the database. Before it knows them, every cache would seem to be missing.
- Asked to stop, the server first gives up leading, so another replica takes over at once. Open requests have 20 seconds to end.
- The seccomp profile in `deploy/seccomp/builder.json` has to be on every node, in the kubelet's seccomp folder. A pod cannot use a profile that is not there, and the chart does not put it there, since that takes access to the nodes' files.
- Helm installs the resource definitions, but never updates them. After an upgrade, those in the chart's `crds` folder have to be applied. Flux can do that itself.

A GitHub release publishes the images to `ghcr.io/krezh` and the chart to `oci://ghcr.io/krezh/charts/nixsmith`, for x86_64 only. `nix/publish` has a program for each image and one for the chart, and its check publishes to a registry of its own. The images are built once and then pushed by a job each. The chart goes last, so there is never one without its images. release-please keeps the version in `Cargo.toml`, `Cargo.lock` and `Chart.yaml` the same.

Network policies let the pods that build reach the server, DNS and the internet, but no private addresses. The admin can add addresses for trusted code, for which pods have the label `nixsmith.dev/trust`.

## Builder pods

```yaml
hostUsers: false
automountServiceAccountToken: false
enableServiceLinks: false
securityContext:
  procMount: Unmasked
  seccompProfile:
    type: Localhost # deploy/seccomp/builder.json, or Unconfined. containerd only reads OCI fields, so no archMap
```

Nix runs with `sandbox = true` and `sandbox-fallback = false`. Tested on Talos with `Unconfined`, and with the custom profile in the end-to-end tests, which run k3s with containerd.

- Pods have CPU, memory and disk limits, a low priority class, and spread over nodes. The low priority protects services like etcd. The limits come from the policy, or else from the server's settings `BUILDER_LIMITS` and `EVALUATOR_LIMITS`. The class is in `POD_PRIORITY_CLASS`, and the chart creates it.
- `privileged` only ever applies to trusted code.
- The namespace of these pods enforces the Pod Security Standard `baseline`. It allows `procMount: Unmasked` in pods with `hostUsers: false`. A policy with `privileged` or the profile `Unconfined` needs the level `privileged`. The server runs under `restricted`.
- Evaluator pods use the same settings when import from derivation is allowed.
- The pod's job is in a secret that belongs to the pod, so both are deleted together. It holds the token, what to do, and the keys and addresses of the caches.

`engine` talks to the pod's Nix daemon directly, over its own protocol, and builds one derivation per connection with `BuildDerivation`. Hydra works this way too. The request holds the recipe and the paths of its inputs, so the pod needs neither other `.drv` files nor any in its store.

- Tested with Nix 2.36.1: live logs, failures with exit code, wrong hashes of fixed outputs, missing inputs, timeouts, and cancelling by closing the connection.
- The daemon believes the output paths in such a request. That is safe because the server has checked them.
- It accepts them only from a trusted user. `nix-daemon --stdio` trusts whoever started it, which is the builder program. Builds cannot reach it.

The builder works through its step like this:

- It asks the server what is left to build, gets the `.drv` files, and starts whatever has all its inputs.
- It uses at most one processor core for every 2 GiB of memory that the pod can get.
- Twice a second it looks at how much memory its cgroup uses, without the file cache, which fills up in every pod. The kernel only announces that a cgroup reached a limit, which is too late, and a pod may not set a lower limit for itself. From three quarters of the limit on, it asks the server for more. The server raises the limit of the running pod with Kubernetes' `resize` subresource. This is stable since Kubernetes 1.35. If the node has no room for twice the memory, Kubernetes puts the request on hold. The next request, three seconds later, is then for half of the extra memory, and so on down to 128 MiB. Once the pod has grown, it can ask for twice as much again. If nothing fits, or a build grows too fast, the pod may still run out of memory, and a new one with more takes over.
- A limit is never lowered while a build runs. Small builds reserve little: by default, 2 GiB of the 8 GiB that they may use. When a limit grows, the old one is what the pod reserves from then on.
- The limit is higher than what a small build needs because of downloads. Linux counts files that are not on disk yet as memory of the pod, and slows the pod down when they become too many for its limit. Measured in January 2027 with packages of 10 GB, a download took 70 s with a limit of 2 GiB and 31 s with 8 GiB. The file cache does not count for asking for more, so this has to be enough from the start.
- One derivation runs for every four of these cores, up to eight at once. A derivation that starts alone is told to use all cores, and otherwise its share.
- Inputs come from the caches. If one is missing, that is not the fault of the build, so the pod stops and another one tries.
- Outputs are uploaded before the derivation is reported as succeeded, and the server checks that they are there. They are always uploaded, even if an upstream cache got them in the meantime.
- If a derivation fails, what needs it is not built and the rest goes on. The reason has the last lines of its log.

### Worker endpoints

All under `/worker/v1`, with the attempt's token.

| Endpoint                                        | Does                                                                                                                                                             |
| ----------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `POST /events`                                  | A numbered list from an evaluator: `warned`, `output_found`, `output_failed`, `output_skipped`, `finished`. Answers 401 once the attempt has ended, and the pod then stops |
| `POST /step/events`                             | The same from a builder: `started`, `succeeded`, `failed`, `finished`                                                                                            |
| `POST /step/memory`                             | How much memory a builder has, and whether it needs more                                                                                                         |
| `GET /step`, `GET /step/recipes`                | What a builder has to build with the paths it needs, and a stream of the `.drv` files                                                                            |
| `PUT /upload/nar`, `PUT /upload/paths/{path}`   | The two steps of an upload, as described under Cache                                                                                                             |
| `/cache/…`                                      | Binary cache with what this attempt may read                                                                                                                     |
| `POST /paths/missing`                           | Which of these paths no cache has                                                                                                                                |
| `POST /derivations/missing`, `PUT /derivations` | Which derivations the server does not know, and a stream of their `.drv` files. Evaluators only                                                                  |
| `PUT /derivations/files`                        | The `.drv` files that builders need, in the same kind of stream. Evaluators only                                                                                 |
| `GET /needed`                                   | Which `.drv` files and sources this build still needs. Evaluators only                                                                                           |
| `/git/repo.git/…`                               | Reads the one repo, evaluators only. Nothing can be pushed                                                                                                       |

No address contains a cache or scope: the token alone decides, so a pod cannot even name another one. Nix sends the token as a netrc password.

Events are sent at least every 30 seconds, if needed as an empty list. An event number that was already stored is ignored, and one that leaves a gap is refused.

## Security

The main risk is code from strangers in pull requests. Trusted builds are assumed not to attack the server, but they are still kept inside their limits.

|                                                   | Untrusted pod                  | Trusted pod                        |
| ------------------------------------------------- | ------------------------------ | ---------------------------------- |
| Internet                                          | Yes                            | Yes                                |
| Cluster network, node addresses, metadata service | No                             | Only addresses the admin added     |
| Kubernetes API                                    | No                             | No                                 |
| Nixsmith server                                   | Worker endpoints, own job only | The same                           |
| Git credentials, signing keys                     | Never                          | Never                              |
| Private input credentials                         | Never                          | Evaluator only, if set on the repo |
| Read the cache's trusted results                  | Only if the cache is public    | Yes, own cache only                |
| Read other pull requests' untrusted results       | Never                          | Never                              |
| Write                                             | Its own pull request's area    | Its own cache                      |
| Import from derivation                            | No                             | Yes                                |
| Privileged                                        | Never                          | If the policy says so              |

- Normal builds have no network, because of Nix's sandbox. Fixed-output builds use the pod's network, so the network policy is what limits them.
- Some network plugins apply a policy only a moment after a pod has started, such as the one in k3s, and others ignore policies. So an untrusted pod does nothing with the pull request's code until it can no longer reach the Kubernetes API. If that is still possible after a minute, the build fails and says that the cluster does not isolate it. An API that is down at that moment looks the same as one that is out of reach.
- The network plugin decides whether a policy also covers the pod's own node. The one in k3s always lets pods reach the NodePort range there, whatever the policy says.
- By default, only pull requests by team members from branches in the same repo are built, so no untrusted code runs until an admin allows forks.
- A pull request is trusted only if its branch is in the same repo. The policy always comes from the Repository resource, never from the pull request.
- Each attempt has its own random token, valid until the attempt ends. Only its hash is stored in the database.
- One pod serves one step, so builds with different trust never share a daemon.
- Logs are shown as text only, never as HTML.

Untrusted pull requests share nothing with each other, so a hostile one cannot plant a false result that another one uses. The cost is some repeated work.

## API and login

| Endpoint                                                           | Does                                                                                                    |
| ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| `GET /api/v1/repos`                                                | Repos the user may see, each with its newest builds: state and duration                                 |
| `GET /api/v1/caches`                                               | Caches the user may see: address, public keys, size, limits, problems, and the newest push of each name |
| `GET /api/v1/builds`                                               | List, filtered by repo, branch, pull request and state, in pages                                        |
| `POST /api/v1/builds`                                              | Start a build of a branch or commit                                                                     |
| `GET /api/v1/builds/{id}`                                          | Build with outputs, steps and errors. A running output has its progress, last steps, pods and memory    |
| `POST /api/v1/builds/{id}/cancel`, `…/retry`                       |                                                                                                         |
| `GET /api/v1/builds/{id}/derivations`                              | What had to be built, with state and duration. `?output=` limits it to what one output needs            |
| `/events` after `repos`, `builds`, `builds/{id}` or `…/derivations` | The same answer now and again after each change, as server-sent events with the name `page`            |
| `GET /api/v1/builds/{id}/logs/{derivation}`                        | Whole log, live with `?follow=true`, or its end with `?last=12`. `evaluation` is the evaluator's log    |
| `GET /api/v1/builds/{id}/logs/events`                              | The logs of everything that runs in a build, live in one connection, with the last lines before         |
| `POST /api/v1/caches/{name}/pushes`, `POST …/pushes/{id}/complete` | Start a push with its paths and optional name, answers with the paths still missing. Then complete it   |
| `DELETE /api/v1/caches/{name}/names/{push name}`                   | Forget a name                                                                                           |
| `GET /api/v1/me`                                                   | Who is logged in, and whether they may act                                                              |
| `/auth/login`, `/auth/callback`, `/auth/logout`, `/auth/cli`       | Login                                                                                                   |
| `/webhooks/<git host>/<repo id>`                                   | Events from git hosts                                                                                   |
| `/cache/<name>/…`                                                  | Binary cache                                                                                            |
| Everything else                                                    | The web UI                                                                                              |

The web UI is in `crates/web`.

- It runs completely in the browser and only uses the API. Trunk builds it, and the server sends the files from the directory in `WEB_DIR`. Without that, there is only the API.
- Nothing comes from other sites. The fonts are part of the files.
- Pages stay up to date through one connection for each thing they show, at most three. Browsers allow six to one server over HTTP/1.1, for all tabs together, so a page that nobody sees closes its connections and reads everything again when it is shown. Over HTTP/2 there is no such limit.
- Its tests use a real browser, and a server with made-up answers in the API's own types. `cargo run -p nixsmith-web --example preview` shows the same content on `localhost:8090`.

A followed log is sent as server-sent events: `lines` with the text and whether a new log starts, and `end`. If a pod is lost, the log of the next one follows. Each event has an id, so that a browser that was disconnected gets only what it missed. `…/logs/events` sends `lines` with the name of the log as well, and starts each log with at most its last 200 lines, because the build page only shows the ends. The server closes these connections after 15 minutes. The browser connects again, and the server checks again what the user may see.

Database triggers announce changes with `NOTIFY`, and every replica passes them on to its open pages. So the database connection has to be direct, or through a pooler in session mode.

Someone can start a build of any branch or commit. If pushes to the branch are built anyway, it is the same as a push. But a branch that got another push in the last minute, or while the git host was asked, stays where it is, since the answer may be older than the push. Then, and for other branches, the build belongs to no branch. A build that was started by hand is not cancelled when its branch moves on.

Metrics and health checks are on a port of their own, `MONITORING_ADDRESS`, that is in no service. [Monitoring](monitoring.md) lists the metrics.

- They are read from the database when Prometheus asks, so every replica reports the same, and a restart loses nothing.
- Triggers count what ended in `build_times` and `ended_pods`, because clean-up deletes old builds. They do so at the end of the transaction and one after another, so that counting cannot cause a deadlock.

- Login goes through OIDC. The web UI uses a session cookie. Requests that change something also need a matching origin.
- `/auth/login?to=/builds/5` goes on to that page afterwards, but never to another site. If something goes wrong, the browser ends up at `/login?problem=` with `expired`, `refused`, `unavailable` or `not-set-up`.
- What the server has to remember during a login is in a cookie for 15 minutes, so any replica can finish it. Only the browser that started a login can finish it. The cookie is signed with a key that follows from the webhook key, and with HTTPS, other sites on the same domain cannot set it.
- The provider's addresses and keys are read again for every login, so a changed key causes no trouble, and the server also starts while the provider is down.
- The groups come from the ID token, or from the provider's user info if the token does not have them. The scopes are `openid`, `profile`, and `groups` if the provider knows it. The claim and the scopes can be changed.
- For the CLI, the browser opens `/auth/cli` with a port, a state and the SHA-256 of a secret. After the login, the server sends the browser to that port on the user's own machine with a one-time code. The CLI swaps the code and its secret for a session token, within a minute. It never sees the OIDC client's secret.
- Logging out ends the session on this server, not the one at the provider.
- Sessions end after 12 hours. Group membership is read at login, so removing someone takes effect after that time at the latest.
- Without login, only repos with `publicRead` are visible. Others answer "not found", so their names do not leak.
- Members of one OIDC group, set in the server's configuration, may start, cancel and retry builds, and push to caches. Everyone else who logs in can only look. If no group is set, nobody can. The server checks this on every request, not only in the web UI.

## Command line program

`nixsmith` uses the same API as the web UI, and the same words. It runs wherever Nix runs, and works with Nix and Lix.

| Command                             | What it does                                                                  |
| ----------------------------------- | ----------------------------------------------------------------------------- |
| `login <server>`, `logout`          | Log in through the browser, and end the session                               |
| `repos`, `caches`, `builds`         | Lists. Builds can be filtered like in the web UI                              |
| `show <build>`                      | A build with its outputs, those that failed last                              |
| `log <build> [output]`              | A log, by default of what failed first. `--follow` prints new lines           |
| `start <repo> [branch or commit]`   | Starts a build, by default of the default branch                              |
| `cancel <build>`, `retry <build>`   | Stops a build, or tries again what failed                                     |
| `push <cache> <path or output>…`    | See [Pushing from a client](#pushing-from-a-client)                           |

- `--json` prints what the API answers. Everything that is not the result goes to stderr.
- `--wait` follows a build to its end. The exit code is then 1 if it did not succeed. Other problems give 2.
- The session is in `~/.local/state/nixsmith/session.json`, which only the user can read. `NIXSMITH_TOKEN` comes before it, for push tokens. A saved session is never sent to another server.
- In a terminal, logs and titles are printed without control characters, since anyone who can open a pull request may choose them.

## Where to find what

| Part                                    | Where                      |
| --------------------------------------- | -------------------------- |
| PostgreSQL schema                       | `store`                    |
| Kubernetes resources                    | `k8s`, `server`            |
| Webhooks, pushes, pull requests, checks | `forge`, `api`, `server`   |
| Built-in cache, signing, clean-up       | `cache`, `store`, `api`    |
| Pod credentials                         | `api`, `worker`, `k8s`     |
| Evaluation                              | `eval`, `evaluator`        |
| Scheduler, shared builds                | `scheduler`, `server`      |
| Builds in pods                          | `engine`, `builder`, `k8s` |
| API, logs, login                        | `api`, `login`             |
| Web UI                                  | `web`                      |
| CLI                                     | `cli`, `client`, `api`     |
| Metrics                                 | `server`                   |
| Images and Helm chart                   | `nix/`, `deploy/chart`     |
| Test cluster and end-to-end tests       | `tests/e2e`                |
| CI and releases                         | `.github/workflows`        |
| Documentation                           | `docs/`                    |

## Not in the first version

aarch64, the config file in each repo, pushing to an external cache, notifications, comparing revisions, a second bucket, and content-addressed derivations.
