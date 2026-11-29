// Verify the bytes users download, and repair names normalized by GitHub uploads.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtemp, readFile, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

const tag = process.env.RELEASE_TAG;
const repo = process.env.GITHUB_REPOSITORY;
assert.match(tag ?? "", /^v\d+\.\d+\.\d+$/);
assert.match(repo ?? "", /^[\w.-]+\/[\w.-]+$/);
const gh = (args) =>
  execFileSync("gh", args, { encoding: "utf8", maxBuffer: 4 * 1024 * 1024 });
const release = JSON.parse(gh(["api", `repos/${repo}/releases/tags/${tag}`]));
assert.equal(release.draft, false, "Release must be published");
assert.equal(release.prerelease, false);
const assets = new Map(release.assets.map((a) => [a.name, a]));
const directory = await mkdtemp(join(tmpdir(), "netpulse-release-verify-"));
try {
  gh(["release", "download", tag, "--repo", repo, "--dir", directory]);
  const repairs = [];
  const covered = new Set();
  for (const platform of ["linux-x86_64", "windows-x86_64"]) {
    const name = `SHA256SUMS-${platform}.sha256`;
    assert.ok(assets.has(name), `Missing ${name}`);
    const original = await readFile(join(directory, name), "utf8");
    const lines = [];
    for (const line of original.trim().split(/\r?\n/)) {
      const match = /^([a-f0-9]{64})  (.+)$/.exec(line);
      assert.ok(match, "Invalid checksum line");
      const [, expected, sourceName] = match;
      assert.equal(sourceName, basename(sourceName));
      const actualName = assets.has(sourceName)
        ? sourceName
        : sourceName.replaceAll(" ", ".");
      assert.ok(assets.has(actualName), `Missing download ${sourceName}`);
      assert.ok(!covered.has(actualName), `Duplicate checksum ${actualName}`);
      const actual = createHash("sha256")
        .update(await readFile(join(directory, actualName)))
        .digest("hex");
      assert.equal(actual, expected, `Checksum mismatch: ${actualName}`);
      if (assets.get(actualName).digest)
        assert.equal(assets.get(actualName).digest, `sha256:${actual}`);
      covered.add(actualName);
      lines.push(`${actual}  ${actualName}`);
    }
    const corrected = lines.join("\n") + "\n";
    if (corrected !== original) {
      await writeFile(join(directory, name), corrected);
      repairs.push(join(directory, name));
    }
  }
  assert.equal(
    covered.size,
    6,
    "Expected four installers and two server/agent archives",
  );
  assert.equal(
    assets.size,
    covered.size + 2,
    "Every download must have a checksum",
  );
  // Upload only after all original hashes and actual bytes have been verified.
  if (repairs.length)
    gh(["release", "upload", tag, ...repairs, "--repo", repo, "--clobber"]);
  console.log(
    `PASS: ${tag}, all six published binaries/archives verified; ${repairs.length} checksum filename manifests repaired.`,
  );
} finally {
  await rm(directory, { recursive: true, force: true });
}
