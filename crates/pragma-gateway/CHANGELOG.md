# Changelog

## [1.12.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.11.0...pragma-gateway-v1.12.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.11.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.10.0...pragma-gateway-v1.11.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.10.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.9.0...pragma-gateway-v1.10.0) (2026-12-17)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.9.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.8.0...pragma-gateway-v1.9.0) (2026-12-11)


### Bug Fixes

* **pragma-gateway:** use Duration::from_mins for clippy duration_suboptimal_units ([92986f7](https://github.com/pragma-sh/pragma/commit/92986f7525125df1492bd8256f959b4125ce04c7))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([14d21ec](https://github.com/pragma-sh/pragma/commit/14d21ecabc2b4fabed06f07e1aba968cda869671))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([4883289](https://github.com/pragma-sh/pragma/commit/48832893f60ae80c6c47438c4b80d0db4bd7534c))

## [1.8.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.7.0...pragma-gateway-v1.8.0) (2026-11-28)


### Bug Fixes

* **gateway:** answer 404 for a session that no longer exists ([7f0a66f](https://github.com/pragma-sh/pragma/commit/7f0a66f8aff6172a23bb1a55bbd8a7ac24d6e7be))

## [1.7.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.6.0...pragma-gateway-v1.7.0) (2026-11-23)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.6.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.5.0...pragma-gateway-v1.6.0) (2026-11-21)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.5.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.4.1...pragma-gateway-v1.5.0) (2026-11-18)


### Bug Fixes

* pin clippy's msrv to the 1.96 CI toolchain ([8f2c780](https://github.com/pragma-sh/pragma/commit/8f2c780b1b18cd01e85bd95db91ac265b4b729d0))
* satisfy the clippy 1.100 lints ([d8a3f49](https://github.com/pragma-sh/pragma/commit/d8a3f49a9245910f02052ebcb762e240c9e85fcf))

## [1.4.1](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.4.0...pragma-gateway-v1.4.1) (2026-10-30)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.4.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.3.1...pragma-gateway-v1.4.0) (2026-10-30)


### Features

* **agents:** restore interrupted agent sessions ([af35a59](https://github.com/pragma-sh/pragma/commit/af35a59337f956ad308ade261028bea6bf6884fa))
* **agents:** restore interrupted agent sessions ([6daf5c6](https://github.com/pragma-sh/pragma/commit/6daf5c62f4edcb5e3f3d81173cf745b0fa7316ed))
* **computer:** add computer use — agent control of desktop apps across the stack ([9f56035](https://github.com/pragma-sh/pragma/commit/9f56035729e37c7372052abb37af0a098adb3746))
* **computer:** add tasks and Windows support ([ab50c12](https://github.com/pragma-sh/pragma/commit/ab50c1230ce4b1d8490988456f01b09b0beb7fb5))

## [1.3.1](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.3.0...pragma-gateway-v1.3.1) (2026-10-17)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.3.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.2.1...pragma-gateway-v1.3.0) (2026-10-10)


### Features

* **pragma-go:** host-owned terminals, scripts, accounts, and commit/PR for the mobile client ([af59a78](https://github.com/pragma-sh/pragma/commit/af59a78ca108d6c07258529d4d7d6fe0977cfd4c))

## [1.2.1](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.2.0...pragma-gateway-v1.2.1) (2026-10-04)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.2.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.1.0...pragma-gateway-v1.2.0) (2026-10-03)


### Features

* account providers for agent plugins ([0cc8bc6](https://github.com/pragma-sh/pragma/commit/0cc8bc687b7d9640897ab6c63bf34a60fc2172d1))
* add host-owned account providers with per-launch env ([b019a1f](https://github.com/pragma-sh/pragma/commit/b019a1f8224a99dd1a7149ccbc7017654b779dc7))
* **pragma:** add detailed sidebar worktree rows with agent progress, PRs, and git activity ([b35bac5](https://github.com/pragma-sh/pragma/commit/b35bac5bff2ce2145544fa4553615f26faf0095c))


### Bug Fixes

* satisfy clippy 1.99 assert_is_empty in tests ([e9d0fb4](https://github.com/pragma-sh/pragma/commit/e9d0fb43a1362cedbc09a68d3af3824607eb79b0))

## [1.1.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.0.1...pragma-gateway-v1.1.0) (2026-09-26)


### Features

* **constants:** add plain-project defaults and is_git flag ([1be5913](https://github.com/pragma-sh/pragma/commit/1be59138f8cfd9d7e96fe8af7d19be627c35d528))
* **pragma:** support projects without git ([7b6748b](https://github.com/pragma-sh/pragma/commit/7b6748b777f1cad493f960a95ba49a95c15099fa))

## [1.0.1](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v1.0.0...pragma-gateway-v1.0.1) (2026-09-23)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [1.0.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v0.6.0...pragma-gateway-v1.0.0) (2026-09-22)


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

## [0.6.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v0.5.0...pragma-gateway-v0.6.0) (2026-09-22)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [0.5.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v0.4.0...pragma-gateway-v0.5.0) (2026-09-22)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [0.4.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v0.3.0...pragma-gateway-v0.4.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [0.3.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v0.2.0...pragma-gateway-v0.3.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## [0.2.0](https://github.com/pragma-sh/pragma/compare/pragma-gateway-v0.1.0...pragma-gateway-v0.2.0) (2026-09-20)


### Miscellaneous Chores

* **pragma-gateway:** Synchronize desktop versions

## 0.1.0 (2026-09-20)


### Features

* add terminal benchmark suite, cursor-based reconnect, managed watcher lifecycle, and scoped pane focus ([809cdd6](https://github.com/pragma-sh/pragma/commit/809cdd65840bae1ce32fde7baabb67bbf0bdad96))
* **agents:** improve attention reporting ([c9d77f1](https://github.com/pragma-sh/pragma/commit/c9d77f1446f684bead24ab4779cb0ce4b29aa4ca))
* **agents:** improve attention reporting ([41a3262](https://github.com/pragma-sh/pragma/commit/41a3262c6d0b26c4476528acf7ae7e31fd070f3d))
* **constants:** add iconEmoji to the Project type ([a6f02e8](https://github.com/pragma-sh/pragma/commit/a6f02e8b29d82716386dc8780835352e0b938ad0))
* **constants:** add scratchpad default tab title ([62c9d30](https://github.com/pragma-sh/pragma/commit/62c9d301d812c5222c15f58d382385141b57e68d))
* **core:** durable whiteboard store with native PNG rendering ([c9c6e3f](https://github.com/pragma-sh/pragma/commit/c9c6e3f8dd150e7706551958113257f9208d76d2))
* fan out one prompt into isolated attempts and keep one ([a67fe08](https://github.com/pragma-sh/pragma/commit/a67fe089115d4170c29a844f9309ba830f5ea46c))
* **kanban:** add board draft creation and reasoning ids ([1f2f6b4](https://github.com/pragma-sh/pragma/commit/1f2f6b454d6b549cf0cca7b2d7775bba2ab936f2))
* **pragma-gateway:** push agent alerts to paired phones via Expo ([c7e9b81](https://github.com/pragma-sh/pragma/commit/c7e9b81cc74b9848726c9d9c99bf02e4e75dc79c))
* **pragma-gateway:** serve merged user theme over /v1/theme ([68f3746](https://github.com/pragma-sh/pragma/commit/68f3746073c1d7616732f26176392db915410fee))
* **pragma-go:** add browser client ([e9942a2](https://github.com/pragma-sh/pragma/commit/e9942a25f5f5104977874fa4464a9d8185119b34))
* **pragma-go:** add browser client ([48aee6b](https://github.com/pragma-sh/pragma/commit/48aee6b6f61048ff4a6c24535360b6ba613dda51))
* **pragma-mobile:** add iOS home-screen widgets ([04a42fe](https://github.com/pragma-sh/pragma/commit/04a42fe3546ec4eaa84a71e84d702a48845855d8))
* **pragma-mobile:** add worktree scratchpads ([3667610](https://github.com/pragma-sh/pragma/commit/36676106e9ae15c483a0c5e3e0968d765138d264))
* **pragma-mobile:** mirror the desktop's user theme in the app ([1130bfc](https://github.com/pragma-sh/pragma/commit/1130bfc99993812b34af33cf965f8521905a09c3))
* **pragma-mobile:** scratchpads on mobile, shared scratchpad contract ([b3aec80](https://github.com/pragma-sh/pragma/commit/b3aec8011c18209b425cdd9b23d7b934137efab7))
* **pragma-server:** fan one prompt into isolated attempts ([e3fd732](https://github.com/pragma-sh/pragma/commit/e3fd73245ce757df80638e272d170f219a209eac))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([bf30f5b](https://github.com/pragma-sh/pragma/commit/bf30f5b6a4cc8a9020ff5795f89fe0b5d60dc15f))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([8206e89](https://github.com/pragma-sh/pragma/commit/8206e89a693f8ae2aa63b5297348791694e75404))
* **pragma:** paste dropped files into terminals as host paths; pace agent launches on PTY connect ([e84fba3](https://github.com/pragma-sh/pragma/commit/e84fba384abd8a0e77f87e06eba4114c9077cc6e))
* **pragma:** pick an emoji project icon ([e1427ee](https://github.com/pragma-sh/pragma/commit/e1427eea48c4ac72287b99d12b9b024d1a7d8c6f))
* **pragma:** upgrade xterm and add cursor-based terminal reconnect ([2e4e0b2](https://github.com/pragma-sh/pragma/commit/2e4e0b2c55c55a80d0376ea0dce8263c784fa8a7))
* push agent alerts to paired phones via Expo ([8f5295b](https://github.com/pragma-sh/pragma/commit/8f5295bfa84a4920f49f8ca0e9e2d2de9215ebb2))
* surface expo push test errors ([4790cbb](https://github.com/pragma-sh/pragma/commit/4790cbbd602519bc6ed539601fb3d7bd5b2b72fd))


### Bug Fixes

* **gateway:** cover the scratchpad tab kind in default titles ([1cc7fd4](https://github.com/pragma-sh/pragma/commit/1cc7fd4ee164dde672f486e23ba9c645a31d71c0))
* **gateway:** title scratchpad tabs from shared constants ([16f80d4](https://github.com/pragma-sh/pragma/commit/16f80d4d43de4adb95741b28f9e405c35911440c))
* **pragma-gateway:** resolve the theme home dir on the host ([1c5e9e6](https://github.com/pragma-sh/pragma/commit/1c5e9e69719923a1fa58270ec8cadf54f8235045))
* **pragma:** drop stale version pin on internal pragma-platform dep ([886a493](https://github.com/pragma-sh/pragma/commit/886a493b71052a8a783bf020742bf2686e7d3148))
* **release:** close the three review findings on the release prep ([166716f](https://github.com/pragma-sh/pragma/commit/166716f7e58d5eb759043605b3fd613d6f2370ce))
