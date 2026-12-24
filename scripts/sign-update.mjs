// Run after Authenticode signing. The updater pins the raw Ed25519 public key.
import { createHash, createPrivateKey, createPublicKey, sign } from "node:crypto";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [dir, tag] = process.argv.slice(2);
if (!dir || !/^v[0-9]+[.][0-9]+[.][0-9]+(?:[-+][a-zA-Z0-9.+-]+)?$/.test(tag)) {
  throw new Error("Expected installer directory and version tag");
}
const key = createPrivateKey(process.env.WTFAULT_UPDATE_PRIVATE_KEY);
const pub = createPublicKey(key).export({ format: "jwk" });
if (pub.crv !== "Ed25519" ||
    Buffer.from(pub.x, "base64url").toString("hex") !== process.env.WTFAULT_UPDATE_PUBLIC_KEY) {
  throw new Error("Update signing key does not match the compiled pin");
}
const files = readdirSync(dir).filter(name => name.endsWith("-setup.exe") || name.endsWith(".msi"));
if (!files.length) throw new Error("No installers to sign");
for (const name of files) {
  if (!/^[a-zA-Z0-9_.+-]+$/.test(name)) throw new Error("Unexpected installer name");
  const path = join(dir, name);
  const digest = createHash("sha256").update(readFileSync(path)).digest("hex");
  const message = Buffer.from(`wtfault-update-v1\n${tag}\n${name}\n${digest}\n`);
  writeFileSync(path + ".sig", sign(null, message, key), { flag: "wx" });
}
