import {
  readFile,
  readdir,
  mkdir,
  cp,
  copyFile,
  writeFile,
  rm,
} from "node:fs/promises";
import { join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
const { version } = JSON.parse(await readFile("package.json", "utf8"));
const platform = process.env.NETPULSE_RELEASE_PLATFORM;
if (!["linux-x86_64", "windows-x86_64"].includes(platform))
  throw Error("Explicit supported release platform required");
const output = resolve("target/release-assets");
await rm(output, { recursive: true, force: true });
await mkdir(output, { recursive: true });
const stage = resolve(`target/release-package/${platform}`);
await rm(stage, { recursive: true, force: true });
await mkdir(join(stage, "bin"), { recursive: true });
for (const name of ["netpulse-server", "netpulse-agent"])
  await copyFile(
    `target/release/${name}${platform.startsWith("windows") ? ".exe" : ""}`,
    join(stage, "bin", name + (platform.startsWith("windows") ? ".exe" : "")),
  );
await cp("apps/web/dist", join(stage, "web"), { recursive: true });
await cp("deploy", join(stage, "deploy"), { recursive: true });
for (const name of ["README.md", "CHANGELOG.md", "LICENSE"])
  await copyFile(name, join(stage, name));
await writeFile(
  join(stage, "START.txt"),
  "Run from this directory: set NETPULSE_WEB_DIR to the absolute path of web/, then run bin/netpulse-server. Dashboard: http://127.0.0.1:8750. Read README.md before remote deployment.\n",
);
const archive = join(
  output,
  `vynx-netpulse-${version}-${platform}-server-agent.tar.gz`,
);
execFileSync("tar", ["-czf", archive, "-C", stage, "."]);
async function collect(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) await collect(path);
    else if (/\.(deb|AppImage|msi|exe)$/.test(entry.name))
      // GitHub replaces spaces with dots in uploaded asset names.
      await copyFile(path, join(output, entry.name.replaceAll(" ", ".")));
  }
}
await collect("target/release/bundle");
const files = await readdir(output);
const expected = platform.startsWith("windows")
  ? [".msi", ".exe"]
  : [".deb", ".AppImage"];
for (const suffix of expected)
  if (!files.some((f) => f.endsWith(suffix)))
    throw Error("Missing installer " + suffix);
const lines = [];
for (const name of files.filter((f) => !f.endsWith(".sha256")).sort())
  lines.push(
    createHash("sha256")
      .update(await readFile(join(output, name)))
      .digest("hex") +
      "  " +
      name,
  );
await writeFile(
  join(output, `SHA256SUMS-${platform}.sha256`),
  lines.join("\n") + "\n",
);
console.log("Packaged:", files.join(", "));
