# stackrig (`strig`)

CLI that runs Coolify-generated compose stacks without Coolify. See `strig help`.

## Install (Homebrew)

```sh
brew tap tschuba/tap
brew install stackrig   # prebuilt binary (macOS/Linux, arm64/x86_64)
brew upgrade stackrig   # update
```

## Terminal UI

Run `strig` without arguments in a terminal (in the homelab repo or with `STRIG_HOME`) for a read-only dashboard:
tabs Stacks, Drift, Doctor, Outdated, Hosts. `Tab`/`1`–`5` switch, `/` filters, `s` sorts (problems first / name), `r` refreshes from the hosts, `a` auto-refreshes (30 s), `t` dark/light theme, `v`/`d` toggle stacks/services and details, `g`/`G`/`PgUp`/`PgDn` navigate, `u` / `U` (Outdated tab) open the update wizard (`m` includes major updates; `s` toggles a whole stack; `R` reloads without the 10-minute registry cache) for the selected row / all rows shown (select images, choose files/commit/branch, confirm; runs `strig update`, never deploys), `?` shows all keys, `q` quits. The mouse works too (wheel, click tabs and rows). `NO_COLOR` turns colours off.
Without a terminal, `strig` prints help. Build without it: `cargo build --no-default-features`.

## Stacks behind Coolify's Traefik (inner Traefik)

Run strig stacks on another host (or next to Coolify) and let Coolify's Traefik forward their domains to one inner Traefik.
On the stack host (or with `--host <host>`) run `strig coolify proxy up --trust <coolify-ip>`: it starts the inner Traefik on port 8080
(label `stackrig.proxy=true`; `--trust` = address Coolify's Traefik connects from, so `X-Forwarded-Proto` survives).
While that container exists, `render`/`up` emit one plain `http` router per service (no TLS, certresolver or redirect:
Coolify's Traefik terminates TLS); `STRIG_BEHIND_PROXY=1|0` forces the mode. Untested against a real setup.

Then `strig coolify proxy route <stack-dir> --coolify-host <coolify-host> --host <stack-host>` writes `stackrig-<stack>.yaml` into Coolify's Traefik (see `strig coolify proxy route --help`).

## Releases

Versioning is automated with [release-please](https://github.com/googleapis/release-please).

- Commits and PR titles must follow [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `feat!:`). `ci:`/`chore:`/`docs:` do not trigger a release.
- Only squash merges are allowed; the PR title becomes the commit message. The `pr-title` workflow enforces the format.
- Every push to `master` updates a release PR (version bump in `Cargo.toml`, changelog). Merging it creates the tag and GitHub release, builds `strig` for macOS and Linux (arm64, x86_64), attaches the tarballs, and updates the Homebrew formula in `tschuba/homebrew-tap` (needs the `TAP_TOKEN` secret, [setup](https://github.com/tschuba/homebrew-tap#token-setup-maintainers)).

## Repo settings

`scripts/repo-settings.sh` applies merge settings, workflow permissions and branch protection via `gh api`. The `repo-settings` workflow runs it when the script changes, weekly, and on manual dispatch.

It needs the secret `REPO_SETTINGS_TOKEN`: a fine-grained PAT limited to this repo with **Administration: Read and write** (Metadata: Read is implied). Set it with `gh secret set REPO_SETTINGS_TOKEN`. The token expires; renew it when the weekly run fails.
