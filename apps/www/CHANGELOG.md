# Changelog

## [1.10.0](https://github.com/pragma-sh/pragma/compare/www-v1.9.1...www-v1.10.0) (2027-01-01)


### Features

* **pragma:** list agents in the menu bar and badge the dock ([6816b00](https://github.com/pragma-sh/pragma/commit/6816b002e6ed83824a013ced3eff9df7999504f2))
* **pragma:** list agents in the menu bar and badge the dock ([a55eae9](https://github.com/pragma-sh/pragma/commit/a55eae9056e6bd8d773d26a8d52801384f73aaf0))


### Bug Fixes

* **ai-helpers:** adapt built-in AI to Codex model and subscription changes ([09af64e](https://github.com/pragma-sh/pragma/commit/09af64e572d576401fd4d3760ce133e980e820d5))
* **ai-helpers:** adapt built-in AI to Codex model and subscription changes ([8c3eea3](https://github.com/pragma-sh/pragma/commit/8c3eea3a18d9e262fc86b65d70d3dc7bf71f1b94))
* keep Codex status current and restore question and computer-use alerts ([7d34c13](https://github.com/pragma-sh/pragma/commit/7d34c133a5339914aff1ca054a19f4a84c08311a))
* keep Codex status current and restore question and computer-use alerts ([bdf005f](https://github.com/pragma-sh/pragma/commit/bdf005fc578af682185369acff20aa65dbf2e49f))

## [1.9.1](https://github.com/pragma-sh/pragma/compare/www-v1.9.0...www-v1.9.1) (2026-12-11)


### Bug Fixes

* **pragma-server:** stop the host server crashing and recover from failed sidecars ([14d21ec](https://github.com/pragma-sh/pragma/commit/14d21ecabc2b4fabed06f07e1aba968cda869671))
* **pragma-server:** stop the host server crashing and recover from failed sidecars ([4883289](https://github.com/pragma-sh/pragma/commit/48832893f60ae80c6c47438c4b80d0db4bd7534c))

## [1.9.0](https://github.com/pragma-sh/pragma/compare/www-v1.8.0...www-v1.9.0) (2026-11-28)


### Features

* **pragma-server:** hand a launch's selection to the watcher started with it ([bf4b440](https://github.com/pragma-sh/pragma/commit/bf4b4401aa49ff492f9ee9505e54c0cef641eb4d))
* **pragma:** add fix all and commit-and-push to review fix dialogs ([a35fe14](https://github.com/pragma-sh/pragma/commit/a35fe14f8ea80e17fef835d8f5f3ff242dce52b6))
* **pragma:** add Fix all and commit-and-push to review fix dialogs ([e54e589](https://github.com/pragma-sh/pragma/commit/e54e58961e964eafa802f80a51530af5a1a041c2))


### Bug Fixes

* **computer:** give dev/ad hoc helper a distinct macOS bundle identity ([9e52663](https://github.com/pragma-sh/pragma/commit/9e52663fd2178a485004ccd78121c128af888ab8))
* **computer:** give the dev helper a distinct bundle identity ([9efee56](https://github.com/pragma-sh/pragma/commit/9efee5659a8468836a364cc1361d07e9cd84f409))
* **pragma:** harden CI watches against stale merges, polls, and project switches ([8545994](https://github.com/pragma-sh/pragma/commit/8545994fe8aac6f5579d4f86fc29b57c042dcce4))

## [1.8.0](https://github.com/pragma-sh/pragma/compare/www-v1.7.0...www-v1.8.0) (2026-11-23)


### Features

* **pragma:** add global lifecycle scripts ([ccff899](https://github.com/pragma-sh/pragma/commit/ccff89949f35a79dd5380d4625582e40711de965))

## [1.7.0](https://github.com/pragma-sh/pragma/compare/www-v1.6.0...www-v1.7.0) (2026-11-21)


### Features

* **antigravity-plugin:** add Google Antigravity (agy) integration ([9f6b8aa](https://github.com/pragma-sh/pragma/commit/9f6b8aa7d0ff2651f7ff555dd417fe975d9ed02c))

## [1.6.0](https://github.com/pragma-sh/pragma/compare/www-v1.5.0...www-v1.6.0) (2026-11-18)


### Features

* **omp-plugin:** add the Oh My Pi integration ([9c3bc6b](https://github.com/pragma-sh/pragma/commit/9c3bc6bed5517667cc339dd1d923a4611623226d))
* **omp-plugin:** add the Oh My Pi integration and share Pi's reporter with forks ([0cd813e](https://github.com/pragma-sh/pragma/commit/0cd813e1fae9308b165dbdfd8cd55a49a2e6d107))
* **plugin:** add worktree section and badge count contributions ([93c6c4d](https://github.com/pragma-sh/pragma/commit/93c6c4dac00acf39b2a57057b07f114ccb3c240a))
* **pragma:** show worktree row sections in the sidebar ([92ad2ad](https://github.com/pragma-sh/pragma/commit/92ad2ad727d97add72b2686dbb58c6034a4ca577))
* **pragma:** show worktree sections and PR CI status in the sidebar ([8155714](https://github.com/pragma-sh/pragma/commit/815571448ea5c8383bca97c3151ea6be692cc00a))
* **pragma:** watch and fix failing CI checks on pull requests ([1e14472](https://github.com/pragma-sh/pragma/commit/1e14472071eee95c72cbd26fca97853c440b1cba))


### Bug Fixes

* **ipc:** preserve replies after macOS disconnect ([32fb57b](https://github.com/pragma-sh/pragma/commit/32fb57b587fd5a9818ee51b4f0d846d11fd0a41d))
* **ipc:** preserve replies after macOS socket disconnect ([33bb74a](https://github.com/pragma-sh/pragma/commit/33bb74a63fff9bc2b59ef21e080fca29eb90640e))
* **platform:** keep Windows server sockets owner-only without opening them ([b8127ce](https://github.com/pragma-sh/pragma/commit/b8127ce63ca806ba81beecf5afbae25c42a2e81b))
* **platform:** keep Windows server sockets owner-only without opening them ([009b139](https://github.com/pragma-sh/pragma/commit/009b139cf5f4979beb27c6aa5ddabcb12679835c)), closes [#212](https://github.com/pragma-sh/pragma/issues/212)

## [1.5.0](https://github.com/pragma-sh/pragma/compare/www-v1.4.0...www-v1.5.0) (2026-10-30)


### Features

* **agents:** restore interrupted agent sessions ([af35a59](https://github.com/pragma-sh/pragma/commit/af35a59337f956ad308ade261028bea6bf6884fa))
* **agents:** restore interrupted agent sessions ([6daf5c6](https://github.com/pragma-sh/pragma/commit/6daf5c62f4edcb5e3f3d81173cf745b0fa7316ed))
* **computer:** add computer use — agent control of desktop apps across the stack ([9f56035](https://github.com/pragma-sh/pragma/commit/9f56035729e37c7372052abb37af0a098adb3746))
* **computer:** add tasks and Windows support ([ab50c12](https://github.com/pragma-sh/pragma/commit/ab50c1230ce4b1d8490988456f01b09b0beb7fb5))
* **opencode-plugin:** support the OpenCode v2 plugin API, accounts, and usage ([4185f14](https://github.com/pragma-sh/pragma/commit/4185f14c1b3b89a2f796848aac03079df78ad6e7))
* **plugin:** add suggested draft providers ([438de7e](https://github.com/pragma-sh/pragma/commit/438de7e1ed8b39e65689d9470c3da1c9d14633c8))
* **pragma:** rebuild the agent board on live worktrees and suggestions ([839054c](https://github.com/pragma-sh/pragma/commit/839054c24f02f2e0c1ba6bafd956f5bb335bdb46))
* **www:** update landing page for computer use and the live board ([47a482b](https://github.com/pragma-sh/pragma/commit/47a482bfa9c8d5f8fa9f19b4b9f3168a6f278803))
* **www:** update the landing page for computer use and the live board ([676f70a](https://github.com/pragma-sh/pragma/commit/676f70a3e67a60e8ea9f74974ff89278a5712c7c))


### Bug Fixes

* **computer:** close capture, retarget, and session-end gaps ([8bd450a](https://github.com/pragma-sh/pragma/commit/8bd450ae5c4fee638a6c1b7520481bbf1802bfb9))
* **computer:** detect Windows takeover from physical input only ([cb8cf38](https://github.com/pragma-sh/pragma/commit/cb8cf38f80c2bc1765991b50cbc415f46113efa0))
* **computer:** make the macOS helper its own permission identity ([dedea83](https://github.com/pragma-sh/pragma/commit/dedea836eaeb9f8102117c286f448519a036f378))
* merge main and repair CI checks ([74bae31](https://github.com/pragma-sh/pragma/commit/74bae319ba4157c1f964993bb6054a2eb526c302))
* **pragma:** keep computer use in-app and survive borderless windows ([092839b](https://github.com/pragma-sh/pragma/commit/092839b7e1496e63a9e141581c0702196aabae76))
* **pragma:** restore the Linux native Window menu ([55659ac](https://github.com/pragma-sh/pragma/commit/55659ac7d324e925edfb2a8947eb1abe5349aec0))
* **scratchpad:** retain interactive state ([c0d2697](https://github.com/pragma-sh/pragma/commit/c0d2697840721e22a65c730d34321d196e3196c4))
* **scratchpad:** retain interactive state ([9aace1d](https://github.com/pragma-sh/pragma/commit/9aace1d4b2f91a80c681b67d0d106fc914266fb3))
* **www:** restore the full-height agent board video on the landing page ([7496624](https://github.com/pragma-sh/pragma/commit/7496624f65b07f6cb5fb1e511a123f1ac6749752))

## [1.4.0](https://github.com/pragma-sh/pragma/compare/www-v1.3.0...www-v1.4.0) (2026-10-17)


### Features

* **www:** add region-scoped analytics consent ([b2dbcb0](https://github.com/pragma-sh/pragma/commit/b2dbcb0a2ee4746370c53478a8071d09e9bac1c2))
* **www:** add region-scoped analytics consent ([e47d732](https://github.com/pragma-sh/pragma/commit/e47d73254511ec376a2b4248c5a12f414baf4c55))

## [1.3.0](https://github.com/pragma-sh/pragma/compare/www-v1.2.0...www-v1.3.0) (2026-10-10)


### Features

* **pragma-go:** host-owned terminals, scripts, accounts, and commit/PR for the mobile client ([af59a78](https://github.com/pragma-sh/pragma/commit/af59a78ca108d6c07258529d4d7d6fe0977cfd4c))
* **pragma:** add Pragma Mini windows ([56f284f](https://github.com/pragma-sh/pragma/commit/56f284fadb86276f64f263b80943943509f8ab09))
* **pragma:** add Pragma Mini windows ([0bcf311](https://github.com/pragma-sh/pragma/commit/0bcf311aa3c176dfb4ebab965f2b39c1508b520d))
* **pragma:** post-update success screen, markdown release notes ([f2858b3](https://github.com/pragma-sh/pragma/commit/f2858b3ff28a9bcb73fe0683ba62be3086a5f1a5))
* **pragma:** post-update success screen, markdown release notes ([70eba38](https://github.com/pragma-sh/pragma/commit/70eba38c9b70267ecdf251dab71d88aad6052529))
* **www:** add an RSS feed for the blog ([8eb493f](https://github.com/pragma-sh/pragma/commit/8eb493f4799906ff3d2581ce81a7d89f06c66874))
* **www:** add the Pragma Go landing page ([64f8a7b](https://github.com/pragma-sh/pragma/commit/64f8a7b0ca0dd11b20fdef8ef5d0c9d63721ef9b))
* **www:** announce Pragma 1.3 and add the blog RSS feed ([ad076c4](https://github.com/pragma-sh/pragma/commit/ad076c4755ce657b38419d447a02f3ab8a3ef243))
* **www:** update the home page for Pragma 1.3 ([d528d48](https://github.com/pragma-sh/pragma/commit/d528d487eadce8c00470866fd1047fdc239faec5))

## [1.2.0](https://github.com/pragma-sh/pragma/compare/www-v1.1.0...www-v1.2.0) (2026-10-03)


### Features

* account providers for agent plugins ([0cc8bc6](https://github.com/pragma-sh/pragma/commit/0cc8bc687b7d9640897ab6c63bf34a60fc2172d1))
* agent launch options, prompt context, and pre-launch commands ([3d78519](https://github.com/pragma-sh/pragma/commit/3d785196198bed56a25e6261423a136ae0859030))
* **ci:** ship Pragma Go releases as OTA updates by fingerprint; deploy:www publishes www merges ([972ca88](https://github.com/pragma-sh/pragma/commit/972ca8822ba21dfebdf61ed5c2f27a46baffeb5b))
* **pragma:** add AI merge-conflict resolution to the PR view ([6bfae45](https://github.com/pragma-sh/pragma/commit/6bfae4546a7b7d575126046d7433fe3a7e396d09))
* **pragma:** add AI merge-conflict resolution to the PR view ([60d30b2](https://github.com/pragma-sh/pragma/commit/60d30b2d7468718ffa330d6ce7bb79819ddd6429))
* **pragma:** add Auto mode — System 1 models pick the agent, model, and effort ([a299628](https://github.com/pragma-sh/pragma/commit/a299628b45904d5a656b7e3a40900db1c6bf4fde))
* **pragma:** add detailed sidebar worktree rows ([a484729](https://github.com/pragma-sh/pragma/commit/a4847295063f13e201867841ee17f65e851ea44c))
* **pragma:** add detailed sidebar worktree rows with agent progress, PRs, and git activity ([b35bac5](https://github.com/pragma-sh/pragma/commit/b35bac5bff2ce2145544fa4553615f26faf0095c))
* **pragma:** export scratchpads as standalone offline HTML ([ab4c167](https://github.com/pragma-sh/pragma/commit/ab4c1671c90a8e19af42223505092be7e4af9ea1))
* **pragma:** show System 1 agent progress in the sidebar ([2568f4c](https://github.com/pragma-sh/pragma/commit/2568f4c8b457a4a3302245c98f9df44c123053db))
* **www:** deploy merges labelled deploy:www to production ([62a56be](https://github.com/pragma-sh/pragma/commit/62a56be80c1b7fb73522366650fb7a369ada6dae))


### Bug Fixes

* **accounts:** keep swapped credentials consistent across failures ([5c441ab](https://github.com/pragma-sh/pragma/commit/5c441ab6d473bdde127f092ef0f8f8cde2195831))
* **pragma:** harden AI merge-conflict resolution ([89a27f0](https://github.com/pragma-sh/pragma/commit/89a27f0bf4775d57243ce8f80ba65dc0b7fa0bb9))

## [1.1.0](https://github.com/pragma-sh/pragma/compare/www-v1.0.0...www-v1.1.0) (2026-09-26)


### Features

* build and ship Windows ARM64 natively ([8f02e2a](https://github.com/pragma-sh/pragma/commit/8f02e2a48577be54b8e187c65dbc7d43be1f6045))
* **pragma-go:** remember previous connections for one-tap reconnect ([69c5172](https://github.com/pragma-sh/pragma/commit/69c517252fd4b45ac09b49a981fe9472c50ed234))
* **pragma-go:** remember previous connections for one-tap reconnect ([ef9381e](https://github.com/pragma-sh/pragma/commit/ef9381e59f57da793f8f4adb13e36e93bc2fc2fe))
* **pragma:** add Settings → Storage with treemap, cleanup, and reminders ([252a7a6](https://github.com/pragma-sh/pragma/commit/252a7a6c0321527d8bebe1bc18334bdfa39a245e))
* **pragma:** keep host awake while remote access is on ([e05cb97](https://github.com/pragma-sh/pragma/commit/e05cb971f3257d69c1f543316667d2473077248f))
* **pragma:** support projects without git ([7b6748b](https://github.com/pragma-sh/pragma/commit/7b6748b777f1cad493f960a95ba49a95c15099fa))
* **treemap:** extract treemap layout and palette into package ([8edc1b6](https://github.com/pragma-sh/pragma/commit/8edc1b69864ae16a1d6d6844159e6ec207d0a199))
* **www:** add blog index, post pages, and sitemap entries ([1612d87](https://github.com/pragma-sh/pragma/commit/1612d872e0235c5a0a1100ac7da70a154709513a))
* **www:** add blog with Fumadocs collection, index, and post pages ([f837b44](https://github.com/pragma-sh/pragma/commit/f837b443e531d2781ba0bbb13cc15b51642dd9de))
* **www:** add downloads page with Windows ARM64 support ([73a3fc8](https://github.com/pragma-sh/pragma/commit/73a3fc8cf917b2da789bd50343dda3ae3428d791))
* **www:** add storage manager card to homepage bento [skip ci] ([e82700a](https://github.com/pragma-sh/pragma/commit/e82700a0b64f53ebb0053c94ef526f36f0046c91))
* **www:** add storage-manager release post with blog tags ([c5ec164](https://github.com/pragma-sh/pragma/commit/c5ec16495e4b18c0a0b30ff88e0071d2e477dc64))


### Bug Fixes

* **pragma-go:** harden saved hosts and push revocation ordering ([164fc6e](https://github.com/pragma-sh/pragma/commit/164fc6e421972557c9a60d1668a5c82c194e086e))
* **pragma:** harden plain-project git init and file deletes ([a63a246](https://github.com/pragma-sh/pragma/commit/a63a2461f3f387779d39828bce331026a22e586f))
* review pane scrolling, background worktree launches, and plugin status ([0a422d7](https://github.com/pragma-sh/pragma/commit/0a422d740929fabba8b890095ed529bb73ef6c15))
* review pane scrolling, background worktree launches, and plugin status ([4aabc82](https://github.com/pragma-sh/pragma/commit/4aabc82d9023c5522b67c5329344c870b22f5d7b))
* **www:** address blog review feedback ([981adf5](https://github.com/pragma-sh/pragma/commit/981adf5f08ac48a16fa7ba42968572072e761c66))
* **www:** pass blog pre-push audit ([771af35](https://github.com/pragma-sh/pragma/commit/771af35b00e9d4a09c94405013f576aeeb24ae51))

## [1.0.0](https://github.com/pragma-sh/pragma/compare/www-v0.2.0...www-v1.0.0) (2026-09-22)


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
* prepare the 1.0.0 release ([62e7015](https://github.com/pragma-sh/pragma/commit/62e7015e3f3047c038f104c81f65a0be1d698dbb))
* **prime-agent-plugin:** release 1.0.0 ([99ed197](https://github.com/pragma-sh/pragma/commit/99ed1973554fbb031d05c509962293250effe8b3))
* **scratchpad-contract:** release 1.0.0 ([11c8940](https://github.com/pragma-sh/pragma/commit/11c8940c737c93338297efc0457bcbe9198a47b4))
* **scratchpad-viewer:** release 1.0.0 ([ca73b50](https://github.com/pragma-sh/pragma/commit/ca73b506da951fe8a322ba0d8bd62b8902652052))
* **scratchpad:** release 1.0.0 ([3e62add](https://github.com/pragma-sh/pragma/commit/3e62addbadfbce95b1a06ed31ef38c2ad37aa778))
* **sdk:** release 1.0.0 ([986c126](https://github.com/pragma-sh/pragma/commit/986c12692988b3e994312e27ba48cb8ac65eec4d))
* **sidecar-kit:** release 1.0.0 ([6d78ea4](https://github.com/pragma-sh/pragma/commit/6d78ea417d45b6a26d7cbcbfef67fc4746301cac))
* **watcher-kit:** release 1.0.0 ([d5a2cb5](https://github.com/pragma-sh/pragma/commit/d5a2cb5c06f34498f21a05a834465845671bb04f))
* **watcher:** release 1.0.0 ([954aafd](https://github.com/pragma-sh/pragma/commit/954aafda979c6b669ab5c072f5b0aa0539cf2a96))
* **www:** add download page and prepare the 1.0.0 release ([d8658d1](https://github.com/pragma-sh/pragma/commit/d8658d1860a1fd919b8d54c5139c17d4a71c91e0))
* **www:** release 1.0.0 ([1d5ff6c](https://github.com/pragma-sh/pragma/commit/1d5ff6c4265b47b4ab711da625d62c745f7a2548))

## [0.2.0](https://github.com/pragma-sh/pragma/compare/www-v0.1.0...www-v0.2.0) (2026-09-22)


### Features

* **pragma:** install restart updates in place and relaunch ([2b82c6d](https://github.com/pragma-sh/pragma/commit/2b82c6d697e239b5d59d8772bcd74075867c5d94))

## 0.1.0 (2026-09-20)


### Features

* **plugin-registry:** add official registry and gallery ([057d6f9](https://github.com/pragma-sh/pragma/commit/057d6f9d4bb35b24e4cc115b57c35c994162dccc))
* **pragma-go:** add browser client ([e9942a2](https://github.com/pragma-sh/pragma/commit/e9942a25f5f5104977874fa4464a9d8185119b34))
* **pragma-go:** prepare the iOS build for App Store submission ([82ddd0f](https://github.com/pragma-sh/pragma/commit/82ddd0f5088ec300675391babfdd5f3b54a7abaf))
* **pragma:** add plugin install and update flows ([d77b90a](https://github.com/pragma-sh/pragma/commit/d77b90a196c90489e223b30a7301ce2aa262a56a))
* **pragma:** nest plugin settings pages under the Plugins list ([e43b0c0](https://github.com/pragma-sh/pragma/commit/e43b0c0e020b4ac95ff58af12128fac2e9346ef3))
* **pragma:** nest plugin settings pages under their plugin ([8c5eac3](https://github.com/pragma-sh/pragma/commit/8c5eac3927a9b68c6fcef1b6a6bcb15b4250c512))
* **release:** add signed desktop updates ([7cccb68](https://github.com/pragma-sh/pragma/commit/7cccb689ebfe930c6dec82513b8d4994e272ead8))
* **www:** add competitor comparison pages and data ([187c469](https://github.com/pragma-sh/pragma/commit/187c469db33ba590e1225c4d5c4418e0f5879934))
* **www:** add docs chrome and markdown helpers ([47c4338](https://github.com/pragma-sh/pragma/commit/47c4338d7a5faa7997a98bcb524c1be30dce270f))
* **www:** add launch film and remotion pipeline ([3390c2a](https://github.com/pragma-sh/pragma/commit/3390c2ac02a7a5eb549e9074c64e472d202db07d))
* **www:** add marketing and docs site app ([6383e05](https://github.com/pragma-sh/pragma/commit/6383e0528afe1664aa756e3ebe06ff991c622509))
* **www:** add support page and request form ([5651007](https://github.com/pragma-sh/pragma/commit/5651007a730b465407af2c595c931fe6d60a3b64))
* **www:** add support page and request form ([78a9b23](https://github.com/pragma-sh/pragma/commit/78a9b23ec9ff2b9e4c5b550a000ced9a2a1e530a))
* **www:** add the marketing and docs site app ([a05e532](https://github.com/pragma-sh/pragma/commit/a05e53272be20aa53e1e83c289383db0b923e757))
* **www:** add theme-aware marketing chrome ([6c0ac3d](https://github.com/pragma-sh/pragma/commit/6c0ac3d0d40855760accfc9001ff5590b05cfd12))
* **www:** polish launch film ([f9f88d9](https://github.com/pragma-sh/pragma/commit/f9f88d9da7bb411454b28f719270386da958fb3a))
* **www:** rebuild the marketing site ([f379fbf](https://github.com/pragma-sh/pragma/commit/f379fbf3f47d7b1c7b6424db7c38222931a2d2a4))
* **www:** refresh site nav and plugin gallery ([3badcf4](https://github.com/pragma-sh/pragma/commit/3badcf46ce88ff73b862043df7da4524fec46685))


### Bug Fixes

* **ci:** clear pre-push quality gate ([6612ea0](https://github.com/pragma-sh/pragma/commit/6612ea025eebc8e160cf6796e3844ac2848163b7))
* **ci:** clear release fallow gate ([e157f93](https://github.com/pragma-sh/pragma/commit/e157f93ba8cfc82da96615b847ba7d72f175d2d3))
* **ci:** stabilize test build pipeline ([99c6442](https://github.com/pragma-sh/pragma/commit/99c644264a152a145ceaf1c7b475ee75d81c3e33))
* **constants:** gate mobile pairing on a dedicated gateway API version ([8b60ea3](https://github.com/pragma-sh/pragma/commit/8b60ea38daae7cbd0331ed11bbb4641437c8b33f))
* **release:** close the three review findings on the release prep ([166716f](https://github.com/pragma-sh/pragma/commit/166716f7e58d5eb759043605b3fd613d6f2370ce))
* **www:** address support-form review findings ([e26a23b](https://github.com/pragma-sh/pragma/commit/e26a23bcbe55abf7cbbac449194d3f53b68d5857))
* **www:** correct worktree migration claim, add missing JSDoc ([09d53fe](https://github.com/pragma-sh/pragma/commit/09d53fed016f1e5c40f29fa0af2f7dd08f086739))
* **www:** move launch film to README ([2787a33](https://github.com/pragma-sh/pragma/commit/2787a336403f0e0b246cc2640e50a4a8076306bc))
* **www:** use text token and lazy-load landing videos ([bdda055](https://github.com/pragma-sh/pragma/commit/bdda055595991478c364f95faeea5e39668d05fd))
