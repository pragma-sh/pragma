# Changelog

## [1.12.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.11.0...pragma-client-v1.12.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.11.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.10.0...pragma-client-v1.11.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.10.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.9.0...pragma-client-v1.10.0) (2026-12-17)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.9.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.8.0...pragma-client-v1.9.0) (2026-12-11)


### Bug Fixes

* address review findings on host-server crash recovery ([18fd6c2](https://github.com/pragma-sh/pragma/commit/18fd6c21c1ba143cd3c61354569c37f84071290c))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([14d21ec](https://github.com/pragma-sh/pragma/commit/14d21ecabc2b4fabed06f07e1aba968cda869671))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([4883289](https://github.com/pragma-sh/pragma/commit/48832893f60ae80c6c47438c4b80d0db4bd7534c))

## [1.8.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.7.0...pragma-client-v1.8.0) (2026-11-28)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.7.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.6.0...pragma-client-v1.7.0) (2026-11-23)


### Features

* **pragma-client:** resend requests the server hung up on ([9fa162b](https://github.com/pragma-sh/pragma/commit/9fa162bfd771a61fdf62374167ed8c195baf9c58))


### Bug Fixes

* **pragma-client:** don't resend control requests on hang-up; shorten socket staging path ([8586454](https://github.com/pragma-sh/pragma/commit/85864542889b790ef641b2c0370d9f598ac89437))

## [1.6.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.5.0...pragma-client-v1.6.0) (2026-11-21)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.5.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.4.1...pragma-client-v1.5.0) (2026-11-18)


### Bug Fixes

* **ipc:** preserve replies after macOS disconnect ([32fb57b](https://github.com/pragma-sh/pragma/commit/32fb57b587fd5a9818ee51b4f0d846d11fd0a41d))
* **ipc:** preserve replies after macOS socket disconnect ([33bb74a](https://github.com/pragma-sh/pragma/commit/33bb74a63fff9bc2b59ef21e080fca29eb90640e))
* **platform:** harden Windows socket dir ACL, shorten SSH bridge paths, test setup errors ([72fa20b](https://github.com/pragma-sh/pragma/commit/72fa20be69fe616ed0a37818fca7fad8e0160a21))
* **platform:** keep Windows server sockets owner-only without opening them ([b8127ce](https://github.com/pragma-sh/pragma/commit/b8127ce63ca806ba81beecf5afbae25c42a2e81b))
* **platform:** keep Windows server sockets owner-only without opening them ([009b139](https://github.com/pragma-sh/pragma/commit/009b139cf5f4979beb27c6aa5ddabcb12679835c)), closes [#212](https://github.com/pragma-sh/pragma/issues/212)

## [1.4.1](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.4.0...pragma-client-v1.4.1) (2026-10-30)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.4.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.3.1...pragma-client-v1.4.0) (2026-10-30)


### Features

* **computer:** add computer use — agent control of desktop apps across the stack ([9f56035](https://github.com/pragma-sh/pragma/commit/9f56035729e37c7372052abb37af0a098adb3746))


### Bug Fixes

* **server:** find pragma-cli for session PATH on Windows ([50d2cbe](https://github.com/pragma-sh/pragma/commit/50d2cbe90e15ec17e24a79a67b641a97244f16b2))

## [1.3.1](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.3.0...pragma-client-v1.3.1) (2026-10-17)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.3.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.2.1...pragma-client-v1.3.0) (2026-10-10)


### Features

* **pragma-go:** host-owned terminals, scripts, accounts, and commit/PR for the mobile client ([af59a78](https://github.com/pragma-sh/pragma/commit/af59a78ca108d6c07258529d4d7d6fe0977cfd4c))

## [1.2.1](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.2.0...pragma-client-v1.2.1) (2026-10-04)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.2.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.1.0...pragma-client-v1.2.0) (2026-10-03)


### Features

* account providers for agent plugins ([0cc8bc6](https://github.com/pragma-sh/pragma/commit/0cc8bc687b7d9640897ab6c63bf34a60fc2172d1))
* add host-owned account providers with per-launch env ([b019a1f](https://github.com/pragma-sh/pragma/commit/b019a1f8224a99dd1a7149ccbc7017654b779dc7))
* **pragma:** add detailed sidebar worktree rows with agent progress, PRs, and git activity ([b35bac5](https://github.com/pragma-sh/pragma/commit/b35bac5bff2ce2145544fa4553615f26faf0095c))


### Bug Fixes

* satisfy clippy 1.99 assert_is_empty in tests ([e9d0fb4](https://github.com/pragma-sh/pragma/commit/e9d0fb43a1362cedbc09a68d3af3824607eb79b0))

## [1.1.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.0.1...pragma-client-v1.1.0) (2026-09-26)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.0.1](https://github.com/pragma-sh/pragma/compare/pragma-client-v1.0.0...pragma-client-v1.0.1) (2026-09-23)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [1.0.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v0.6.0...pragma-client-v1.0.0) (2026-09-22)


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

## [0.6.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v0.5.0...pragma-client-v0.6.0) (2026-09-22)


### Features

* **pragma:** install restart updates in place and relaunch ([2b82c6d](https://github.com/pragma-sh/pragma/commit/2b82c6d697e239b5d59d8772bcd74075867c5d94))

## [0.5.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v0.4.0...pragma-client-v0.5.0) (2026-09-22)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [0.4.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v0.3.0...pragma-client-v0.4.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [0.3.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v0.2.0...pragma-client-v0.3.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## [0.2.0](https://github.com/pragma-sh/pragma/compare/pragma-client-v0.1.0...pragma-client-v0.2.0) (2026-09-20)


### Miscellaneous Chores

* **pragma-client:** Synchronize desktop versions

## 0.1.0 (2026-09-20)


### Features

* add terminal benchmark suite, cursor-based reconnect, managed watcher lifecycle, and scoped pane focus ([809cdd6](https://github.com/pragma-sh/pragma/commit/809cdd65840bae1ce32fde7baabb67bbf0bdad96))
* **core:** durable whiteboard store with native PNG rendering ([c9c6e3f](https://github.com/pragma-sh/pragma/commit/c9c6e3f8dd150e7706551958113257f9208d76d2))
* fan out one prompt into isolated attempts and keep one ([a67fe08](https://github.com/pragma-sh/pragma/commit/a67fe089115d4170c29a844f9309ba830f5ea46c))
* **pragma-server:** fan one prompt into isolated attempts ([e3fd732](https://github.com/pragma-sh/pragma/commit/e3fd73245ce757df80638e272d170f219a209eac))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([bf30f5b](https://github.com/pragma-sh/pragma/commit/bf30f5b6a4cc8a9020ff5795f89fe0b5d60dc15f))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([8206e89](https://github.com/pragma-sh/pragma/commit/8206e89a693f8ae2aa63b5297348791694e75404))
* **pragma:** paste dropped files into terminals as host paths; pace agent launches on PTY connect ([e84fba3](https://github.com/pragma-sh/pragma/commit/e84fba384abd8a0e77f87e06eba4114c9077cc6e))
* **pragma:** upgrade xterm and add cursor-based terminal reconnect ([2e4e0b2](https://github.com/pragma-sh/pragma/commit/2e4e0b2c55c55a80d0376ea0dce8263c784fa8a7))


### Bug Fixes

* **client:** drop unused async on check_server_key ([6d07f73](https://github.com/pragma-sh/pragma/commit/6d07f73153111fe6a2bd2d247c059e2d999c4722))
* **pragma:** drop stale version pin on internal pragma-platform dep ([886a493](https://github.com/pragma-sh/pragma/commit/886a493b71052a8a783bf020742bf2686e7d3148))
* **rust:** satisfy clippy 1.98 lints that failed Windows CI ([09efefd](https://github.com/pragma-sh/pragma/commit/09efefdc5a3c0436bdc022a62b091c27fc0cc380))


### Performance Improvements

* reduce idle CPU/memory across server, watcher, and sidebars ([1752305](https://github.com/pragma-sh/pragma/commit/1752305acaa4073eb6736ce6b56d56ea5129c974))
* reduce idle CPU/memory across server, watcher, and sidebars ([39421e6](https://github.com/pragma-sh/pragma/commit/39421e693baf61136aae261de5019928b2e38abf))
