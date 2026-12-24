// Make the key pair that Windows updates are signed with, once, and give it to
// the release workflow. Run it yourself: `node scripts/new-update-key.mjs`.
//
// The private key goes to one file in your home folder and to the GitHub
// secret. It is never printed. Back the file up somewhere offline: without it,
// apps already installed cannot be sent another update. See docs/SECURITY.md.
import { spawnSync } from "node:child_process";
import { createPrivateKey, createPublicKey, generateKeyPairSync } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const where = ["--repo", "christianOrona/wtfault-scanner", "--env", "release-signing"];
const dir = join(homedir(), ".wtfault-update-key");
const file = join(dir, "update-private.pem");

function gh(args, input) {
  const run = spawnSync("gh", args, { input, encoding: "utf8" });
  if (run.error || run.status !== 0) {
    throw new Error(`gh ${args.slice(0, 3).join(" ")} failed: ${run.error?.message ?? run.stderr}`);
  }
  return run.stdout;
}

// A key that is already pinned in released apps must never be replaced by
// accident, on this computer or from another one.
const pinned = JSON.parse(gh(["variable", "list", ...where, "--json", "name,value"]))
  .find(v => v.name === "WTFAULT_UPDATE_PUBLIC_KEY")?.value;
if (pinned && !existsSync(file)) {
  throw new Error("GitHub already has an update key, and it is not on this computer. Nothing was changed.");
}
if (!existsSync(file)) {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const { privateKey } = generateKeyPairSync("ed25519");
  writeFileSync(file, privateKey.export({ type: "pkcs8", format: "pem" }), { flag: "wx", mode: 0o600 });
}
const pem = readFileSync(file, "utf8");
const jwk = createPublicKey(createPrivateKey(pem)).export({ format: "jwk" });
const pin = Buffer.from(jwk.x, "base64url").toString("hex");
if (pinned && pinned !== pin) {
  throw new Error("GitHub has a different update key from the one on this computer. Nothing was changed.");
}
gh(["secret", "set", "WTFAULT_UPDATE_PRIVATE_KEY", ...where], pem);
gh(["variable", "set", "WTFAULT_UPDATE_PUBLIC_KEY", ...where, "--body", pin]);
console.log(`Done. Releases can be signed. Now back up this file somewhere offline:\n${file}`);
