# Releases

In Forgejo, open **Actions → release → Run workflow**, select `main`, and enter
`MAJOR.MINOR.PATCH` or leave it blank for the next unused patch version.
Entering the version `main` holds resumes an interrupted publication without
creating another version commit: from its immutable tag, or from its version
commit when the release stopped after the merge, before tagging.

The workflow waits for the required CI checks on the `main` commit it releases,
and stops unless both passed. It then updates both Cargo versions, creates and
merges a version PR, and publishes its immutable tag and Forgejo release.
[Distribution](design/distribution.md#releases) says which checks it runs and
what the notes hold. Dependent jobs then work from that exact tag. The bare
binaries `shoal-vX.Y.Z-<os>-<arch>` and `quay-vX.Y.Z-<os>-<arch>`, Quay's
terminal client, are built for `linux` (static musl) and `macos` on `x86_64`
and `arm64`, each on its own platform, as
[CI](ci.md#where-each-platform-builds) says.
`shoal-vX.Y.Z-macos-<arch>-app.tar.gz` holds only the signed binary as a signed
`Shoal.app`. `openrpc.json` is the [public API](design/apps.md#the-public-api)'s
OpenRPC document as the tag commits it. Each platform's job attaches its files
to the Forgejo release, the Linux job with the document, and
a `SHA256SUMS` file follows once all of them are there. The same release with
the same files is created on GitHub once the push mirror carries the tag. Both Homebrew
taps then use their host's published checksums to install the `shoal` binary
on Linux and the `Shoal.app` archive on macOS. They do not install `quay`.
Push mirrors
copy branches and tags only, never releases, which is why GitHub needs its own
token. There is no separate Homebrew or GitHub workflow to run.

## One-time configuration

- `RELEASE_AUTOMATION_TOKEN`: Actions secret for a user/bot with permission to
  push branches/tags, create and merge PRs, and publish releases in Shoal. Its
  identity must be allowed to merge into protected `main`. Grant `write:repository`
  and restrict repository access to `HN05/shoal`. No `read:user` scope is needed;
  release-note reads use the public API without the token.
- `HOMEBREW_TAP_TOKEN`: Actions secret with write access to both Forgejo taps.
- `RELEASE_TOKEN_GITHUB`: fine-grained GitHub token for `HN05/shoal` with
  read and write access to Contents; it creates the GitHub release and assets.
- `MACOS_SIGNING_PEM`: Actions secret holding the unified PEM (certificate and
  private key) of Shoal's self-signed code-signing certificate, which signs the
  macOS binaries and `Shoal.app`. Store the maintainer's existing copy, which
  `rcodesign generate-self-signed-certificate --person-name "Shoal"
  --validity-days 7300` made. A new certificate changes the requirement in
  `.forgejo/scripts/sign-macos.sh`, and
  [every user grants access again](design/distribution.md#macos-signing).
- A [Shoal runner](ci.md#shoal-runners) and a `docker` Actions runner, each
  with HTTPS access to the forge, registries, and GitHub.
- The `macos` Actions runner, which [CI](ci.md#the-mac-runner) describes.

No SSH access is needed. The workflow respects branch protection and will stop
if required approvals or checks prevent merging.
A run that stops before its merge leaves its release branch, usually with its
PR. The next run continues that branch, and opens its PR when it has none: the
branch for the version entered, or with the version left blank, the lowest one
newer than `main`'s. Close the PR and delete its branch to
release another version instead. Existing tags are never moved. If publication succeeded but a later job failed, rerun the failed
jobs in the same workflow run; they reuse the published tag rather than creating
another release, and a release whose `SHA256SUMS` is attached keeps its assets,
while a partial upload is replaced whole.

The jobs that build run on Shoal runners and the Mac runner, with the
toolchain that `.forgejo/scripts/ci-toolchain.sh` installs, as
[ci.md](ci.md#jobs-that-build-in-target-directory-slots) describes. The other
jobs run in the CI image that [ci.md](ci.md#docker-runner) describes; rebuild
it after changing its Containerfile.
