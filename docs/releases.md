# Releases

In Forgejo, choose **Actions → release → Run workflow** on `main`.
Enter a new `MAJOR.MINOR.PATCH` or leave it blank for the next unused patch
after checking for unfinished releases below.

The [workflow](../.forgejo/workflows/release.yml) checks main, merges a
version PR under branch protection and tags that merge. See
[release checks](design/distribution.md#checks) if main moves.

## Resume a release

- **Before merge**, resolve any blocking approvals or checks. Run again
  with the same version to reuse the branch and reopen work on its PR.
  A blank input picks the lowest pending release branch newer than main.
  To abandon it, close the PR and delete that branch.
- **After merge**, enter the version now in main. The workflow reuses its
  tag or finds the version commit if tagging failed. Leaving the field
  blank can start another release.
- **After publication**, rerun failed jobs in the same run. They reuse the
  immutable tag. A release with `SHA256SUMS` keeps its assets. A partial
  upload is replaced as a set.

## Verify publication

Check Forgejo for bare `shoal-vX.Y.Z-<os>-<arch>` and
`quay-vX.Y.Z-<os>-<arch>` binaries for Linux (static musl) and macOS on
`x86_64` and `arm64`, the signed `shoal-vX.Y.Z-macos-<arch>-app.tar.gz`
archives, the tag's [openrpc.json](design/apps.md#the-public-api) and
`SHA256SUMS`.

Once the mirror carries the tag, the workflow publishes the same files on
GitHub and updates the taps. Homebrew installs Shoal only.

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
  macOS `shoal` binaries and `Shoal.app`. Store the maintainer's existing copy, which
  `rcodesign generate-self-signed-certificate --person-name "Shoal"
  --validity-days 7300` made. A new certificate changes the requirement in
  `.forgejo/scripts/sign-macos.sh`, and
  [every user grants access again](design/distribution.md#macos-signing).
- A [Shoal runner](ci.md#shoal-runners) and a `docker` Actions runner, each
  with HTTPS access to the forge, registries, and GitHub.
- The `macos` Actions runner, which [CI](ci.md#the-mac-runner) describes.

Build jobs use the [runner toolchain](ci.md#jobs-that-build-in-target-directory-slots).
Rebuild the [CI image](ci.md#docker-runner) after changing its Containerfile.
