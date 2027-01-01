// A message whose list of files is not valid (two files, one key).
import { pushSealWith } from "../../../packages/domain-contract/src/sealed-content.ts"
const d = JSON.parse(await Bun.stdin.text())
const b64 = (b: Uint8Array) => Buffer.from(b).toString("base64url")
const sealed = pushSealWith(crypto.getRandomValues(new Uint8Array(32)), new Uint8Array(Buffer.from(d.pub, "base64url")), new TextEncoder().encode(JSON.stringify(d.c)), new TextEncoder().encode("exp/sealed-message/2"))
console.log("exp-sealed:v2:1:" + b64(sealed))
