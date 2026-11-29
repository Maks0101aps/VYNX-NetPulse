import { readFile } from "node:fs/promises";
const tag = process.env.RELEASE_TAG ?? "";
const changelog = await readFile("CHANGELOG.md", "utf8");
const start = changelog.indexOf(`## ${tag.slice(1)} —`);
if (start < 0) throw Error("Release changelog not found");
const rest = changelog.slice(start);
const end = rest.indexOf("\n## ", 1);
console.log(rest.slice(0, end < 0 ? undefined : end).replace(/^## .*\n/, ""));
console.log(
  "\nDownloads: Windows NSIS/MSI; Linux DEB/AppImage; standalone server/agent archives. SHA256SUMS files accompany the assets. Installers are unsigned; platform trust warnings can appear. Native runtime checks run on GitHub Windows/Linux runners; these are not physical-hardware certification. Back up SQLite before upgrading.",
);
