/** Where an app's sign-in answer goes, in words: "Sends you back to …". A
 *  site by its host (never the path, which can say anything), a program on the
 *  person's own computer, or an app by the links it opens. */
export function callbackPlace(redirectUri: string | null | undefined): string {
  let url: URL
  try {
    url = new URL(redirectUri ?? ``)
  } catch {
    return `an unknown address`
  }
  if (url.protocol !== `https:` && url.protocol !== `http:`) return `an app that opens ${url.protocol}// links`
  if ([`localhost`, `127.0.0.1`, `[::1]`].includes(url.hostname)) return `an app on this device`
  return url.host || `an unknown address`
}

const NAME_MAX = 60

/** An app's own word for itself, as the page prints it: one short line of
 *  visible characters, so it can't pass for the page's own text. */
export function clientLabel(name: string | null | undefined): string {
  const line = (name ?? ``).replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Co}\p{Cn}\p{Variation_Selector}]/gu, ` `).replace(/\s+/g, ` `).trim()
  const letters = [...line]
  return (letters.length > NAME_MAX ? `${letters.slice(0, NAME_MAX - 1).join(``).trimEnd()}…` : line) || `MCP client`
}
