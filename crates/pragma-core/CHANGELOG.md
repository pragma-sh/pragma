# Changelog

## [1.12.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.11.0...pragma-core-v1.12.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [1.11.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.10.0...pragma-core-v1.11.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [1.10.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.9.0...pragma-core-v1.10.0) (2026-12-17)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [1.9.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.8.0...pragma-core-v1.9.0) (2026-12-11)


### Bug Fixes

* address review findings on host-server crash recovery ([18fd6c2](https://github.com/pragma-sh/pragma/commit/18fd6c21c1ba143cd3c61354569c37f84071290c))
* **pragma-platform:** skip Linux threads when finding a launch by environment ([3e5f9f0](https://github.com/pragma-sh/pragma/commit/3e5f9f06914e245c3d9f44aec434af8b5c69d80e))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([14d21ec](https://github.com/pragma-sh/pragma/commit/14d21ecabc2b4fabed06f07e1aba968cda869671))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([4883289](https://github.com/pragma-sh/pragma/commit/48832893f60ae80c6c47438c4b80d0db4bd7534c))

## [1.8.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.7.0...pragma-core-v1.8.0) (2026-11-28)


### Features

* **pragma-core:** add host CI watch records and the ciWatches RPC ([1a076d9](https://github.com/pragma-sh/pragma/commit/1a076d9d45347bc676a0b3a8fde45182584afe4e))


### Bug Fixes

* **computer:** give dev/ad hoc helper a distinct macOS bundle identity ([9e52663](https://github.com/pragma-sh/pragma/commit/9e52663fd2178a485004ccd78121c128af888ab8))
* **computer:** give the dev helper a distinct bundle identity ([9efee56](https://github.com/pragma-sh/pragma/commit/9efee5659a8468836a364cc1361d07e9cd84f409))
* **pragma:** harden CI watches against stale merges, polls, and project switches ([8545994](https://github.com/pragma-sh/pragma/commit/8545994fe8aac6f5579d4f86fc29b57c042dcce4))

## [1.7.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.6.0...pragma-core-v1.7.0) (2026-11-23)


### Features

* **pragma:** add global lifecycle scripts ([ccff899](https://github.com/pragma-sh/pragma/commit/ccff89949f35a79dd5380d4625582e40711de965))

## [1.6.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.5.0...pragma-core-v1.6.0) (2026-11-21)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [1.5.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.4.1...pragma-core-v1.5.0) (2026-11-18)


### Bug Fixes

* pin clippy's msrv to the 1.96 CI toolchain ([8f2c780](https://github.com/pragma-sh/pragma/commit/8f2c780b1b18cd01e85bd95db91ac265b4b729d0))
* satisfy the clippy 1.100 lints ([d8a3f49](https://github.com/pragma-sh/pragma/commit/d8a3f49a9245910f02052ebcb762e240c9e85fcf))

## [1.4.1](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.4.0...pragma-core-v1.4.1) (2026-10-30)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [1.4.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.3.1...pragma-core-v1.4.0) (2026-10-30)


### Features

* **agents:** restore interrupted agent sessions ([af35a59](https://github.com/pragma-sh/pragma/commit/af35a59337f956ad308ade261028bea6bf6884fa))
* **agents:** restore interrupted agent sessions ([6daf5c6](https://github.com/pragma-sh/pragma/commit/6daf5c62f4edcb5e3f3d81173cf745b0fa7316ed))
* **computer:** add computer use — agent control of desktop apps across the stack ([9f56035](https://github.com/pragma-sh/pragma/commit/9f56035729e37c7372052abb37af0a098adb3746))
* **computer:** add computer-use contract, pure rules, and native helper ([ba4b863](https://github.com/pragma-sh/pragma/commit/ba4b86336bd892f78da4393c009a0ae80f0b4871))
* **computer:** add tasks and Windows support ([ab50c12](https://github.com/pragma-sh/pragma/commit/ab50c1230ce4b1d8490988456f01b09b0beb7fb5))


### Bug Fixes

* **agent-resume:** preserve retryable failures ([4b1d8cd](https://github.com/pragma-sh/pragma/commit/4b1d8cd7f4faab63719736172eb1192835a8997d))
* **ci:** mock onComputerActivity in WorktreeTree test and avoid float equality in clippy ([2c5dc69](https://github.com/pragma-sh/pragma/commit/2c5dc693dfc57e48ff7c2e5b10f4c859165dcd2b))
* merge main to restore CI ([03f5aa1](https://github.com/pragma-sh/pragma/commit/03f5aa16c9d429ca567a7219184d67eb97412d0b))
* **platform:** resolve executable paths reliably ([2929fff](https://github.com/pragma-sh/pragma/commit/2929fff302af59ed93423ef356797c08012ec482))
* **plugins:** find npm and agent CLIs on Windows ([7e9f02e](https://github.com/pragma-sh/pragma/commit/7e9f02e743cfae032f6349b2d5053bf6a798058e))
* **plugins:** find npm and agent CLIs on Windows ([613ae2b](https://github.com/pragma-sh/pragma/commit/613ae2b8c4b76b15edb354d8e2ed98a8db4c6eab))
* **windows:** install official plugins and list agent plugins ([bd867f9](https://github.com/pragma-sh/pragma/commit/bd867f9da40d20a6247972544425da77d79c43e1))

## [1.3.1](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.3.0...pragma-core-v1.3.1) (2026-10-17)


### Bug Fixes

* **pragma-core:** assert one whiteboard engine; cancel pragma-ai login on broken pipe ([596295d](https://github.com/pragma-sh/pragma/commit/596295d93c19ea55c2464c2aea4d263bd0488e53))
* **pragma-core:** serialize whiteboard renders on one engine ([b098b4b](https://github.com/pragma-sh/pragma/commit/b098b4bba237a0b35e3b9d9ca29720db77c031bf))
* stop whiteboard renders crashing pragma-server and orphaned sidecars spinning ([fc18124](https://github.com/pragma-sh/pragma/commit/fc18124c2956cfcd16e37d99361468120fac2515))

## [1.3.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.2.1...pragma-core-v1.3.0) (2026-10-10)


### Features

* **pragma-go:** host-owned terminals, scripts, accounts, and commit/PR for the mobile client ([af59a78](https://github.com/pragma-sh/pragma/commit/af59a78ca108d6c07258529d4d7d6fe0977cfd4c))

## [1.2.1](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.2.0...pragma-core-v1.2.1) (2026-10-04)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [1.2.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.1.0...pragma-core-v1.2.0) (2026-10-03)


### Features

* account providers for agent plugins ([0cc8bc6](https://github.com/pragma-sh/pragma/commit/0cc8bc687b7d9640897ab6c63bf34a60fc2172d1))
* add host-owned account providers with per-launch env ([b019a1f](https://github.com/pragma-sh/pragma/commit/b019a1f8224a99dd1a7149ccbc7017654b779dc7))
* agent launch options, prompt context, and pre-launch commands ([3d78519](https://github.com/pragma-sh/pragma/commit/3d785196198bed56a25e6261423a136ae0859030))
* **pragma-core:** add cancellable exec runs and pre-launch commands ([0dfdf3f](https://github.com/pragma-sh/pragma/commit/0dfdf3fc6766340fa374b4565ae0e82d6699d1be))
* **pragma-core:** write standalone scratchpad HTML exports on the host ([dd61694](https://github.com/pragma-sh/pragma/commit/dd61694a2bbb2f64783290492e7946ce73607733))
* **pragma:** add AI merge-conflict resolution to the PR view ([6bfae45](https://github.com/pragma-sh/pragma/commit/6bfae4546a7b7d575126046d7433fe3a7e396d09))
* **pragma:** add AI merge-conflict resolution to the PR view ([60d30b2](https://github.com/pragma-sh/pragma/commit/60d30b2d7468718ffa330d6ce7bb79819ddd6429))
* **pragma:** add detailed sidebar worktree rows with agent progress, PRs, and git activity ([b35bac5](https://github.com/pragma-sh/pragma/commit/b35bac5bff2ce2145544fa4553615f26faf0095c))
* **pragma:** export scratchpads as standalone offline HTML ([ab4c167](https://github.com/pragma-sh/pragma/commit/ab4c1671c90a8e19af42223505092be7e4af9ea1))


### Bug Fixes

* **pragma:** harden AI merge-conflict resolution ([89a27f0](https://github.com/pragma-sh/pragma/commit/89a27f0bf4775d57243ce8f80ba65dc0b7fa0bb9))
* satisfy clippy 1.99 assert_is_empty in tests ([e9d0fb4](https://github.com/pragma-sh/pragma/commit/e9d0fb43a1362cedbc09a68d3af3824607eb79b0))

## [1.1.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.0.1...pragma-core-v1.1.0) (2026-09-26)


### Features

* **pragma-core:** scan worktree disk usage on the host ([e1ea2ca](https://github.com/pragma-sh/pragma/commit/e1ea2ca94e41d79a2b4a8c7213bb609b8241f064))
* **pragma:** add Settings → Storage with treemap, cleanup, and reminders ([252a7a6](https://github.com/pragma-sh/pragma/commit/252a7a6c0321527d8bebe1bc18334bdfa39a245e))
* **pragma:** support projects without git ([7b6748b](https://github.com/pragma-sh/pragma/commit/7b6748b777f1cad493f960a95ba49a95c15099fa))


### Bug Fixes

* **pragma:** address storage review findings ([c359021](https://github.com/pragma-sh/pragma/commit/c35902168c8c8ad99baf94d0d45b8c7f97b1836a))
* **pragma:** harden plain-project git init and file deletes ([a63a246](https://github.com/pragma-sh/pragma/commit/a63a2461f3f387779d39828bce331026a22e586f))

## [1.0.1](https://github.com/pragma-sh/pragma/compare/pragma-core-v1.0.0...pragma-core-v1.0.1) (2026-09-23)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [1.0.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v0.6.0...pragma-core-v1.0.0) (2026-09-22)


### Features

* **ai-helpers:** release 1.0.0 ([ba23121](https://github.com/pragma-sh/pragma/commit/ba23121aeb1e5578393c4971f3fdbe530a8ddaef))
* **automations:** release 1.0.0 ([967f0c1](https://github.com/pragma-sh/pragma/commit/967f0c12f47228b8a0010ff32504e2cd10a4d3cd))
* **bench:** release 1.0.0 ([de8f6ce](https://github.com/pragma-sh/pragma/commit/de8f6ce98e634b2d55351908df2e4073a00db670))
* **claude-code-plugin:** release 1.0.0 ([2eabe3d](https://github.com/pragma-sh/pragma/commit/2eabe3dd528730e8224b1dba9073e41f9cd8f5ce))
* **codex-plugin:** release 1.0.0 ([c7df643](https://github.com/pragma-sh/pragma/commit/c7df643cde373ebe0e55214bd408c397a2e1d004))
* **constants:** release 1.0.0 ([376ac8c](https://github.com/pragma-sh/pragma/commit/376ac8c8de27ee7860d33bcae889bd156aeedfa8))
* **create-pragma-plugin:** release 1.0.0 ([d5c49c3](https://github.com/pragma-sh/pragma/commit/d5c49c3da5ea621095bd02adf86296fa186a28d5))
* **cursor-plugin:** release 1.0.0 ([d159c1a](https://github.com/pragma-sh/pragma/commit/d159c1a55f7778a85f90ae3623ffb61a56973dab))
* **dev-test-plugin:** release 1.0.0 ([61cce11](https://github.com/pragma-sh/pragma/commit/61cce11e1e57adce22b70ba067ae606a1edacdfc))
* **github-copilot-cli-plugin:** release 1.0.0 ([9151bd4](https://github.com/pragma-sh/pragma/commit/9151bd40434aa55b759d73efaeb57145e335023c))
* **github-helpers:** release 1.0.0 ([954544b](https://github.com/pragma-sh/pragma/commit/954544b2aa597126f6d8d2dc432a93d492152d03))
* **grok-plugin:** release 1.0.0 ([8cecb1b](https://github.com/pragma-sh/pragma/commit/8cecb1b34fb3a6260edaad56e76d237270803dc4))
* **junie-plugin:** release 1.0.0 ([a99ac22](https://github.com/pragma-sh/pragma/commit/a99ac2233e4d01a015020044f400a16ba1e97870))
* **kimi-plugin:** release 1.0.0 ([61c0cba](https://github.com/pragma-sh/pragma/commit/61c0cba32731db2ecf42aa4132b1c849bafbeff8))
* **opencode-plugin:** release 1.0.0 ([20ca766](https://github.com/pragma-sh/pragma/commit/20ca766e4dfbae8dd3f8a76675bf73034fae7053))
* **pi-plugin:** release 1.0.0 ([67278fb](https://github.com/pragma-sh/pragma/commit/67278fbf07bd0ee06bc4eec850d9c2cd33810429))
* **plugin:** release 1.0.0 ([7ab411e](https://github.com/pragma-sh/pragma/commit/7ab411e08177c1d1c568199bc69651ca57679c19))
* **plugins-host:** release 1.0.0 ([82410ef](https://github.com/pragma-sh/pragma/commit/82410efd4404a2b7217081dc5541722c46ddc9b1))
* **pragma-client:** release 1.0.0 ([24e7e39](https://github.com/pragma-sh/pragma/commit/24e7e39ce627b5a6c754e3d8bd3819a775e59b8c))
* **pragma-cli:** release 1.0.0 ([db099ef](https://github.com/pragma-sh/pragma/commit/db099ef18bc6e18c47ac19044f350a93d1667630))
* **pragma-core:** release 1.0.0 ([bbc3be7](https://github.com/pragma-sh/pragma/commit/bbc3be7247af3cf0e5b61fc7eb12323dfd1be3a7))
* **pragma-desktop:** release 1.0.0 ([90bbf43](https://github.com/pragma-sh/pragma/commit/90bbf432247d57451897a8e34e91aec1fd9129f0))
* **pragma-gateway:** release 1.0.0 ([847b7b4](https://github.com/pragma-sh/pragma/commit/847b7b44bae573daac331a067c82ce0e748b954c))
* **pragma-go:** release 1.0.0 ([d2e3ffb](https://github.com/pragma-sh/pragma/commit/d2e3ffb3fe7bc42d3ab903384b582683700f3941))
* **pragma-platform:** release 1.0.0 ([c79288f](https://github.com/pragma-sh/pragma/commit/c79288ff1494938b3667754f80abcfa5f5d746e3))
* **pragma-protocol:** release 1.0.0 ([2c8a8e5](https://github.com/pragma-sh/pragma/commit/2c8a8e53e53f6e57b1a6be351b2a53c2cf27287b))
* **pragma-server:** release 1.0.0 ([4c12541](https://github.com/pragma-sh/pragma/commit/4c125414a13c43adb1271ef699fbfcc088e3d585))
* **pragma:** release 1.0.0 ([d243d61](https://github.com/pragma-sh/pragma/commit/d243d6139d2150eb1a0ff802f265cfb076771e4d))
* **prime-agent-plugin:** release 1.0.0 ([99ed197](https://github.com/pragma-sh/pragma/commit/99ed1973554fbb031d05c509962293250effe8b3))
* **scratchpad-contract:** release 1.0.0 ([11c8940](https://github.com/pragma-sh/pragma/commit/11c8940c737c93338297efc0457bcbe9198a47b4))
* **scratchpad-viewer:** release 1.0.0 ([ca73b50](https://github.com/pragma-sh/pragma/commit/ca73b506da951fe8a322ba0d8bd62b8902652052))
* **scratchpad:** release 1.0.0 ([3e62add](https://github.com/pragma-sh/pragma/commit/3e62addbadfbce95b1a06ed31ef38c2ad37aa778))
* **sdk:** release 1.0.0 ([986c126](https://github.com/pragma-sh/pragma/commit/986c12692988b3e994312e27ba48cb8ac65eec4d))
* **sidecar-kit:** release 1.0.0 ([6d78ea4](https://github.com/pragma-sh/pragma/commit/6d78ea417d45b6a26d7cbcbfef67fc4746301cac))
* **watcher-kit:** release 1.0.0 ([d5a2cb5](https://github.com/pragma-sh/pragma/commit/d5a2cb5c06f34498f21a05a834465845671bb04f))
* **watcher:** release 1.0.0 ([954aafd](https://github.com/pragma-sh/pragma/commit/954aafda979c6b669ab5c072f5b0aa0539cf2a96))
* **www:** release 1.0.0 ([1d5ff6c](https://github.com/pragma-sh/pragma/commit/1d5ff6c4265b47b4ab711da625d62c745f7a2548))

## [0.6.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v0.5.0...pragma-core-v0.6.0) (2026-09-22)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [0.5.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v0.4.0...pragma-core-v0.5.0) (2026-09-22)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [0.4.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v0.3.0...pragma-core-v0.4.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [0.3.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v0.2.0...pragma-core-v0.3.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## [0.2.0](https://github.com/pragma-sh/pragma/compare/pragma-core-v0.1.0...pragma-core-v0.2.0) (2026-09-20)


### Miscellaneous Chores

* **pragma-core:** Synchronize desktop versions

## 0.1.0 (2026-09-20)


### Features

* **agents:** improve attention reporting ([c9d77f1](https://github.com/pragma-sh/pragma/commit/c9d77f1446f684bead24ab4779cb0ce4b29aa4ca))
* **agents:** improve attention reporting ([41a3262](https://github.com/pragma-sh/pragma/commit/41a3262c6d0b26c4476528acf7ae7e31fd070f3d))
* **core:** add merge base and abort commands ([4e2cd6f](https://github.com/pragma-sh/pragma/commit/4e2cd6fd8fdc7a226151dbf0f3f0966abae3313a))
* **core:** durable whiteboard store with native PNG rendering ([c9c6e3f](https://github.com/pragma-sh/pragma/commit/c9c6e3f8dd150e7706551958113257f9208d76d2))
* fan out one prompt into isolated attempts and keep one ([a67fe08](https://github.com/pragma-sh/pragma/commit/a67fe089115d4170c29a844f9309ba830f5ea46c))
* **pragma-core:** show gitignored entries and delete directory trees ([13ce324](https://github.com/pragma-sh/pragma/commit/13ce324ad0c5d5b55ad09bfe4e1ce3bf9c19683f))
* **pragma-mobile:** add worktree scratchpads ([3667610](https://github.com/pragma-sh/pragma/commit/36676106e9ae15c483a0c5e3e0968d765138d264))
* **pragma-mobile:** mirror the desktop's user theme in the app ([1130bfc](https://github.com/pragma-sh/pragma/commit/1130bfc99993812b34af33cf965f8521905a09c3))
* **pragma-mobile:** scratchpads on mobile, shared scratchpad contract ([b3aec80](https://github.com/pragma-sh/pragma/commit/b3aec8011c18209b425cdd9b23d7b934137efab7))
* **pragma-server:** fan one prompt into isolated attempts ([e3fd732](https://github.com/pragma-sh/pragma/commit/e3fd73245ce757df80638e272d170f219a209eac))
* **pragma:** add PDF viewer with chunked binary reads via EmbedPDF ([8d914db](https://github.com/pragma-sh/pragma/commit/8d914db5c2db9e5f0809ef0acb109a40856775b9))
* **pragma:** add PDF viewing with EmbedPDF and chunked file reads ([0438237](https://github.com/pragma-sh/pragma/commit/04382379fa2e1918ba62d5450542b47fdf52dfb5))
* **pragma:** add stacked pull request support ([7345445](https://github.com/pragma-sh/pragma/commit/7345445570f72ae5976ac32da31c521dd2f1680e))
* **pragma:** add stacked pull request support ([405066c](https://github.com/pragma-sh/pragma/commit/405066c093392072f4d10f0113e87877af3c7d13))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([bf30f5b](https://github.com/pragma-sh/pragma/commit/bf30f5b6a4cc8a9020ff5795f89fe0b5d60dc15f))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([8206e89](https://github.com/pragma-sh/pragma/commit/8206e89a693f8ae2aa63b5297348791694e75404))
* **pragma:** multi-select and drag-and-drop files in the file tree ([c435e56](https://github.com/pragma-sh/pragma/commit/c435e56389727c267f1553e763c77c354ff5da93))
* **pragma:** paste dropped files into terminals as host paths ([a09efe0](https://github.com/pragma-sh/pragma/commit/a09efe0e374b76d1ccb36778fc7154419a224fec))
* **pragma:** paste dropped files into terminals as host paths; pace agent launches on PTY connect ([e84fba3](https://github.com/pragma-sh/pragma/commit/e84fba384abd8a0e77f87e06eba4114c9077cc6e))
* **pragma:** polish workspace interactions ([81aed8e](https://github.com/pragma-sh/pragma/commit/81aed8e3cbc0adee9f2c1001a49ed0f8392cc23e))
* **pragma:** polish workspace interactions ([afbb18c](https://github.com/pragma-sh/pragma/commit/afbb18cf70084d79647d00558dae056227d8deab))
* **scratchpad:** add agent-authored MDX scratchpads ([b34ea0f](https://github.com/pragma-sh/pragma/commit/b34ea0f0629db67fbc976e4543ae74b66d052c94))
* **scratchpad:** add agent-authored MDX scratchpads ([c9ec54d](https://github.com/pragma-sh/pragma/commit/c9ec54dbde08b9514843acdbc07756186972c56d))


### Bug Fixes

* **core:** run lifecycle commands on Windows ([0be4ffe](https://github.com/pragma-sh/pragma/commit/0be4ffe0e0637c9061be72e3e6367ed07cca7515))
* **pragma-core:** drop the now-unused gitignored helper ([73d664c](https://github.com/pragma-sh/pragma/commit/73d664c5f209890129b702c72c6745a2cb5da611))
* **pragma-core:** retry transient worktree directory removals ([ce21b09](https://github.com/pragma-sh/pragma/commit/ce21b092854f53d9b875a5162821baec9939a79a))
* **pragma-gateway:** resolve the theme home dir on the host ([1c5e9e6](https://github.com/pragma-sh/pragma/commit/1c5e9e69719923a1fa58270ec8cadf54f8235045))
* **pragma:** harden script migration write, commit, and cwd handling ([daaddbf](https://github.com/pragma-sh/pragma/commit/daaddbf0a6c7881d9321ccad16535c64563d5ceb))
* **pragma:** quote drops for cmd.exe and sweep dropped-file temp dirs ([437cdac](https://github.com/pragma-sh/pragma/commit/437cdacba995befa79feb620a8b845b787a51972))
* **pragma:** resolve type import and menu action review findings ([7b68883](https://github.com/pragma-sh/pragma/commit/7b688838c4b5f6b966e4eaf66e3bf52f918e182c))
* **pragma:** stop sidecars on install, fix repo-root and path bugs on Windows ([5f09bf3](https://github.com/pragma-sh/pragma/commit/5f09bf3897d877635e3a2b332045085cffe1cb49))


### Performance Improvements

* reduce idle CPU/memory across server, watcher, and sidebars ([1752305](https://github.com/pragma-sh/pragma/commit/1752305acaa4073eb6736ce6b56d56ea5129c974))
* reduce idle CPU/memory across server, watcher, and sidebars ([39421e6](https://github.com/pragma-sh/pragma/commit/39421e693baf61136aae261de5019928b2e38abf))
