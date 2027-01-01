# Changelog

## [1.12.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.11.0...pragma-platform-v1.12.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.11.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.10.0...pragma-platform-v1.11.0) (2027-01-01)


### Features

* **pragma:** list agents in the menu bar and badge the dock ([6816b00](https://github.com/pragma-sh/pragma/commit/6816b002e6ed83824a013ced3eff9df7999504f2))
* **pragma:** list agents in the menu bar and badge the dock ([a55eae9](https://github.com/pragma-sh/pragma/commit/a55eae9056e6bd8d773d26a8d52801384f73aaf0))

## [1.10.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.9.0...pragma-platform-v1.10.0) (2026-12-17)


### Bug Fixes

* **server:** survive the macOS descriptor-inspection race that aborted the server ([6d08c33](https://github.com/pragma-sh/pragma/commit/6d08c33dd0f61cca30a96553b7669a3c58d27d2c))
* **server:** survive the macOS descriptor-inspection race that aborted the server ([aacf5d5](https://github.com/pragma-sh/pragma/commit/aacf5d5eb4b11101fec812b6f88c500479409385))

## [1.9.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.8.0...pragma-platform-v1.9.0) (2026-12-11)


### Bug Fixes

* **pragma-platform:** report a missing socket path as NotFound on Windows ([6c53fb8](https://github.com/pragma-sh/pragma/commit/6c53fb81f9a9333fa06dc90fafd46912b29e520d))
* **pragma-platform:** skip Linux threads when finding a launch by environment ([3e5f9f0](https://github.com/pragma-sh/pragma/commit/3e5f9f06914e245c3d9f44aec434af8b5c69d80e))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([14d21ec](https://github.com/pragma-sh/pragma/commit/14d21ecabc2b4fabed06f07e1aba968cda869671))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([4883289](https://github.com/pragma-sh/pragma/commit/48832893f60ae80c6c47438c4b80d0db4bd7534c))

## [1.8.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.7.0...pragma-platform-v1.8.0) (2026-11-28)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.7.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.6.0...pragma-platform-v1.7.0) (2026-11-23)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.6.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.5.0...pragma-platform-v1.6.0) (2026-11-21)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.5.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.4.1...pragma-platform-v1.5.0) (2026-11-18)


### Features

* **omp-plugin:** add the Oh My Pi integration and share Pi's reporter with forks ([0cd813e](https://github.com/pragma-sh/pragma/commit/0cd813e1fae9308b165dbdfd8cd55a49a2e6d107))


### Bug Fixes

* **ipc:** preserve replies after macOS disconnect ([32fb57b](https://github.com/pragma-sh/pragma/commit/32fb57b587fd5a9818ee51b4f0d846d11fd0a41d))
* **ipc:** preserve replies after macOS socket disconnect ([33bb74a](https://github.com/pragma-sh/pragma/commit/33bb74a63fff9bc2b59ef21e080fca29eb90640e))
* **platform:** harden Windows socket dir ACL, shorten SSH bridge paths, test setup errors ([72fa20b](https://github.com/pragma-sh/pragma/commit/72fa20be69fe616ed0a37818fca7fad8e0160a21))
* **platform:** keep Windows server sockets owner-only without opening them ([b8127ce](https://github.com/pragma-sh/pragma/commit/b8127ce63ca806ba81beecf5afbae25c42a2e81b))
* **platform:** keep Windows server sockets owner-only without opening them ([009b139](https://github.com/pragma-sh/pragma/commit/009b139cf5f4979beb27c6aa5ddabcb12679835c)), closes [#212](https://github.com/pragma-sh/pragma/issues/212)
* **platform:** skip post-disconnect write assertion on Windows ([21ea233](https://github.com/pragma-sh/pragma/commit/21ea233ba940340a92c389de6ede61a0797088df))
* satisfy the clippy 1.100 lints ([d8a3f49](https://github.com/pragma-sh/pragma/commit/d8a3f49a9245910f02052ebcb762e240c9e85fcf))

## [1.4.1](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.4.0...pragma-platform-v1.4.1) (2026-10-30)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.4.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.3.1...pragma-platform-v1.4.0) (2026-10-30)


### Features

* **agents:** restore interrupted agent sessions ([af35a59](https://github.com/pragma-sh/pragma/commit/af35a59337f956ad308ade261028bea6bf6884fa))
* **agents:** restore interrupted agent sessions ([6daf5c6](https://github.com/pragma-sh/pragma/commit/6daf5c62f4edcb5e3f3d81173cf745b0fa7316ed))
* **computer:** add computer use — agent control of desktop apps across the stack ([9f56035](https://github.com/pragma-sh/pragma/commit/9f56035729e37c7372052abb37af0a098adb3746))
* **computer:** add tasks and Windows support ([ab50c12](https://github.com/pragma-sh/pragma/commit/ab50c1230ce4b1d8490988456f01b09b0beb7fb5))


### Bug Fixes

* **cli:** detect child signals across platforms ([101e56c](https://github.com/pragma-sh/pragma/commit/101e56c7af8d8e5c38c0ed5553f2c1d573cc6ab9))
* merge main to restore CI ([03f5aa1](https://github.com/pragma-sh/pragma/commit/03f5aa16c9d429ca567a7219184d67eb97412d0b))
* **platform:** resolve executable paths reliably ([2929fff](https://github.com/pragma-sh/pragma/commit/2929fff302af59ed93423ef356797c08012ec482))
* **platform:** return the real casing of a Windows PATH match ([d160847](https://github.com/pragma-sh/pragma/commit/d16084773f4a894005ef150facbec6a658fc4ef5))
* **platform:** return the real casing of a Windows PATH match ([6ea3d67](https://github.com/pragma-sh/pragma/commit/6ea3d67edaa6e183dfaeeb49ef3f2d685fbe903f))
* **plugins:** find npm and agent CLIs on Windows ([7e9f02e](https://github.com/pragma-sh/pragma/commit/7e9f02e743cfae032f6349b2d5053bf6a798058e))
* **plugins:** find npm and agent CLIs on Windows ([613ae2b](https://github.com/pragma-sh/pragma/commit/613ae2b8c4b76b15edb354d8e2ed98a8db4c6eab))
* **windows:** install official plugins and list agent plugins ([bd867f9](https://github.com/pragma-sh/pragma/commit/bd867f9da40d20a6247972544425da77d79c43e1))

## [1.3.1](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.3.0...pragma-platform-v1.3.1) (2026-10-17)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.3.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.2.1...pragma-platform-v1.3.0) (2026-10-10)


### Features

* **pragma-platform:** add dock and taskbar icon menu seam ([482759b](https://github.com/pragma-sh/pragma/commit/482759b6b63a7ad3e27a50adb100cec7d9540d18))
* **pragma:** add Pragma Mini windows ([56f284f](https://github.com/pragma-sh/pragma/commit/56f284fadb86276f64f263b80943943509f8ab09))


### Bug Fixes

* **ci:** restore V8 archive and window event mocks ([8b9e4a8](https://github.com/pragma-sh/pragma/commit/8b9e4a8724b879895f6aa018701847cd9c04e582))

## [1.2.1](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.2.0...pragma-platform-v1.2.1) (2026-10-04)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.2.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.1.0...pragma-platform-v1.2.0) (2026-10-03)


### Features

* **pragma:** add detailed sidebar worktree rows with agent progress, PRs, and git activity ([b35bac5](https://github.com/pragma-sh/pragma/commit/b35bac5bff2ce2145544fa4553615f26faf0095c))


### Bug Fixes

* satisfy clippy 1.99 assert_is_empty in tests ([e9d0fb4](https://github.com/pragma-sh/pragma/commit/e9d0fb43a1362cedbc09a68d3af3824607eb79b0))

## [1.1.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.0.1...pragma-platform-v1.1.0) (2026-09-26)


### Features

* **pragma-core:** scan worktree disk usage on the host ([e1ea2ca](https://github.com/pragma-sh/pragma/commit/e1ea2ca94e41d79a2b4a8c7213bb609b8241f064))
* **pragma:** add Settings → Storage with treemap, cleanup, and reminders ([252a7a6](https://github.com/pragma-sh/pragma/commit/252a7a6c0321527d8bebe1bc18334bdfa39a245e))
* **pragma:** keep host awake while remote access is on ([e05cb97](https://github.com/pragma-sh/pragma/commit/e05cb971f3257d69c1f543316667d2473077248f))
* **pragma:** keep host awake while remote access is on ([e13b979](https://github.com/pragma-sh/pragma/commit/e13b979450a4032735b47e08ec532f1e0779eab7))


### Bug Fixes

* **pragma:** harden keep-awake inhibitor and sync ([0c2ccc5](https://github.com/pragma-sh/pragma/commit/0c2ccc552c0537cb11be318de559fdbb8bc38b51))

## [1.0.1](https://github.com/pragma-sh/pragma/compare/pragma-platform-v1.0.0...pragma-platform-v1.0.1) (2026-09-23)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [1.0.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v0.6.0...pragma-platform-v1.0.0) (2026-09-22)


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

## [0.6.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v0.5.0...pragma-platform-v0.6.0) (2026-09-22)


### Features

* **pragma:** install restart updates in place and relaunch ([2b82c6d](https://github.com/pragma-sh/pragma/commit/2b82c6d697e239b5d59d8772bcd74075867c5d94))

## [0.5.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v0.4.0...pragma-platform-v0.5.0) (2026-09-22)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [0.4.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v0.3.0...pragma-platform-v0.4.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [0.3.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v0.2.0...pragma-platform-v0.3.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## [0.2.0](https://github.com/pragma-sh/pragma/compare/pragma-platform-v0.1.0...pragma-platform-v0.2.0) (2026-09-20)


### Miscellaneous Chores

* **pragma-platform:** Synchronize desktop versions

## 0.1.0 (2026-09-20)


### Features

* add terminal benchmark suite, cursor-based reconnect, managed watcher lifecycle, and scoped pane focus ([809cdd6](https://github.com/pragma-sh/pragma/commit/809cdd65840bae1ce32fde7baabb67bbf0bdad96))
* **bench:** reintroduce terminal latency benchmark, fix kill() stderr leak ([25ed749](https://github.com/pragma-sh/pragma/commit/25ed7490f408116437566f5f5af6473785b0ddfd))
* fan out one prompt into isolated attempts and keep one ([a67fe08](https://github.com/pragma-sh/pragma/commit/a67fe089115d4170c29a844f9309ba830f5ea46c))
* **pragma-mobile:** mirror the desktop's user theme in the app ([1130bfc](https://github.com/pragma-sh/pragma/commit/1130bfc99993812b34af33cf965f8521905a09c3))
* **pragma-server:** fan one prompt into isolated attempts ([e3fd732](https://github.com/pragma-sh/pragma/commit/e3fd73245ce757df80638e272d170f219a209eac))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([bf30f5b](https://github.com/pragma-sh/pragma/commit/bf30f5b6a4cc8a9020ff5795f89fe0b5d60dc15f))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([8206e89](https://github.com/pragma-sh/pragma/commit/8206e89a693f8ae2aa63b5297348791694e75404))


### Bug Fixes

* **core:** run lifecycle commands on Windows ([0be4ffe](https://github.com/pragma-sh/pragma/commit/0be4ffe0e0637c9061be72e3e6367ed07cca7515))
* **platform:** decode UTF-16LE with as_chunks for clippy 1.98 ([0fcd615](https://github.com/pragma-sh/pragma/commit/0fcd615eecf256516cdf5667054857f89a1d4ef9))
* **pragma-server:** kill a terminal session's whole process tree, not just the shell ([81ea748](https://github.com/pragma-sh/pragma/commit/81ea748abe823c572b9b7f3b0739a9fb3f34bda0))
* **pragma:** harden script migration write, commit, and cwd handling ([daaddbf](https://github.com/pragma-sh/pragma/commit/daaddbf0a6c7881d9321ccad16535c64563d5ceb))
* **rust:** satisfy clippy 1.98 lints that failed Windows CI ([09efefd](https://github.com/pragma-sh/pragma/commit/09efefdc5a3c0436bdc022a62b091c27fc0cc380))


### Performance Improvements

* reduce idle CPU/memory across server, watcher, and sidebars ([1752305](https://github.com/pragma-sh/pragma/commit/1752305acaa4073eb6736ce6b56d56ea5129c974))
* reduce idle CPU/memory across server, watcher, and sidebars ([39421e6](https://github.com/pragma-sh/pragma/commit/39421e693baf61136aae261de5019928b2e38abf))
