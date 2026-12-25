# Changelog

## [2.3.0](https://github.com/tschuba/stackrig/compare/v2.2.1...v2.3.0) (2026-12-25)


### Features

* **tui:** m and R cancel a running Outdated load and restart it ([#22](https://github.com/tschuba/stackrig/issues/22)) ([32fa669](https://github.com/tschuba/stackrig/commit/32fa66952b51cd70ac905863da285b17084d759d))

## [2.2.1](https://github.com/tschuba/stackrig/compare/v2.2.0...v2.2.1) (2026-12-21)


### Bug Fixes

* **tui:** outdated tab checks deployed images; keep major hint when update unavailable ([#19](https://github.com/tschuba/stackrig/issues/19)) ([ae37ffb](https://github.com/tschuba/stackrig/commit/ae37ffb2432b5910dd4303eb8a3dc797785a446e))

## [2.2.0](https://github.com/tschuba/stackrig/compare/v2.1.0...v2.2.0) (2026-12-18)


### Features

* **tui:** update wizard for the Outdated tab ([#18](https://github.com/tschuba/stackrig/issues/18)) ([adb5fce](https://github.com/tschuba/stackrig/commit/adb5fce687c9056bedd738e6696f39664868050e))
* **update:** one branch per run, no deploy; add deploy --wait ([177f142](https://github.com/tschuba/stackrig/commit/177f1423ffd7962805da4ecd5012b0f616519904))

## [2.1.0](https://github.com/tschuba/stackrig/compare/v2.0.0...v2.1.0) (2026-12-07)


### Features

* **tui:** auto-refresh toggle and responsive layout ([94fe5b7](https://github.com/tschuba/stackrig/commit/94fe5b719a4c5fd37b47f2a75340cdb107b54ce4))
* **tui:** dark/light theme toggle ([cee9fb0](https://github.com/tschuba/stackrig/commit/cee9fb0dd4e51c95204f4c56f42328407058f263))
* **tui:** hosts tab ([7f416e0](https://github.com/tschuba/stackrig/commit/7f416e0d9dfac4af5acb17fc1991c9957d7ac937))
* **tui:** mouse support (wheel, click tabs and rows) ([3023074](https://github.com/tschuba/stackrig/commit/302307437b3c37b7a11862dcd6abb1fa0a266425))
* **tui:** sorting, zebra rows, host colours, NO_COLOR, better empty states and host errors ([36b3d96](https://github.com/tschuba/stackrig/commit/36b3d96e9de221df54cf1dd176142582a6638530))
* **tui:** tab badges, rounded panels, status symbols, help overlay, more navigation keys ([5032a5f](https://github.com/tschuba/stackrig/commit/5032a5fcd708bd817f11f0d12b67c2a2514101a4))


### Bug Fixes

* **tui:** outdated tab passes --all ([1155b72](https://github.com/tschuba/stackrig/commit/1155b72dc5bda6ff36064f3373f62f428cc31c2b))

## [2.0.0](https://github.com/tschuba/stackrig/compare/v1.2.0...v2.0.0) (2026-12-04)


### ⚠ BREAKING CHANGES

* **cli:** drop the 'move' alias of mv
* **cli:** unify host options (--host = stack host, --coolify-host = Coolify host)
* **cli:** fold coolify migrate into import --secrets, route into proxy route
* **cli:** split update into update, outdated and pin

### Features

* **cli:** add 'strig completions &lt;shell&gt;' ([8b8d807](https://github.com/tschuba/stackrig/commit/8b8d807d9bfaf02fdd62be4b04134c753b3dba0c))
* **cli:** drop the 'move' alias of mv ([06e3556](https://github.com/tschuba/stackrig/commit/06e3556d0e75ab2a7c2e2e5212ef3e3b59453b91))
* **cli:** fold coolify migrate into import --secrets, route into proxy route ([557d08e](https://github.com/tschuba/stackrig/commit/557d08ed24b1524fc69de6b526b3849cb1a0a667))
* **cli:** render/doctor --all takes an optional root (default .) ([36d898b](https://github.com/tschuba/stackrig/commit/36d898bc551259ac56bc020376cc7f352122f87a))
* **cli:** split update into update, outdated and pin ([501f11a](https://github.com/tschuba/stackrig/commit/501f11a5a080a36dd1ec85d6ca9d6675e301e4fd))
* **cli:** unify host options (--host = stack host, --coolify-host = Coolify host) ([cf34be8](https://github.com/tschuba/stackrig/commit/cf34be8a94b7a289186379bbd8113f6137c41f31))
* drift --json and outdated --json ([de70693](https://github.com/tschuba/stackrig/commit/de70693afca46f0724401e9a44ca8cd608c749c2))
* **ls:** add --json ([a3c1d3e](https://github.com/tschuba/stackrig/commit/a3c1d3ecc9177942299aa9b884b98448b9cf3716))
* terminal UI when running strig without arguments ([#15](https://github.com/tschuba/stackrig/issues/15)) ([a578669](https://github.com/tschuba/stackrig/commit/a578669719d0d16d1272967c1957b825712fdc9f))

## [1.2.0](https://github.com/tschuba/stackrig/compare/v1.1.0...v1.2.0) (2026-12-02)


### Features

* **deploy:** add --remove-orphans flag ([048dee7](https://github.com/tschuba/stackrig/commit/048dee7b3005f59a6a39cebabf04ccaa461ed547))
* **update:** refine update modes and help output ([728f850](https://github.com/tschuba/stackrig/commit/728f85092c88765c43bfd15d273e1c20c1646d34))

## [1.1.0](https://github.com/tschuba/stackrig/compare/v1.0.0...v1.1.0) (2026-11-27)


### Features

* strig env, update --include/--exclude/--deploy, variable image tags ([#8](https://github.com/tschuba/stackrig/issues/8)) ([2e1324a](https://github.com/tschuba/stackrig/commit/2e1324a5776b53e8cfd073f519ef91da7e13c780))
* **update:** add --commit, --branch, --single-branch, --push and --pr ([#10](https://github.com/tschuba/stackrig/issues/10)) ([c9973e2](https://github.com/tschuba/stackrig/commit/c9973e2ea5c51023c4f16b8cacf9515de7c35b0e))
* **update:** add --outdated and --deployed ([#11](https://github.com/tschuba/stackrig/issues/11)) ([849c8d6](https://github.com/tschuba/stackrig/commit/849c8d6bcf70a7e3448fa2075ceb84cee390ce62))


### Bug Fixes

* **update:** one header and shared column widths for all modes ([#12](https://github.com/tschuba/stackrig/issues/12)) ([9afe2e3](https://github.com/tschuba/stackrig/commit/9afe2e399801b1d2ecd01cbeb12438c88396a0c3))

## [1.0.0](https://github.com/tschuba/stackrig/compare/v0.2.0...v1.0.0) (2026-11-25)


### ⚠ BREAKING CHANGES

* `strig import|migrate|proxy|route` and `strig move coolify` no longer work; use `strig coolify import|migrate|proxy|route|move`.

### Features

* add new, add, domain and mv for homelab stacks ([ad3a38d](https://github.com/tschuba/stackrig/commit/ad3a38d08804c3277bb1078cec15fa3bb07c7587))
* move Coolify commands under `strig coolify` ([977da5f](https://github.com/tschuba/stackrig/commit/977da5f34b0599d8e65e5b0f45d954f321b6e94f))

## [0.2.0](https://github.com/tschuba/stackrig/compare/v0.1.0...v0.2.0) (2026-11-25)


### Features

* add --only to import/migrate for partial Coolify migration ([#1](https://github.com/tschuba/stackrig/issues/1)) ([72bda8f](https://github.com/tschuba/stackrig/commit/72bda8f429a91c78678da592a8b88ecbc050b152))
* add `move coolify` to migrate one service/app in one go ([#4](https://github.com/tschuba/stackrig/issues/4)) ([8b34360](https://github.com/tschuba/stackrig/commit/8b3436054c14f5d6784159e158b5dde7ca286685))
* add homelab ops commands (ls, drift, deploy, update) ([#5](https://github.com/tschuba/stackrig/issues/5)) ([c9ea06f](https://github.com/tschuba/stackrig/commit/c9ea06fbc0a7c00ad2e52ec35cc3bda4c97a6678))
* build multi-platform binaries and update Homebrew tap on release ([#6](https://github.com/tschuba/stackrig/issues/6)) ([0d3a29f](https://github.com/tschuba/stackrig/commit/0d3a29fd926244012cb84fd47a9b89f72a1a28f7))
* route stacks behind Coolify's Traefik via an inner Traefik ([#3](https://github.com/tschuba/stackrig/issues/3)) ([952ddba](https://github.com/tschuba/stackrig/commit/952ddba75f764dceede57d73edc49dee70d1d9e8))
