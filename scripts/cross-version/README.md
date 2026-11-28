# Cross-version check

`run.sh` runs the released PathKeep versions and this one on data folders the other wrote, on Linux, from the packages people install. In `docs/plan/` it is called C10, and `docs/architecture/archive-compatibility.md` ("What is proven") records what its runs showed.

It needs the released packages and a release build, so it is not part of `bun run check`. Run it before a release, on the build that will be released.

## What it proves

1. The released versions make archives with their own backup, and this version's package opens them as an update would. The first open brings the archive up: the stamp, the two agent-history stores, nothing of the bring-up left over, every visit kept, every doctor check passed. A backup into the upgraded archive works, and a later open changes nothing but the owner lock and Insights.
2. The released versions refuse the archive this version upgraded, and leave it as it was. Their worker commands fail, their desktop app stops, and no archive file changes but the owner lock and the `stronghold-salt.txt` v0.4.0 adds (see "How to read the result").
3. The same holds for archives this version makes itself, plaintext and encrypted.
4. The released versions refuse this version's move file at the check and keep their own archive.

The released versions are the ones in `releases.txt`: v0.4.0 and v0.5.0.

## Which build each step uses

| Step                                       | This version                                           | The released versions                                     |
| ------------------------------------------ | ------------------------------------------------------ | --------------------------------------------------------- |
| 3. Their archives, opened by this version  | the package `release:build` makes (distribution build) | their `.deb` from the GitHub release                      |
| 4. This version's own archives             | its debug app with the dev bridge                      | their `.deb`                                              |
| 5. This version's move file, given to them | its debug app with the dev bridge exports it           | their own debug apps with the dev bridge, built from tags |

The worker's command line cannot set up an archive or export one. Without someone at the window, the package cannot make an encrypted archive or a move file, so steps 4 and 5 use the debug build of the same checkout. A released version needs its dev bridge to be given a move file, and the dev bridge exists only in a debug build.

