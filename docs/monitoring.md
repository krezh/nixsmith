# Monitoring

Each server has a second port, 8081, for metrics and health checks. It is in no service, so it is not reachable from outside the cluster. The network policy also keeps builds away from it.

| Address    | Answers                                                              |
| ---------- | -------------------------------------------------------------------- |
| `/healthz` | 200 while the server runs                                            |
| `/readyz`  | 200 once it knows the caches, and while the database answers         |
| `/metrics` | Metrics for Prometheus, or 503 while the database does not answer    |

With the Prometheus Operator, turn on `podMonitor.server.enabled` in the chart. Otherwise let Prometheus read port 8081 of the pods with the label `app.kubernetes.io/name: nixsmith`.

## Metrics

| Metric                            | Labels          | Meaning                                                                       |
| --------------------------------- | --------------- | ----------------------------------------------------------------------------- |
| `nixsmith_builds`                 | `state`         | Builds that are `queued`, `evaluating` or `building`                          |
| `nixsmith_steps`                  | `state`         | Parts of builds that are `waiting` for others, `ready` for a pod or `running` |
| `nixsmith_pods`                   | `kind`          | Pods for an `evaluation` or a `build`                                         |
| `nixsmith_pods_limit`             |                 | `workers.maxPods`                                                             |
| `nixsmith_ended_pods_total`       | `kind`, `state` | Pods that `finished`, were `lost` or `cancelled`                              |
| `nixsmith_build_duration_seconds` | `repo`, `state` | Histogram of builds that ended, with the time they waited                     |
| `nixsmith_cache_size_bytes`       | `cache`         | Compressed results in each cache                                              |
| `nixsmith_leader`                 |                 | 1 for the server that runs the builds                                         |
| `nixsmith_build_info`             | `version`       | Always 1                                                                      |

- All except the last two come from the database, so every server reports the same numbers. With several servers, use `max` and not `sum`.
- Results that several caches share count in each of them. So together the caches can be larger than the bucket.
- The counters go on after a restart, and also count builds that clean-up has removed.

## Useful queries

```promql
# Steps that wait for a pod
max(nixsmith_steps{state="ready"})

# Failed builds per repo in the last day
max by (repo) (increase(nixsmith_build_duration_seconds_count{state="failed"}[1d]))

# Average time of successful builds
max by (repo) (rate(nixsmith_build_duration_seconds_sum{state="succeeded"}[1d]))
  / max by (repo) (rate(nixsmith_build_duration_seconds_count{state="succeeded"}[1d]))
```

## Alerts

```yaml
groups:
  - name: nixsmith
    rules:
      - alert: NixsmithRunsNoBuilds
        expr: (sum(nixsmith_leader) or vector(0)) != 1
        for: 5m
      - alert: NixsmithBuildsWait
        expr: max(nixsmith_steps{state="ready"}) > 0 and max(nixsmith_pods{kind="build"}) == 0
        for: 20m
      - alert: NixsmithLosesPods
        expr: max(increase(nixsmith_ended_pods_total{state="lost"}[1h])) > 5
```
