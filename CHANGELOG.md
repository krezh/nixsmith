# Changelog

## [0.3.3](https://github.com/krezh/nixsmith/compare/0.3.2...0.3.3) (2027-01-02)


### Features

* **cache:** download packages of upstream caches once and keep them in S3 ([#41](https://github.com/krezh/nixsmith/issues/41)) ([6381238](https://github.com/krezh/nixsmith/commit/6381238080cea19b6634bd40eba893d945e519a6))
* **chart:** let builder pods use 8 GiB from the start ([#40](https://github.com/krezh/nixsmith/issues/40)) ([6a56f61](https://github.com/krezh/nixsmith/commit/6a56f61850edc50989392aafa7ce71652b373156))
* show what a flake warns about ([#32](https://github.com/krezh/nixsmith/issues/32)) ([8be5d0a](https://github.com/krezh/nixsmith/commit/8be5d0abaa22ecebe1f540a6965817582d395a34))


### Bug Fixes

* **cargo:** update rust crate thiserror (2.0.31 ➔ 2.0.32) ([#42](https://github.com/krezh/nixsmith/issues/42)) ([b8f6721](https://github.com/krezh/nixsmith/commit/b8f6721bc559ba6eed9515c6256a30a1e9e6bb9e))
* **web:** say when a pod downloads instead of waiting for one ([#37](https://github.com/krezh/nixsmith/issues/37)) ([5f14cc2](https://github.com/krezh/nixsmith/commit/5f14cc264826c2b1ee3fd1884fcc55f48fb78320))
* **web:** show each day once in the list of builds ([#35](https://github.com/krezh/nixsmith/issues/35)) ([22b9430](https://github.com/krezh/nixsmith/commit/22b9430850cded6bee54343b5ee5d13996bbbe82))


### Documentation

* design how packages from upstream caches are kept ([#39](https://github.com/krezh/nixsmith/issues/39)) ([1b9b967](https://github.com/krezh/nixsmith/commit/1b9b96750c0bf0f9f73a9ac9c352dfa1d0889cde))


### Miscellaneous Chores

* **nix:** lock file maintenance flake.lock ([#31](https://github.com/krezh/nixsmith/issues/31)) ([f1eac49](https://github.com/krezh/nixsmith/commit/f1eac499bc3ab0334e271a9dbe657f1c91211718))
* **renovate:** leave out what cannot be updated alone ([#36](https://github.com/krezh/nixsmith/issues/36)) ([e074fd9](https://github.com/krezh/nixsmith/commit/e074fd997e273aff473038fa4dbf82b5852230b4))


### Tests

* **e2e:** enforce network policies soon after the start ([#33](https://github.com/krezh/nixsmith/issues/33)) ([2ea4758](https://github.com/krezh/nixsmith/commit/2ea47583bfdcec8a57aaf834b0208c8670387298))

## [0.3.2](https://github.com/krezh/nixsmith/compare/0.3.1...0.3.2) (2027-01-01)


### Features

* **server:** name what was built and what failed in statuses ([#28](https://github.com/krezh/nixsmith/issues/28)) ([d9b2f6f](https://github.com/krezh/nixsmith/commit/d9b2f6f7655eba769a8d1e5f0a9fac1a7f625931))
* **web:** new look with live logs for each step ([#23](https://github.com/krezh/nixsmith/issues/23)) ([2cd5917](https://github.com/krezh/nixsmith/commit/2cd5917ff39c31058bb6d3aabbc74864145fc524))
* **web:** show only what a build had to build ([#25](https://github.com/krezh/nixsmith/issues/25)) ([5b62743](https://github.com/krezh/nixsmith/commit/5b62743a8a25bf473f2986f33720c774c656c542))
* **web:** show what several outputs wait for ([#26](https://github.com/krezh/nixsmith/issues/26)) ([a6521b3](https://github.com/krezh/nixsmith/commit/a6521b3d1d663c68b9a1572a2cc0e80d228c41df))


### Bug Fixes

* **cache:** delete recipes that need each other ([05c2aca](https://github.com/krezh/nixsmith/commit/05c2aca72ebcf161b160cefa9c57092ef1bd0a0f))
* **cargo:** update rust crate leptos (0.8.23 ➔ 0.8.24) ([#22](https://github.com/krezh/nixsmith/issues/22)) ([f70cd91](https://github.com/krezh/nixsmith/commit/f70cd913a39160d3e75d32c33f34026b2ec728b7))
* **cargo:** update rust crate thiserror (2.0.30 ➔ 2.0.31) ([#24](https://github.com/krezh/nixsmith/issues/24)) ([046bfa6](https://github.com/krezh/nixsmith/commit/046bfa6744eab7fe668cda7cd56b97aed7a0ecd3))
* **server:** do not warn while waiting to lead ([2d87ab3](https://github.com/krezh/nixsmith/commit/2d87ab3c1ae87edfa91b5d0cb0e6ffb11e06cef5))
* **web:** close what is built when nobody reads its log ([#30](https://github.com/krezh/nixsmith/issues/30)) ([753950b](https://github.com/krezh/nixsmith/commit/753950ba6eb312cf8335cfe0489218161e55121c))


### Tests

* **e2e:** run in three parts at the same time ([#27](https://github.com/krezh/nixsmith/issues/27)) ([51c7433](https://github.com/krezh/nixsmith/commit/51c743321ba2d2436e8a6aed7d266e84e18e19c5))
* run the checks faster ([50029aa](https://github.com/krezh/nixsmith/commit/50029aa7a55fba4fbabb805861adaa7c7f181dcb))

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
