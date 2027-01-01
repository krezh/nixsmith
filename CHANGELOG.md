# Changelog

## [0.3.1](https://github.com/krezh/nixsmith/compare/0.3.0...0.3.1) (2027-01-01)


### Bug Fixes

* **cargo:** update rust crate async-compression (0.4.58 ➔ 0.4.59) ([#20](https://github.com/krezh/nixsmith/issues/20)) ([40bc974](https://github.com/krezh/nixsmith/commit/40bc974d812b53e6cb878935d5f970dac9f62b44))
* **metrics:** count zero for durations that no build was fast enough for ([fa9e504](https://github.com/krezh/nixsmith/commit/fa9e504d7ea2965dba951e6dd82e415b70a3e3e6))

## [0.3.0](https://github.com/krezh/nixsmith/compare/0.2.0...0.3.0) (2027-01-01)


### ⚠ BREAKING CHANGES

* **eval:** Outputs that are not packages now fail instead of being ignored. acceptFlakeConfig only uses caches, their keys, experimental features and allow-import-from-derivation from the nixConfig of a flake.

### Features

* **eval:** evaluate with evix and cache flake inputs ([7209a2e](https://github.com/krezh/nixsmith/commit/7209a2eebc3e0902e675a02506d0ae47272b4a01))


### Bug Fixes

* **cargo:** update rust crate thiserror (2.0.28 ➔ 2.0.29) ([#14](https://github.com/krezh/nixsmith/issues/14)) ([cb0ba66](https://github.com/krezh/nixsmith/commit/cb0ba664cac59fe397e1d4cbec41519b10090adc))
* **cargo:** update rust crate thiserror (2.0.29 ➔ 2.0.30) ([#17](https://github.com/krezh/nixsmith/issues/17)) ([6998e28](https://github.com/krezh/nixsmith/commit/6998e28aa1a86f10b6cf8788ccd313519070f861))


### Documentation

* keep AGENTS.md to what applies to everyone ([b300106](https://github.com/krezh/nixsmith/commit/b300106d8369be94c9b971ec92a9fc5cef321b28))


### Miscellaneous Chores

* **nix:** lock file maintenance flake.lock ([#16](https://github.com/krezh/nixsmith/issues/16)) ([bc61913](https://github.com/krezh/nixsmith/commit/bc61913b1f2d0323ee68d9037fa0ebac48a0999e))
* **nix:** lock file maintenance flake.lock ([#18](https://github.com/krezh/nixsmith/issues/18)) ([59e30f1](https://github.com/krezh/nixsmith/commit/59e30f12e33da322909efde2b2b92011dfd57472))


### Continuous Integration

* keep the vendored bindings' version and finish renaming the input ([f23bc1c](https://github.com/krezh/nixsmith/commit/f23bc1cd0df93e90b4ecb3f3e742c661c8ff0826))
* leave the version of the vendored bindings alone in releases ([2c6664d](https://github.com/krezh/nixsmith/commit/2c6664d359ac7897aac569005a9dd9bec699319a))

## [0.2.0](https://github.com/krezh/nixsmith/compare/0.1.0...0.2.0) (2026-12-31)


### ⚠ BREAKING CHANGES

* **forge:** manage a webhook in each GitHub repo

### Features

* **forge:** manage a webhook in each GitHub repo ([43d1086](https://github.com/krezh/nixsmith/commit/43d1086d55eb14e114d53d0a2aadf8b8aedb0b5d))
* **k8s:** accept the nixConfig of a flake with acceptFlakeConfig ([43d1086](https://github.com/krezh/nixsmith/commit/43d1086d55eb14e114d53d0a2aadf8b8aedb0b5d))


### Bug Fixes

* **store:** keep no query open while waiting to lead ([43d1086](https://github.com/krezh/nixsmith/commit/43d1086d55eb14e114d53d0a2aadf8b8aedb0b5d))


### Continuous Integration

* split the test and release workflows into one job per part ([e08d3fb](https://github.com/krezh/nixsmith/commit/e08d3fb7f196486ebb50317fa8ebaca8eead58e2))

## 0.1.0 (2026-12-31)


### Features

* **chart:** build on bjw-s's common library ([7482fba](https://github.com/krezh/nixsmith/commit/7482fba9fa37a69ae109851a84d054fe35e0600a))
* initial commit ([e8921e7](https://github.com/krezh/nixsmith/commit/e8921e7fbe44c8fd915428a6dcbb3517050d073d))


### Bug Fixes

* **cargo:** update rust crate async-compression (0.4.55 ➔ 0.4.57) ([#1](https://github.com/krezh/nixsmith/issues/1)) ([d5dcff2](https://github.com/krezh/nixsmith/commit/d5dcff234314e29dac0ab998b729780305dd1188))
* **cargo:** update rust crate async-compression (0.4.57 ➔ 0.4.58) ([#12](https://github.com/krezh/nixsmith/issues/12)) ([69b21e1](https://github.com/krezh/nixsmith/commit/69b21e17afddde612de6a1021b18bceac4878a94))
* **cargo:** update rust crate hyper-util (0.1.22 ➔ 0.1.23) ([#2](https://github.com/krezh/nixsmith/issues/2)) ([009f98f](https://github.com/krezh/nixsmith/commit/009f98ff18c59386e2aca0a065fd5a0d37f928b5))
* **cargo:** update rust crate openidconnect (4.1.0 ➔ 4.1.1) ([#3](https://github.com/krezh/nixsmith/issues/3)) ([fb54eed](https://github.com/krezh/nixsmith/commit/fb54eedb1487c41dd30b44bd8bb790b8854227a7))
* **cargo:** update rust crate reqwest (0.13.5 ➔ 0.13.6) ([#4](https://github.com/krezh/nixsmith/issues/4)) ([0c3529e](https://github.com/krezh/nixsmith/commit/0c3529e54c08c6044923853362669d32bcf68534))
* **cargo:** update rust crate serde_json (1.0.157 ➔ 1.0.158) ([#5](https://github.com/krezh/nixsmith/issues/5)) ([a03487e](https://github.com/krezh/nixsmith/commit/a03487e2188803e601b3173367028c1bc5f795ef))
* **cargo:** update rust crate thiserror (2.0.24 ➔ 2.0.27) ([#6](https://github.com/krezh/nixsmith/issues/6)) ([cfe4db6](https://github.com/krezh/nixsmith/commit/cfe4db651c26266eb698db7b1b0feda9112df9b7))
* **cargo:** update rust crate thiserror (2.0.27 ➔ 2.0.28) ([#10](https://github.com/krezh/nixsmith/issues/10)) ([f57224a](https://github.com/krezh/nixsmith/commit/f57224afa7175c663fe536d38261327aa8561dd0))
* **cargo:** update rust crate tokio (1.55.0 ➔ 1.55.1) ([#7](https://github.com/krezh/nixsmith/issues/7)) ([3728918](https://github.com/krezh/nixsmith/commit/37289184a3a07e54804a60701e7b70fd92cf5ee2))
* **cargo:** update rust crate uuid (1.30.0 ➔ 1.30.1) ([#11](https://github.com/krezh/nixsmith/issues/11)) ([e9adbdd](https://github.com/krezh/nixsmith/commit/e9adbddcacf25afaecd0224076fb6f1c15236ffa))
* **server:** keep checking the files in S3 while the controller is busy ([f4b0893](https://github.com/krezh/nixsmith/commit/f4b08936679f0e138c6c177a0e70c330d192f52e))


### Tests

* **e2e:** give slow machines more time ([5be623a](https://github.com/krezh/nixsmith/commit/5be623a9d42661c79d146ad58ae70c38a6372789))
* **e2e:** wait without time limits ([4c92c11](https://github.com/krezh/nixsmith/commit/4c92c110292f6111d1b899a72b20fba17a0222ae))
* **web:** wait for the log before the next click ([a59a407](https://github.com/krezh/nixsmith/commit/a59a407041f101c139b036e2c1c8b39131a749af))


### Continuous Integration

* give the PostgreSQL 18 tests their own job ([9a65938](https://github.com/krezh/nixsmith/commit/9a659385f2b44659612389dda7668201cb570db3))
