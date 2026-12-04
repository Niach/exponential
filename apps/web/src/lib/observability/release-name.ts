// #ERR-43: the GlitchTip release name, pure (the build's define, the client
// SDK and the server SDK all derive it here).

/** A git commit cut to its 12-char short form; anything that is not a hex
 *  sha (unset, empty, `unknown`) = `""`. */
export function releaseCommit(commit: string | undefined | null): string {
  const sha = (commit ?? ``).trim().toLowerCase()
  return /^[0-9a-f]{7,40}$/.test(sha) ? sha.slice(0, 12) : ``
}

/** `exponential-web@<version>+<short sha>`; without a commit the plain
 *  `exponential-web@<version>`. The sha rides as semver BUILD METADATA: the
 *  release still parses as `<version>` (GlitchTip groups and sorts by it,
 *  newest version first) and each deploy of one version is its own release. */
export function webReleaseName(
  version: string,
  commit?: string | null
): string {
  const sha = releaseCommit(commit)
  return sha ? `exponential-web@${version}+${sha}` : `exponential-web@${version}`
}
