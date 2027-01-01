# Changelog

## [1.12.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.11.0...pragma-server-v1.12.0) (2027-01-01)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [1.11.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.10.0...pragma-server-v1.11.0) (2027-01-01)


### Bug Fixes

* **ai-helpers:** adapt built-in AI to Codex model and subscription changes ([09af64e](https://github.com/pragma-sh/pragma/commit/09af64e572d576401fd4d3760ce133e980e820d5))
* **ci:** stabilize script settings tests and satisfy Clippy ([449af86](https://github.com/pragma-sh/pragma/commit/449af868291372c7cc1b9929b22217f35db98996))
* **pragma-server:** pass the watcher retention predicate by value ([50395b4](https://github.com/pragma-sh/pragma/commit/50395b452ba6779b02293a4d19dc309b4a86cda2))

## [1.10.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.9.0...pragma-server-v1.10.0) (2026-12-17)


### Bug Fixes

* **server:** survive the macOS descriptor-inspection race that aborted the server ([6d08c33](https://github.com/pragma-sh/pragma/commit/6d08c33dd0f61cca30a96553b7669a3c58d27d2c))
* **server:** survive the macOS descriptor-inspection race that aborted the server ([aacf5d5](https://github.com/pragma-sh/pragma/commit/aacf5d5eb4b11101fec812b6f88c500479409385))

## [1.9.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.8.0...pragma-server-v1.9.0) (2026-12-11)


### Bug Fixes

* **pragma-platform:** skip Linux threads when finding a launch by environment ([3e5f9f0](https://github.com/pragma-sh/pragma/commit/3e5f9f06914e245c3d9f44aec434af8b5c69d80e))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([14d21ec](https://github.com/pragma-sh/pragma/commit/14d21ecabc2b4fabed06f07e1aba968cda869671))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([4883289](https://github.com/pragma-sh/pragma/commit/48832893f60ae80c6c47438c4b80d0db4bd7534c))

## [1.8.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.7.0...pragma-server-v1.8.0) (2026-11-28)


### Features

* **pragma-server:** hand a launch's selection to the watcher started with it ([bf4b440](https://github.com/pragma-sh/pragma/commit/bf4b4401aa49ff492f9ee9505e54c0cef641eb4d))


### Bug Fixes

* **gateway:** answer 404 for a session that no longer exists ([7f0a66f](https://github.com/pragma-sh/pragma/commit/7f0a66f8aff6172a23bb1a55bbd8a7ac24d6e7be))

## [1.7.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.6.0...pragma-server-v1.7.0) (2026-11-23)


### Features

* **pragma-server:** recover a broken listening socket in place ([34863f7](https://github.com/pragma-sh/pragma/commit/34863f7456cbb57480a3cbdb5e516b6fb7d6ab37))
* **pragma:** add global lifecycle scripts ([ccff899](https://github.com/pragma-sh/pragma/commit/ccff89949f35a79dd5380d4625582e40711de965))


### Bug Fixes

* **pragma-client:** don't resend control requests on hang-up; shorten socket staging path ([8586454](https://github.com/pragma-sh/pragma/commit/85864542889b790ef641b2c0370d9f598ac89437))
* **pragma:** address scripts review feedback ([f14baab](https://github.com/pragma-sh/pragma/commit/f14baab7a425d184feb2dc78846dcd488f5c12c0))

## [1.6.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.5.0...pragma-server-v1.6.0) (2026-11-21)


### Bug Fixes

* **ci:** stabilize Windows Rust tests ([ac1f8b0](https://github.com/pragma-sh/pragma/commit/ac1f8b053fa6aad446a8510922e2d12f90af9177))

## [1.5.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.4.1...pragma-server-v1.5.0) (2026-11-18)


### Features

* **pragma:** show worktree sections and PR CI status in the sidebar ([8155714](https://github.com/pragma-sh/pragma/commit/815571448ea5c8383bca97c3151ea6be692cc00a))


### Bug Fixes

* **computer:** invalidate tasks before denying their prompts on pause ([1910039](https://github.com/pragma-sh/pragma/commit/19100391862c819506716a7475724d431095d091))
* pin clippy's msrv to the 1.96 CI toolchain ([8f2c780](https://github.com/pragma-sh/pragma/commit/8f2c780b1b18cd01e85bd95db91ac265b4b729d0))
* **platform:** keep Windows server sockets owner-only without opening them ([b8127ce](https://github.com/pragma-sh/pragma/commit/b8127ce63ca806ba81beecf5afbae25c42a2e81b))
* **platform:** keep Windows server sockets owner-only without opening them ([009b139](https://github.com/pragma-sh/pragma/commit/009b139cf5f4979beb27c6aa5ddabcb12679835c)), closes [#212](https://github.com/pragma-sh/pragma/issues/212)
* **pragma-server:** pause tasks before denying their pending approvals ([de750de](https://github.com/pragma-sh/pragma/commit/de750de7be244d81b288a131aa0d3374ddc3f2ad))
* satisfy the clippy 1.100 lints ([d8a3f49](https://github.com/pragma-sh/pragma/commit/d8a3f49a9245910f02052ebcb762e240c9e85fcf))

## [1.4.1](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.4.0...pragma-server-v1.4.1) (2026-10-30)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [1.4.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.3.1...pragma-server-v1.4.0) (2026-10-30)


### Features

* **agents:** restore interrupted agent sessions ([af35a59](https://github.com/pragma-sh/pragma/commit/af35a59337f956ad308ade261028bea6bf6884fa))
* **agents:** restore interrupted agent sessions ([6daf5c6](https://github.com/pragma-sh/pragma/commit/6daf5c62f4edcb5e3f3d81173cf745b0fa7316ed))
* **computer:** add computer use — agent control of desktop apps across the stack ([9f56035](https://github.com/pragma-sh/pragma/commit/9f56035729e37c7372052abb37af0a098adb3746))
* **computer:** add tasks and Windows support ([ab50c12](https://github.com/pragma-sh/pragma/commit/ab50c1230ce4b1d8490988456f01b09b0beb7fb5))
* **pragma:** show and control computer use from the desktop ([be87fe7](https://github.com/pragma-sh/pragma/commit/be87fe7e413de8c88467f6f97fff7a511cb0d91b))
* **server:** add the computer-use engine behind the computer RPC ([6583114](https://github.com/pragma-sh/pragma/commit/658311414310a27e1fa478a0a2a5a6d10603b7c6))


### Bug Fixes

* **agent-resume:** preserve retryable failures ([4b1d8cd](https://github.com/pragma-sh/pragma/commit/4b1d8cd7f4faab63719736172eb1192835a8997d))
* **computer:** close capture, retarget, and session-end gaps ([8bd450a](https://github.com/pragma-sh/pragma/commit/8bd450ae5c4fee638a6c1b7520481bbf1802bfb9))
* **computer:** take the foreground and reuse open windows on Windows ([d1c5255](https://github.com/pragma-sh/pragma/commit/d1c52553090a9c5a92b12502098af8b487d1c947))
* merge main and repair CI checks ([74bae31](https://github.com/pragma-sh/pragma/commit/74bae319ba4157c1f964993bb6054a2eb526c302))
* **pragma:** keep computer use in-app and survive borderless windows ([092839b](https://github.com/pragma-sh/pragma/commit/092839b7e1496e63a9e141581c0702196aabae76))
* **pragma:** run the dev computer-use helper from its own app bundle ([1db1d4e](https://github.com/pragma-sh/pragma/commit/1db1d4e7bd29ce15c780b9e868e72701649e7b8e))
* **server:** find pragma-cli for session PATH on Windows ([50d2cbe](https://github.com/pragma-sh/pragma/commit/50d2cbe90e15ec17e24a79a67b641a97244f16b2))

## [1.3.1](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.3.0...pragma-server-v1.3.1) (2026-10-17)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [1.3.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.2.1...pragma-server-v1.3.0) (2026-10-10)


### Features

* **pragma-go:** host-owned terminals, scripts, accounts, and commit/PR for the mobile client ([af59a78](https://github.com/pragma-sh/pragma/commit/af59a78ca108d6c07258529d4d7d6fe0977cfd4c))


### Bug Fixes

* **pragma-server:** finalize retried fanout picks cleanly ([0df40b5](https://github.com/pragma-sh/pragma/commit/0df40b57e6536cfd1574d9be9591cd47dfa0702d))

## [1.2.1](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.2.0...pragma-server-v1.2.1) (2026-10-04)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [1.2.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.1.0...pragma-server-v1.2.0) (2026-10-03)


### Features

* account providers for agent plugins ([0cc8bc6](https://github.com/pragma-sh/pragma/commit/0cc8bc687b7d9640897ab6c63bf34a60fc2172d1))
* add host-owned account providers with per-launch env ([b019a1f](https://github.com/pragma-sh/pragma/commit/b019a1f8224a99dd1a7149ccbc7017654b779dc7))
* agent launch options, prompt context, and pre-launch commands ([3d78519](https://github.com/pragma-sh/pragma/commit/3d785196198bed56a25e6261423a136ae0859030))
* **pragma-server:** apply launch options and run pre-launch commands ([c311c51](https://github.com/pragma-sh/pragma/commit/c311c51dca0b498866e66d2ff242d1093c92217a))
* **pragma:** add detailed sidebar worktree rows with agent progress, PRs, and git activity ([b35bac5](https://github.com/pragma-sh/pragma/commit/b35bac5bff2ce2145544fa4553615f26faf0095c))


### Bug Fixes

* **accounts:** keep swapped credentials consistent across failures ([5c441ab](https://github.com/pragma-sh/pragma/commit/5c441ab6d473bdde127f092ef0f8f8cde2195831))
* satisfy clippy 1.99 assert_is_empty in tests ([e9d0fb4](https://github.com/pragma-sh/pragma/commit/e9d0fb43a1362cedbc09a68d3af3824607eb79b0))

## [1.1.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.0.1...pragma-server-v1.1.0) (2026-09-26)


### Features

* **constants:** add plain-project defaults and is_git flag ([1be5913](https://github.com/pragma-sh/pragma/commit/1be59138f8cfd9d7e96fe8af7d19be627c35d528))
* **pragma:** keep host awake while remote access is on ([e05cb97](https://github.com/pragma-sh/pragma/commit/e05cb971f3257d69c1f543316667d2473077248f))
* **pragma:** keep host awake while remote access is on ([e13b979](https://github.com/pragma-sh/pragma/commit/e13b979450a4032735b47e08ec532f1e0779eab7))
* **pragma:** support projects without git ([7b6748b](https://github.com/pragma-sh/pragma/commit/7b6748b777f1cad493f960a95ba49a95c15099fa))


### Bug Fixes

* **pragma:** harden keep-awake inhibitor and sync ([0c2ccc5](https://github.com/pragma-sh/pragma/commit/0c2ccc552c0537cb11be318de559fdbb8bc38b51))

## [1.0.1](https://github.com/pragma-sh/pragma/compare/pragma-server-v1.0.0...pragma-server-v1.0.1) (2026-09-23)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [1.0.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v0.6.0...pragma-server-v1.0.0) (2026-09-22)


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

## [0.6.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v0.5.0...pragma-server-v0.6.0) (2026-09-22)


### Features

* **pragma:** install restart updates in place and relaunch ([2b82c6d](https://github.com/pragma-sh/pragma/commit/2b82c6d697e239b5d59d8772bcd74075867c5d94))

## [0.5.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v0.4.0...pragma-server-v0.5.0) (2026-09-22)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [0.4.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v0.3.0...pragma-server-v0.4.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [0.3.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v0.2.0...pragma-server-v0.3.0) (2026-09-21)


### Miscellaneous Chores

* **pragma-server:** Synchronize desktop versions

## [0.2.0](https://github.com/pragma-sh/pragma/compare/pragma-server-v0.1.0...pragma-server-v0.2.0) (2026-09-20)


### Bug Fixes

* **server:** drain the output subscriber in the PTY grid test ([7fe04f3](https://github.com/pragma-sh/pragma/commit/7fe04f3d3ba24dd992ce21e958cc4a6caa399a98))

## 0.1.0 (2026-09-20)


### Features

* add terminal benchmark suite, cursor-based reconnect, managed watcher lifecycle, and scoped pane focus ([809cdd6](https://github.com/pragma-sh/pragma/commit/809cdd65840bae1ce32fde7baabb67bbf0bdad96))
* **agents:** improve attention reporting ([c9d77f1](https://github.com/pragma-sh/pragma/commit/c9d77f1446f684bead24ab4779cb0ce4b29aa4ca))
* **agents:** improve attention reporting ([41a3262](https://github.com/pragma-sh/pragma/commit/41a3262c6d0b26c4476528acf7ae7e31fd070f3d))
* **agents:** tag launched tabs with agent identity and wait for alternate screen before prefill ([5c09b1b](https://github.com/pragma-sh/pragma/commit/5c09b1b35756b6c46f84b0f1311ef6b5f2aace29))
* **automations:** harden automation discovery ([2ee3df8](https://github.com/pragma-sh/pragma/commit/2ee3df8d99a5aebae21cc06bd30f69dae9e3dcc8))
* **constants:** add iconEmoji to the Project type ([a6f02e8](https://github.com/pragma-sh/pragma/commit/a6f02e8b29d82716386dc8780835352e0b938ad0))
* **core:** durable whiteboard store with native PNG rendering ([c9c6e3f](https://github.com/pragma-sh/pragma/commit/c9c6e3f8dd150e7706551958113257f9208d76d2))
* **cursor-plugin:** detect question titles and retry usage limits ([dca0014](https://github.com/pragma-sh/pragma/commit/dca00145962a6ecf6e9d86d2d632e02b152c7afc))
* fan out one prompt into isolated attempts and keep one ([a67fe08](https://github.com/pragma-sh/pragma/commit/a67fe089115d4170c29a844f9309ba830f5ea46c))
* **pragma-go:** settings tab, readable agent icons, and desktop-matching session titles ([b0a2729](https://github.com/pragma-sh/pragma/commit/b0a27294d113434040e70a4072ad861bd5f2340d))
* **pragma-mobile:** scratchpads on mobile, shared scratchpad contract ([b3aec80](https://github.com/pragma-sh/pragma/commit/b3aec8011c18209b425cdd9b23d7b934137efab7))
* **pragma-server:** fan one prompt into isolated attempts ([e3fd732](https://github.com/pragma-sh/pragma/commit/e3fd73245ce757df80638e272d170f219a209eac))
* **pragma-server:** supervise a watcher per live agent session ([45dc85d](https://github.com/pragma-sh/pragma/commit/45dc85d6eaaebcc6cb5aabcecefbc411df4dbb66))
* **pragma-server:** tag mirrored tabs with agent identity and use shared timing constants ([5c677ac](https://github.com/pragma-sh/pragma/commit/5c677acfdc03bdef582cf159d8db8be059d5aae7))
* **pragma:** add stacked pull request support ([7345445](https://github.com/pragma-sh/pragma/commit/7345445570f72ae5976ac32da31c521dd2f1680e))
* **pragma:** add stacked pull request support ([405066c](https://github.com/pragma-sh/pragma/commit/405066c093392072f4d10f0113e87877af3c7d13))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([bf30f5b](https://github.com/pragma-sh/pragma/commit/bf30f5b6a4cc8a9020ff5795f89fe0b5d60dc15f))
* **pragma:** let a terminal pick its shell, with WSL in the picker ([8206e89](https://github.com/pragma-sh/pragma/commit/8206e89a693f8ae2aa63b5297348791694e75404))
* **pragma:** optimistic sidebar row for worktree creation ([0591454](https://github.com/pragma-sh/pragma/commit/059145445b379b994cc86700ddfb613d9e3a700c))
* **pragma:** paste dropped files into terminals as host paths; pace agent launches on PTY connect ([e84fba3](https://github.com/pragma-sh/pragma/commit/e84fba384abd8a0e77f87e06eba4114c9077cc6e))
* **pragma:** pick an emoji project icon ([e1427ee](https://github.com/pragma-sh/pragma/commit/e1427eea48c4ac72287b99d12b9b024d1a7d8c6f))
* **pragma:** polish workspace interactions ([81aed8e](https://github.com/pragma-sh/pragma/commit/81aed8e3cbc0adee9f2c1001a49ed0f8392cc23e))
* **pragma:** polish workspace interactions ([afbb18c](https://github.com/pragma-sh/pragma/commit/afbb18cf70084d79647d00558dae056227d8deab))
* **pragma:** upgrade xterm and add cursor-based terminal reconnect ([2e4e0b2](https://github.com/pragma-sh/pragma/commit/2e4e0b2c55c55a80d0376ea0dce8263c784fa8a7))


### Bug Fixes

* **ci:** clear pre-push quality gate ([6612ea0](https://github.com/pragma-sh/pragma/commit/6612ea025eebc8e160cf6796e3844ac2848163b7))
* **ci:** resolve clippy and format-check failures ([33a24c8](https://github.com/pragma-sh/pragma/commit/33a24c82efe69b7549119117ce7f3ccd72651be4))
* **plugins:** serve agent icons from bytes carried with the catalog ([2fabf3f](https://github.com/pragma-sh/pragma/commit/2fabf3f57090a42ab55f53e2b98a58b616b47883))
* **pragma-server:** detect a Windows shell exit without relying on PTY EOF ([b5c2c46](https://github.com/pragma-sh/pragma/commit/b5c2c46a84078ffeb39837ed327e8389601f5acc))
* **pragma-server:** give the detached-session exit test Windows-CI headroom ([7bc5865](https://github.com/pragma-sh/pragma/commit/7bc5865e5fac8702992276b99ef5aca5b0c75a18))
* **pragma-server:** kill a terminal session's whole process tree, not just the shell ([81ea748](https://github.com/pragma-sh/pragma/commit/81ea748abe823c572b9b7f3b0739a9fb3f34bda0))
* **pragma-server:** resolve runtime watchers for plain terminals ([7c3c033](https://github.com/pragma-sh/pragma/commit/7c3c03384cbb7c87b0b655bcf6cbeef52cfaf044))
* **pragma-server:** spawn tunnel with GUI-safe PATH ([5f79758](https://github.com/pragma-sh/pragma/commit/5f7975800bdf4943275bd613c8adda4eb29f0009))
* **pragma-server:** use PowerShell size query on Windows in resize test ([39f87e6](https://github.com/pragma-sh/pragma/commit/39f87e6579a44dbf4d749608dcfac0bd5c318cfc))
* **pragma:** quote drops for cmd.exe and sweep dropped-file temp dirs ([437cdac](https://github.com/pragma-sh/pragma/commit/437cdacba995befa79feb620a8b845b787a51972))
* **pragma:** use Duration::from_hours in dropped-files sweep interval ([0a206c8](https://github.com/pragma-sh/pragma/commit/0a206c8ae3b5721410eb7a54f6a414991838c1ca))
* **server:** query pty size in PowerShell ([a1c1c0c](https://github.com/pragma-sh/pragma/commit/a1c1c0c78b0252abc8cb8554b9a665019388c9d3))


### Performance Improvements

* reduce idle CPU/memory across server, watcher, and sidebars ([1752305](https://github.com/pragma-sh/pragma/commit/1752305acaa4073eb6736ce6b56d56ea5129c974))
* reduce idle CPU/memory across server, watcher, and sidebars ([39421e6](https://github.com/pragma-sh/pragma/commit/39421e693baf61136aae261de5019928b2e38abf))