When the package comes from elsewhere (`--deb`, such as the Release workflow's artifact), run the script in a checkout of the commit the package was built from. The run fails when the package does not name the checkout's commit, because steps 4 and 5 would then test other code.

## What it needs

- Ubuntu 24.04 on x86_64, and `sudo`. The script installs its own system packages with apt: CI's build packages, Xvfb, D-Bus, gnome-keyring, ImageMagick, sqlite3, jq and unzip.
- Node 22.22.2 or later (or 24.15 or later), Bun 1.4.4 and rustup. `rust-toolchain.toml` picks the Rust version, the same one for all three versions.
- Network access to GitHub (the packages, and the released versions' source when the checkout lacks their commits), npm and crates.io.
- Disk and time. On a 4-vCPU machine whose checkout already held this version's debug build, a run took 1 h 45 min: 37 min for the release build, 12 to 15 min for each released version's debug build. The release build added 3.3 GB to `src-tauri/target/release`, and each released version's debug build took about 8 GB until its step deleted it. In a fresh clone, the first run also builds this version's debug app (12 GB in `var/playwright/`). The run stops with a message when a step lacks space.

## Running it on a fresh Ubuntu 24.04 machine

```sh
sudo apt-get update && sudo apt-get install -y curl git unzip xz-utils
(cd /tmp && curl -fsSLO https://nodejs.org/dist/v22.22.2/node-v22.22.2-linux-x64.tar.xz &&
  curl -fsSL https://nodejs.org/dist/v22.22.2/SHASUMS256.txt |
  grep ' node-v22.22.2-linux-x64.tar.xz$' | sha256sum -c - &&
  sudo tar -xJf node-v22.22.2-linux-x64.tar.xz -C /usr/local --strip-components 1)
curl -fsSL https://bun.sh/install | bash -s bun-v1.4.4
curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
export PATH=$HOME/.bun/bin:$HOME/.cargo/bin:$PATH

git clone https://github.com/t41372/PathKeep && cd PathKeep
git checkout <the commit to check>
scripts/cross-version/run.sh
```

For the release, give it the package the Release workflow made, in a checkout of the same commit:

```sh
scripts/cross-version/run.sh --deb ~/PathKeep_0.6.0_amd64.deb
```

Over ssh, start it with `nohup scripts/cross-version/run.sh > cross-version.log 2>&1 &`; the run prints where its results are.

| Option               | What it does                                                                                                                                                                                                    |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--deb FILE`         | This version's package, already made. Without it the run makes one in this checkout with `bun run release:build --no-sign --bundles deb`, as the release flow makes an unsigned preview.                        |
| `--old-packages DIR` | A folder holding `PathKeep_<version>_linux_amd64.deb` for every version in `releases.txt`. Without it they are downloaded from the GitHub releases. Either way their SHA-256 must be the one in `releases.txt`. |
| `--out DIR`          | Where the results go. Default: `artifacts/cross-version/<UTC time>/`.                                                                                                                                           |
| `--now MS`           | The synthetic browsers' "now", in milliseconds since 1970. Pass the one in an earlier run's `fixture.json` to repeat that run's data.                                                                           |

## What it writes

- **The results**, in `artifacts/cross-version/<UTC time>/` or `--out`. This folder is not in git.
  - `RESULT.txt`: one line per check.
  - `run.log`: everything the run printed.
  - `fixture.json`: the synthetic browsers' seed, `now` and visit counts.
  - `this-version-pathkeep-*-identity.json`: what the package's two executables say about themselves.
  - `logs/`: for each command, its stdout, stderr and exit code; the archive's file digests before and after each step, and what changed; a screenshot of each desktop start; the Playwright log of each dev-bridge step.
  - One folder per dev-bridge step (`this-version-Encrypted/`, `this-version-Plaintext/`, `v0.4.0-given-the-move-file/`, …), with every bridge reply under `replies/` and what the step made: `made.json`, and the move file.
- **Scratch**, in `var/cross-version/`: the unpacked packages, the synthetic browsers, the data folders, the packaged apps' home, and each released version's source while it is built. Deleted when the run passes, kept when it fails.
- **In the checkout**: the package in `src-tauri/target/release/bundle/deb/` (not with `--deb`) and the debug build in `var/playwright/desktop-bridge/cargo-target/`. Both stay for the next run. Each released version's build is deleted as soon as its step is done.

Everything runs in one Xvfb display and one D-Bus session of its own. The packaged apps get their own home and XDG folders, and the session bus starts the Secret Service, if anything asks for it, in that home: a distribution build ignores the test keychain folder. The debug apps run the way the E2E suite runs them, with this account's home (cargo and bun live there). Their data folder, test keychain, browsers, Agent tool home and scheduler sandbox are folders of the run's own. No step reads this computer's browsers or Agent tools.

## The steps

1. **Inputs.** The released packages are downloaded or taken from `--old-packages`, checked against `releases.txt` and unpacked. The synthetic browsers come from `scripts/fixtures/synthetic-browsers.mjs`, seed 7, the same generator the E2E suite uses: two Chrome profiles and a Firefox profile, with dates relative to `now`.
2. **This version's package.** It is made, or taken from `--deb`, then unpacked. Both executables must say they are a distribution build, and the desktop must name the checkout's commit.
3. **The released versions' archives, opened by this version's package.** For each released version:
   - Its worker backs up the two Chrome profiles into an empty folder. The script writes that folder's `config.json` in the released version's own format; it is the one file the released version does not write.
   - This version's worker runs `doctor` on it. That first open must stamp the archive, add `archive/agent-history.db` and `derived/agent-history-read-model.db`, leave no `staging/creating-*` or `archive/.pk-install-v2.json`, keep the visit count and pass every doctor check.
   - This version's `backup` must work and find nothing new.
   - Another `doctor` may change only the owner lock and `derived/intelligence.db`.
   - Both released versions are then started on the upgraded archive. Their worker `ping`, `doctor`, `backup` and `backup --due-only` must fail, and their desktop app must exit within 30 seconds. No archive file may change but the allowed ones.
4. **This version's own archives.** This version's debug app makes an encrypted archive and a plaintext one, each backed up once. Plain SQLite must not read the encrypted history database and must count the plaintext one's visits. The encrypted one is also exported as a move file. Both released versions are started on each archive, as in step 3.
5. **This version's move file, given to the released versions.** For each released version, its source is taken at the commit `releases.txt` names, from this checkout's git or fetched from GitHub by its tag. Its own app is built with the dev bridge, makes an archive of its own and is given the move file. It must refuse the file at the check with "unsupported bundle format", and History must still count the same visits.

## How to read the result

Each line of `RESULT.txt` starts with `ok` (the check passed) or `FAIL` (it did not). An indented line is information. The last line is `PASS` or `FAIL (n)`. The exit status is 0 for a pass, 1 for a failure, and 2 when the run could not start: a wrong option, a missing tool, or apt failing.

Changed files are listed as `+path` (added), `-path` (removed) and `~path` (changed). Logs, crash reports, the schedule's logs and diagnostics are not archive content and are never compared. The run allows exactly these changes, all recorded in `archive-compatibility.md`:

- `~archive/.pk-owner.lock`, whenever a released version is started on an archive. The lock holds the pid of the last process that took it.
- `+stronghold-salt.txt`, from v0.4.0. It creates the file when it starts, and this version knows it.
- `~derived/intelligence.db`, on a later open by this version. That is Insights catching up; the file is made from the archive.

Any other change fails the step. The digests before and after each step are in `logs/` (`*.before` and `*.after`, or `*.manifest`), and what an open by this version changed is in `logs/*-upgrade.changes`.

The visit counts depend on the synthetic browsers and `now`, so they differ from run to run. What must hold is that they stay the same: the visits after an open equal the visits made.

What the released versions have said so far:

- A worker command exits 1: "PathKeep did not make its owner endpoint ready within 30 seconds". The owner it starts stops at the config.
- The desktop app exits 101: "parsing config json".
- The move file is refused with status 500: "unsupported bundle format 3".

A different message, exit status or set of changed files from a released version means this version changed what they see. Look into it before releasing.

## Adding a release

After a release, add its line to `releases.txt`: the version, `git rev-parse v<version>^{commit}`, and the `.deb` digest from the release's `SHA256SUMS` file. Then go through `allowed_on_refusal` in `run.sh` with what the new version does to a newer archive.

Step 3 expects an archive made by 0.4 or 0.5: no stamp, five stores, `config.json` in their format. A version that writes a stamped archive needs its own expectations there.

## What it does not prove

- That this version's package opens an encrypted archive a released version made. The package takes the password only at its window. `tests/e2e/upgrade-v05.spec.ts` opens v0.5.0's encrypted data folder with the debug build.
- That a released version's move file imports into this version. `upgrade-v05.spec.ts` covers that too.
- The foreground dialog, and Windows and macOS.
