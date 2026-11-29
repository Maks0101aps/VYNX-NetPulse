import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
const root = JSON.parse(await readFile("package.json", "utf8"));
const tag = process.env.RELEASE_TAG;
const preview = process.env.RELEASE_PREVIEW === "true";
if (!preview) {
  assert.match(tag ?? "", /^v\d+\.\d+\.\d+$/, "Stable release tag required");
  assert.equal(tag, `v${root.version}`);
}
for (const file of [
  "apps/desktop/package.json",
  "apps/web/package.json",
  "packages/api-client/package.json",
  "packages/ui/package.json",
  "apps/desktop/src-tauri/tauri.conf.json",
])
  assert.equal(
    JSON.parse(await readFile(file, "utf8")).version,
    root.version,
    file,
  );
assert.match(
  await readFile("Cargo.toml", "utf8"),
  new RegExp(`version = "${root.version.replaceAll(".", "\\.")}"`),
);
const rev = (ref) =>
  execFileSync("git", ["rev-parse", ref], { encoding: "utf8" }).trim();
if (!preview)
  assert.equal(
    rev(`${tag}^{commit}`),
    rev("HEAD"),
    "Release must build its exact tag commit",
  );
console.log(
  "Verified release identity:",
  preview ? `preview v${root.version}` : tag,
  rev("HEAD"),
);
